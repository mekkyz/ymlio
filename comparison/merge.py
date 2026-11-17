#!/usr/bin/env python3
"""Merges real files with git alone, confq and Mergiraf and counts the changes that are lost. Needs the same as compare.py, git 2.44 or newer, and
cargo, which builds Mergiraf once.

merge.py                      all merges, about 20 minutes
merge.py --write-page FILE    puts the numbers of a results.json into docs/merge.md
merge.py --with confq=PATH    measures another program under this name, such as one before its release, never for the page
"""

import argparse
import collections
import datetime
import difflib
import itertools
import json
import multiprocessing
import os
import pathlib
import re
import shutil
import signal
import statistics
import subprocess
import sys
import tempfile
import time

import compare
from compare import yaml

PAGE = compare.HERE.parent / "docs/merge.md"
OUTPUT = compare.OUTPUT / "merges"
LIST = json.loads((compare.HERE / "merges.json").read_text())
TOOLS = ("git", "confq", "mergiraf")
SIDES = ("base", "ours", "theirs")
VERSIONS = (*SIDES, "result")
MOST_NODES, MOST_ITEMS = 300_000, 40
SECONDS = 60  # for one tool, and for one judgement


# ---- what is in a file ----
#
# A node is ("map", ((key, node), ...)), ("list", (node, ...)) or (kind, text). A value is known by its place, such as services.web.image. An item of
# a list is known by its name if all items have another one, and by all that is in it otherwise.

NAMES = ("name", "id", "key", "job", "containerPort", "mountPath")


class NotJudged(Exception):
    pass


def nodes_of(text, is_json):
    """The documents of a file, and True if a key is there twice."""
    known, is_double = set(), False
    names = iter(()) if is_json else (event.anchor for event in yaml.parse(text, Loader=yaml.CSafeLoader) if isinstance(event, yaml.AliasEvent))

    def node(found):
        nonlocal is_double
        if id(found) in known:
            return "alias", next(names)
        known.add(id(found))
        if len(known) > MOST_NODES:
            raise NotJudged("too large")
        if isinstance(found, yaml.ScalarNode):
            # nobody misses a blank at the end of a line in a text
            return found.tag.rsplit(":", 1)[-1], re.sub(r"[ \t]+\n", "\n", found.value)
        if isinstance(found, yaml.SequenceNode):
            return "list", tuple(node(item) for item in found.value)
        entries = tuple((node(key), node(value)) for key, value in found.value)
        is_double |= len({key for key, _ in entries}) < len(entries)
        return "map", entries

    documents = compare.compose_json(text) if is_json else list(yaml.compose_all(text, Loader=yaml.CSafeLoader))
    return [node(found) for found in documents if found is not None], is_double


def is_single(node):
    return node[0] not in ("map", "list")


def data(node):
    """Equal for two nodes with the same data. The order of the keys does not count."""
    if is_single(node):
        return node
    if node[0] == "list":
        return "list", tuple(data(item) for item in node[1])
    return "map", tuple(sorted(((key, data(value)) for key, value in node[1]), key=repr))


def values_in(node, place=""):
    """Each single value with its place."""
    if is_single(node):
        yield place, node
    for part in () if is_single(node) else node[1]:
        yield from values_in(part[1], f"{place}.{part[0]}") if node[0] == "map" else values_in(part, place + "[]")


def name_of(node):
    entries = dict(node[1]) if node[0] == "map" else {}
    found = (entries.get(("str", name)) for name in NAMES)
    return next((f"{name}={value[1]}" for name, value in zip(NAMES, found) if value and is_single(value)), None)


def name_of_document(node):
    entries = dict(node[1]) if node[0] == "map" else {}
    kind, about = entries.get(("str", "kind")), entries.get(("str", "metadata"))
    if not kind or not about or not is_single(kind) or about[0] != "map":
        return name_of(node)
    words = [dict(about[1]).get(("str", word)) for word in ("namespace", "name", "generateName")]
    return "/".join([kind[1], *(word[1] for word in words if word and is_single(word))])


class Places:
    """How often each version has each value at each place. A new entry that looks like a lost one and like others too can be new or renamed.
    With `is_new` it is new."""

    def __init__(self, versions, is_new=True):
        self.is_new = is_new
        self.values = collections.defaultdict(collections.Counter)
        self.orders = collections.defaultdict(lambda: collections.defaultdict(list))
        self.items = collections.defaultdict(lambda: collections.defaultdict(list))
        if all(len(nodes) <= 1 for nodes in versions.values()):
            self.walk("", versions)
        else:
            self.walk_list("", {version: [nodes] for version, nodes in versions.items()}, name_of_document)

    def walk(self, place, group):
        """`group` has the nodes of each version at this place. There are several if a key is there twice."""
        keys, lists = collections.defaultdict(lambda: collections.defaultdict(list)), collections.defaultdict(list)
        for version, nodes in group.items():
            for node in nodes:
                self.values[place, node if is_single(node) else node[0]][version] += 1
                if node[0] == "map":
                    for key, value in node[1]:
                        keys[key][version].append(value)
                elif node[0] == "list":
                    lists[version].append(node[1])
        if all(len(nodes) <= 1 for nodes in group.values()):
            follow_new_names(keys, self.is_new)
        for key, below in keys.items():
            inside = f"{place}.{key[1]}" if place else str(key[1])
            # an entry that one side took out has to be gone, also if the other side changed it
            self.values[inside, "an entry"].update({version: len(nodes) for version, nodes in below.items()})
            self.walk(inside, below)
        if lists:
            self.walk_list(place, lists, name_of)

    def walk_list(self, place, lists, naming):
        names = [[naming(item) for item in items] for some in lists.values() for items in some]
        if all(None not in some and len(set(some)) == len(some) for some in names):
            groups = collections.defaultdict(lambda: collections.defaultdict(list))
            for version, some in lists.items():
                for item in itertools.chain(*some):
                    groups[naming(item)][version].append(item)
            if all(len(some) <= 1 for some in lists.values()):
                follow_new_names(groups, self.is_new)
            for name, below in groups.items():
                self.values[f"{place}[{name}]", "an entry"].update({version: len(nodes) for version, nodes in below.items()})
                self.walk(f"{place}[{name}]", below)
            return
        for version, some in lists.items():
            for items in some:
                self.orders[place][version].append([data(item) for item in items])
                for item in items:
                    self.values[place + "[]", data(item)][version] += 1
                    if not is_single(item):
                        self.items[place][version].append(item)


def follow_new_names(groups, is_new):
    """If one side gave an entry another name, it gets the new name in the other versions too. `groups` has the nodes of each version by name."""
    values = {(version, name): set(values_in(nodes[0])) for name, group in groups.items() for version, nodes in group.items() if nodes}
    new_names = {}
    gone = [name for name, group in groups.items() if group.get("base") and not group.get("ours") and not group.get("theirs")]
    new = [name for name, group in groups.items() if group.get("ours") and group.get("theirs") and not group.get("base")]
    if len(gone) == len(new) == 1:
        new_names[gone[0]] = new[0]
    for side, other in (("ours", "theirs"), ("theirs", "ours")):
        gone = [name for name, group in groups.items() if group.get("base") and not group.get(side)]
        new = [name for name, group in groups.items() if group.get(side) and not group.get("base")]
        if len(gone) * len(new) > 400:
            continue
        rest = [values["base", name] for name, group in groups.items() if group.get("base") and group.get(side)] if gone and new else []
        pairs = []
        for old, name, version in itertools.product(gone, new, ("base", other)):
            if groups[old].get(other) and groups[name].get(other):
                continue  # the other side has both
            if groups[old].get(version) and are_alike(groups[old][version][0], groups[name][side][0]):
                same = len(values[version, old] & values[side, name])
                if not is_new or all(len(values[side, name] & some) < same for some in rest):
                    pairs.append((same, str(old), str(name), old, name))
        for *_, old, name in sorted(pairs, reverse=True):
            if old not in new_names and name not in new_names.values():
                new_names[old] = name
    for old, name in new_names.items():
        for version in list(groups[old]):
            if not groups[name].get(version):
                groups[name][version] = groups[old].pop(version)
        if not any(groups[old].values()):
            del groups[old]


# ---- what is lost ----


def differences(counts):
    """What the result has too seldom and too often. If only one side changed how often something is there, this side counts."""
    lost, extra = [], []
    for what, count in counts.items():
        base, ours, theirs, result = (count[version] for version in VERSIONS)
        if ours == theirs or theirs == base:
            low = high = ours
        elif ours == base:
            low = high = theirs
        else:
            both = ours + theirs - base
            low, high = max(0, min(ours, theirs, both)), max(ours, theirs, both)
        if result < low:
            lost.append(what)
        elif result > high:
            extra.append(what)
    return lost, extra


def closest(items, wanted):
    """The four items that share the most values with the wanted one."""
    return [item for item, _ in sorted(items, key=lambda pair: -len(wanted & pair[1]))[:4]]


def join_items(place, places, lost, extra, depth):
    """Both sides can change other parts of an item without a name. The right merge of the two takes their place, so they are no longer in `lost` and
    `extra`. The other new items are in `extra` still."""
    of = {version: {data(item): (item, set(values_in(item))) for item in places.items[place][version]} for version in VERSIONS}

    def only(version, *others):
        return {known: pair for known, pair in of[version].items() if not any(known in of[other] for other in others)}

    ours, theirs = only("ours", "theirs", "base"), only("theirs", "ours", "base")
    base, new = only("base", "ours", "theirs"), only("result", "base", "ours", "theirs")
    if len(new) > MOST_ITEMS:
        raise NotJudged("too many items without a name")
    # a side that has all changes of the other one is a right merge too
    also = {}
    for what in lost:
        if what[0] == place + "[]" and len(also) < MOST_ITEMS:
            for side, other in ((ours, theirs), (theirs, ours)):
                near = closest(other.values(), side[what[1]][1]) if what[1] in side else ()
                also |= {data(item): other[data(item)] for item in near if data(item) in of["result"]}
    for known, (item, wanted) in (new | also).items() if depth < 4 else ():
        near = [closest(some.values(), wanted) for some in (ours, theirs, base)]
        # both sides can add the same item, one of them with an entry more
        for one, two, old in itertools.product(near[0], near[1], [*near[2], None]):
            if known in also and (place + "[]", data(one)) not in lost and (place + "[]", data(two)) not in lost:
                continue
            if old is None and not are_alike(one, two):
                continue
            versions = {"base": [old] if old else [], "ours": [one], "theirs": [two], "result": [item]}
            if not any(problems(Places(versions, places.is_new), depth + 1)):
                joined = {(place + "[]", which) for which in (data(one), data(two), known)}
                lost[:] = [what for what in lost if what not in joined]
                extra[:] = [what for what in extra if what not in joined]
                break


def are_alike(one, two):
    """True if more than half of the values are the same. Less than three say too little."""
    one, two = set(values_in(one)), set(values_in(two))
    return min(len(one), len(two)) >= 3 and len(one & two) * 2 > min(len(one), len(two))


def problems(places, depth=0):
    """The values that are lost, those that are too much, and the lists with an order that no side has."""
    lost, extra = differences(places.values)
    orders = []
    for place, some in places.orders.items():
        join_items(place, places, lost, extra, depth)
        if all(len(some[version]) <= 1 for version in some) and some["result"]:
            in_order = {version: not some[version] or is_in_order(some[version][0], some["result"][0]) for version in SIDES}
            if not in_order["base"] < (in_order["ours"] or in_order["theirs"]) and not (in_order["ours"] and in_order["theirs"]):
                orders.append(place)
    joined = joined_texts(places, {place for place, _ in lost + extra})
    return [what for what in lost if what[0] not in joined], [what for what in extra if what[0] not in joined], orders


def is_only_moved(places, lost, extra):
    """True if everything that is lost or too much is a change that stands at another place with the same key, because the other side renamed or
    moved what is around it. Only a person can tell if this is the right place."""

    def key(place):
        name = re.split(r"[.\[]", place.removesuffix("[]"))[-1]
        return name + "[]" if place.endswith("[]") else name

    new = collections.defaultdict(set)
    for (place, value), count in places.values.items():
        if isinstance(value, tuple) and count["result"] > count["base"]:
            new[key(place), value].add(place)
    lost = [what for what in lost if isinstance(what[1], tuple)]
    extra = [what for what in extra if isinstance(what[1], tuple)]
    lost_keys = {(key(place), value) for place, value in lost}
    taken = {place for place, _ in extra}
    # the only other value that may be missing is the one that a moved change replaces
    is_moved = all(new[key(place), value] - {place} or place in taken for place, value in lost)
    return bool(lost) and is_moved and all((key(place), value) in lost_keys for place, value in extra)


def is_in_order(wanted, order):
    """True if the items that both lists have once stand in the same order."""
    count, other = collections.Counter(wanted), collections.Counter(order)
    first, second = ([item for item in items if count[item] == other[item] == 1] for items in (wanted, order))
    return first == second


def joined_texts(places, changed):
    """The places with a text, such as a script, that is the right merge of its lines or words."""
    texts = collections.defaultdict(lambda: collections.defaultdict(list))
    for (place, value), count in places.values.items():
        if place in changed and isinstance(value, tuple) and is_single(value) and len({count[version] for version in VERSIONS}) > 1:
            for version, number in count.items():
                texts[place][version] += [value[1]] * number
    joined = set()
    for place, group in texts.items():
        if all(len(group[version]) == 1 for version in VERSIONS):
            for parts in (str.splitlines, re.compile(r"\w+|\s+|[^\w\s]").findall):
                base, ours, theirs, result = (parts(group[version][0]) for version in VERSIONS)
                if len(base) + len(ours) + len(theirs) < 20_000 and join(base, ours, theirs) == result:
                    joined.add(place)
            base, ours, theirs, result = (collections.Counter(group[version][0].splitlines()) for version in VERSIONS)
            if result == ours and has_changes(base, theirs, ours) or result == theirs and has_changes(base, ours, theirs):
                joined.add(place)
    return joined


def has_changes(base, side, result):
    """True if all lines that one side added are in the result, and those that it took out are not. Each is a counter of lines."""
    return not (side - base) - result and all(result[line] <= side[line] for line in base - side)


def join(base, ours, theirs):
    """The merge of three lists, `None` if both sides changed the same part in different ways."""
    same = []
    for side in (ours, theirs):
        blocks = difflib.SequenceMatcher(None, base, side, False).get_matching_blocks()
        same.append({block.a + step: block.b + step for block in blocks for step in range(block.size)})
    stops = [(at, same[0][at], same[1][at]) for at in range(len(base)) if at in same[0] and at in same[1]]
    result, start = [], (0, 0, 0)
    for stop in [*stops, (len(base), len(ours), len(theirs))]:
        old, one, two = (part[slice(*edges)] for part, edges in zip((base, ours, theirs), zip(start, stop)))
        if old != one != two != old:
            return None
        result += two if one == old else one
        result += base[stop[0] : stop[0] + 1]
        start = tuple(place + 1 for place in stop)
    return result


# ---- the judgement ----


def comments_of(text, is_json):
    if is_json:
        return [content for kind, content, _ in compare.json_parts(text) if kind == "comment"]
    found, position = [], 0
    for token in yaml.scan(text, Loader=yaml.CSafeLoader):
        found += compare.COMMENT.findall(text, position, token.start_mark.index)
        position = max(position, token.end_mark.index)
    return [comment.rstrip() for comment in found + compare.COMMENT.findall(text, position)]


def below_blank_lines(text, _is_json):
    lines = [line.strip() for line in text.split("\n")]
    return [line for before, line in zip(lines, lines[1:]) if line and not before]


def is_something_lost(look, texts, is_json):
    counts = collections.defaultdict(collections.Counter)
    for version, text in texts.items():
        for what in look(text, is_json):
            counts[what][version] += 1
    return bool(differences(counts)[0])


def judge(base, ours, theirs, result, is_json):
    """right, wrong or not judged, with a reason."""
    texts, nodes, is_double = {}, {}, {}
    for version, content in zip(VERSIONS, (base, ours, theirs, result)):
        try:
            texts[version] = content.decode("utf-8-sig").replace("\r\n", "\n")
            nodes[version], is_double[version] = nodes_of(texts[version], is_json) if texts[version].strip() else ([], False)
        except (yaml.YAMLError, UnicodeDecodeError, ValueError):
            if version == "result":
                return {"verdict": "wrong", "reason": "cannot be read"}
            return {"verdict": "not judged", "reason": "cannot be read before"}
        except (NotJudged, RecursionError):
            return {"verdict": "not judged", "reason": "too large"}
    was_double = is_double["base"] or is_double["ours"] or is_double["theirs"]
    try:
        for is_new in (True, False):
            places = Places(nodes, is_new)
            lost, extra, orders = problems(places)
            if not (lost or extra or orders):
                break
    except (NotJudged, RecursionError):
        return {"verdict": "not judged", "reason": "too large"}
    found = {
        "lost": sorted({place for place, _ in lost}),
        "extra": sorted({place for place, _ in extra}),
        "order": orders,
        "comments": is_something_lost(comments_of, texts, is_json),
        "blank lines": is_something_lost(below_blank_lines, texts, is_json),
    }
    if is_double["result"] and not was_double:
        return found | {"verdict": "wrong", "reason": "a key is there twice"}
    if not (lost or extra or orders):
        return found | {"verdict": "right", "reason": ""}
    if was_double:
        return found | {"verdict": "not judged", "reason": "a key was there twice before"}
    if is_only_moved(places, lost, extra):
        return found | {"verdict": "not judged", "reason": "a change stands at another entry"}
    if any(places.values[what]["result"] > max(places.values[what][side] for side in SIDES) for what in extra):
        return found | {"verdict": "wrong", "reason": "something that nobody wrote"}
    return found | {"verdict": "wrong", "reason": "a change is lost" if lost or extra else "an order that nobody wrote"}


# ---- the three versions ----


def load(repository, merges):
    """Each merge with its three versions. git loads a single file by its checksum."""
    folder = OUTPUT / "repositories" / repository.replace("/", "_")
    if not folder.exists():
        subprocess.run(["git", "init", "-q", "--bare", folder], check=True)
    wanted = sorted({merge[side] for merge in merges for side in SIDES} - {""})
    read = ["git", "-C", folder, "cat-file", "--batch"]
    names = "".join(f"{name}\n" for name in wanted).encode()
    known = subprocess.run([*read[:-1], "--batch-check"], input=names, capture_output=True, check=True).stdout.decode()
    missing = "".join(f"{line.split()[0]}\n" for line in known.splitlines() if line.endswith(" missing"))
    if missing:
        fetch = ["git", "-C", folder, "-c", "fetch.negotiationAlgorithm=noop", "fetch", "-q", "--depth=1", "--no-tags", "--no-write-fetch-head", "--stdin"]
        subprocess.run([*fetch, f"https://github.com/{repository}"], input=missing.encode(), check=True)
    answer = subprocess.run(read, input=names, capture_output=True, check=True).stdout
    contents, position = {"": b""}, 0
    for name in wanted:
        start = answer.index(b"\n", position) + 1
        size = int(answer[position:start].split()[2])
        contents[name] = answer[start : start + size]
        position = start + size + 1
    for merge in merges:
        address = f"{repository}/{merge['path']}"
        yield {"file": address, "commit": merge["commit"], **{side: contents[merge[side]] for side in SIDES}}


# ---- running ----


def install(own):
    """The programs by their names."""
    programs = {"git": shutil.which("git")} | own
    if subprocess.run(["git", "merge-file", "-p", "--diff-algorithm=histogram", *["/dev/null"] * 3], capture_output=True).returncode:
        sys.exit("needs git 2.44 or newer")
    if "confq" not in own:
        compare.TOOLS["confq"] = LIST["tools"]["confq"]
        programs["confq"] = compare.unpack("confq") / LIST["tools"]["confq"]["program"]
    if "mergiraf" not in own:
        version = LIST["tools"]["mergiraf"]["version"]
        folder = compare.OUTPUT / "tools" / f"mergiraf-{version}"
        programs["mergiraf"] = folder / "bin/mergiraf"
        if not programs["mergiraf"].exists():
            subprocess.run(["cargo", "install", "mergiraf", "--version", version, "--locked", "--root", folder], check=True)
    return programs


def commands(programs, name):
    """As git calls them for a file with a conflict, and the file with the result."""
    labels = ["base", "ours", "theirs"]
    return {
        "git": ([programs["git"], "merge-file", "--diff-algorithm=histogram", "-L", "ours", "-L", "base", "-L", "theirs", "ours", "base", "theirs"], "ours"),
        "confq": ([programs["confq"], "merge", "-o", "new", "--git", *labels, "7", name, *labels], "new"),
        "mergiraf": ([programs["mergiraf"], "merge", "--git", *labels, "-s", "base", "-x", "ours", "-y", "theirs", "-p", name, "-l", "7"], "ours"),
    }


def run(merge, programs, home):
    """What each tool makes of a merge, one after another."""
    environment = {"PATH": os.environ["PATH"], "HOME": home, "GIT_CONFIG_NOSYSTEM": "1", "LC_ALL": "C.UTF-8"}
    path = merge["file"].split("/", 2)[2]
    for tool, (command, output) in commands(programs, path).items():
        with tempfile.TemporaryDirectory(dir=home) as folder:
            for side in SIDES:
                (pathlib.Path(folder) / side).write_bytes(merge[side])
            start = time.perf_counter()
            try:
                done = subprocess.run(command, cwd=folder, env=environment, capture_output=True, timeout=SECONDS)
            except subprocess.TimeoutExpired:
                yield {"tool": tool, "state": "too slow", "seconds": SECONDS}, None
                continue
            seconds = time.perf_counter() - start
            place = pathlib.Path(folder) / output
            result = place.read_bytes() if place.exists() else b""
        state = "solved" if done.returncode == 0 else "conflict" if done.returncode < 128 and result else "failed"
        yield {"tool": tool, "state": state, "seconds": round(seconds, 4)}, result


def examine(job):
    """The judgement about a solved file."""
    merge, row, result = job
    signal.signal(signal.SIGALRM, stop)
    signal.alarm(SECONDS)
    try:
        found = judge(*(merge[side] for side in SIDES), result, is_json(merge["file"]))
    except TimeoutError:
        found = {"verdict": "not judged", "reason": "too large"}
    finally:
        signal.alarm(0)
    return row | found


def stop(*_):
    raise TimeoutError


def is_json(name):
    return not name.endswith((".yml", ".yaml"))


def is_lock_file(name):
    return name.rsplit("/", 1)[-1] in ("package-lock.json", "npm-shrinkwrap.json", "packages.lock.json")


# ---- the tables ----


def results_table(rows, kind):
    """One column for each tool."""
    of = {tool: [row for row in rows if row["tool"] == tool] for tool in TOOLS}

    def line(name, fits):
        return [name, *(sum(fits(row) for row in of[tool]) for tool in TOOLS)]

    def times(name, pick):
        return [name, *(compare.amount(pick([row["seconds"] for row in of[tool]])) for tool in TOOLS)]

    lines = [
        line("Solved, nothing is lost", lambda row: row.get("verdict") == "right"),
        line("Solved, but a change is lost, or something is there that nobody wrote", is_wrong),
        line("Solved, the script cannot tell", lambda row: row.get("verdict") == "not judged"),
        line("The conflict is left", lambda row: row["state"] != "solved"),
        times("Time for one file, the middle one", statistics.median),
        times("The longest time", max),
    ]
    return compare.table([f"{len(of['git'])} {kind} files with a conflict", "git alone", "confq", "Mergiraf"], lines)


def is_wrong(row):
    return row.get("verdict") == "wrong"


def blocks(results):
    about = results["run"]
    in_json = [row for row in results["rows"] if is_json(row["file"])]
    locks = [row for row in in_json if is_lock_file(row["file"])]
    versions = ", ".join(about["versions"].values())
    text = f"{about['date']}, {about['machine']}: {versions}. {len(locks) // len(TOOLS)} of the JSON files are lock files such as "
    text += f"`package-lock.json`, which confq always leaves to git. {sum(map(is_wrong, locks))} of the {sum(map(is_wrong, in_json))} wrong JSON files are among them.\n"
    in_yaml = [row for row in results["rows"] if not is_json(row["file"])]
    return {"yaml": results_table(in_yaml, "YAML"), "json": results_table(in_json, "JSON"), "about": text}


def write_page(results, page=PAGE):
    if results["run"]["own"]:
        sys.exit(f"these numbers are not for the page, because {', '.join(results['run']['own'])} is a program of your own")
    compare.write_blocks(blocks(results), page, "merge.py")


def main():
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--write-page", metavar="FILE", type=pathlib.Path)
    options.add_argument("--with", action="append", default=[], metavar="NAME=PATH", dest="own")
    options.add_argument("--processes", type=int, default=min(4, os.cpu_count() or 1))
    options = options.parse_args()
    if options.write_page:
        return write_page(json.loads(options.write_page.read_text()))
    own = {name: pathlib.Path(path).resolve() for name, _, path in (word.partition("=") for word in options.own)}
    if unknown := own.keys() - set(TOOLS):
        sys.exit(f"there is no tool with the name {', '.join(unknown)}")

    started = time.monotonic()
    OUTPUT.mkdir(parents=True, exist_ok=True)
    programs = install(own)
    versions = {tool: subprocess.run([programs[tool], "--version"], capture_output=True, text=True).stdout.split("\n")[0] for tool in TOOLS}
    merges = [merge for repository, some in LIST["repositories"].items() for merge in load(repository, some)]
    print(f"{len(merges)} merges are here after {time.monotonic() - started:.0f} s", flush=True)
    if (others := compare.used_by_others()) > compare.QUIET:
        print("This computer is busy with other work, so the times say little.", flush=True)

    rows, jobs = [], []
    with tempfile.TemporaryDirectory(dir=OUTPUT) as home:
        for merge in merges:
            for row, result in run(merge, programs, home):
                row = {"file": merge["file"], "commit": merge["commit"]} | row
                if row["state"] == "solved":
                    jobs.append((merge, row, result))
                else:
                    rows.append(row)
    print(f"merged after {time.monotonic() - started:.0f} s", flush=True)
    with multiprocessing.get_context("fork").Pool(options.processes) as pool:
        rows += pool.imap(examine, jobs, chunksize=4)
    rows.sort(key=lambda row: (row["file"], row["commit"], TOOLS.index(row["tool"])))

    about = {"date": datetime.date.today().isoformat(), "machine": compare.machine(), "processor": compare.processor(), "versions": versions}
    about |= {"own": sorted(own), "processors used by others": others, "seconds": round(time.monotonic() - started)}
    results = {"run": about, "rows": rows}
    (OUTPUT / "results.json").write_text(json.dumps(results, indent=1, ensure_ascii=False) + "\n")
    (OUTPUT / "table.md").write_text("\n".join(blocks(results).values()))
    print((OUTPUT / "table.md").read_text())
    print(f"{about['seconds']} s, everything is in {OUTPUT}")


if __name__ == "__main__":
    main()
