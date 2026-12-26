#!/usr/bin/env python3
"""Compares confq with other tools on real YAML files and on JSON files with comments. Needs Python 3.12 on Linux (x86_64), bash, patch and /usr/bin/time.

compare.py                      a part of the files, a few minutes
compare.py --complete           all files, a quarter of an hour or more
compare.py --write-page FILE    puts the numbers of a results.json into docs/comparison.md
compare.py --choose             picks the files of the repositories in files.json again by the rule
compare.py --with confq=PATH    measures another program under this name, such as one before its release, never for the page
"""

import argparse
import bisect
import collections
import concurrent.futures
import contextlib
import dataclasses
import datetime
import hashlib
import http.client
import io
import itertools
import json
import math
import multiprocessing
import os
import pathlib
import platform
import re
import resource
import shlex
import shutil
import signal
import statistics
import subprocess
import sys
import tarfile
import tempfile
import time
import urllib.parse
import urllib.request
import zipfile

HERE = pathlib.Path(__file__).resolve().parent
PAGE = HERE.parent / "docs/comparison.md"
OUTPUT = HERE.parent / "target/comparison"
TOOLS = json.loads((HERE / "tools.json").read_text())
FILE = "f.yml"
JSON, JSON_KINDS = "JSON with comments", ("tsconfig", "settings")
QUICK_FILES, QUICK_TEXTS = 5, 2  # of each kind


# ---- downloads ----


def git_checksum(data):
    return hashlib.sha1(b"blob %d\0" % len(data) + data).hexdigest()


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def ask(address):
    headers = {"User-Agent": "comparison"}
    if address.startswith("https://api.github.com/") and "GITHUB_TOKEN" in os.environ:
        headers["Authorization"] = "Bearer " + os.environ["GITHUB_TOKEN"]
    for attempt in range(4):
        try:
            with urllib.request.urlopen(urllib.request.Request(address, headers=headers), timeout=120) as answer:
                return answer.read()
        except (OSError, http.client.HTTPException) as error:
            if attempt == 3:
                sys.exit(f"cannot download {address}: {error}")
            time.sleep(2**attempt)


def download(address, checksum, algorithm):
    """The bytes behind an address. They are kept, and only accepted with the right checksum."""
    kept = OUTPUT / "downloads" / checksum
    if not kept.exists():
        data = ask(address)
        kept.parent.mkdir(parents=True, exist_ok=True)
        part = kept.with_name(f"{checksum}.{os.getpid()}")
        part.write_bytes(data)
        part.replace(kept)
    data = kept.read_bytes()
    if algorithm(data) != checksum:
        kept.unlink()
        sys.exit(f"wrong checksum: {address}")
    return data


def unpack(name):
    """The folder with a tool or a Python package from tools.json."""
    tool = TOOLS[name]
    folder = OUTPUT / "tools" / f"{name}-{tool['version']}"
    if folder.exists():
        return folder
    data = download(tool["address"], tool["sha256"], sha256)
    folder.parent.mkdir(parents=True, exist_ok=True)
    part = pathlib.Path(tempfile.mkdtemp(dir=folder.parent))
    file = tool["address"].rsplit("/", 1)[1]
    if file.endswith(".whl"):
        with zipfile.ZipFile(io.BytesIO(data)) as archive:
            archive.extractall(part)
    elif ".tar." in file or file.endswith(".gem"):
        if file.endswith(".gem"):
            with tarfile.open(fileobj=io.BytesIO(data)) as archive:
                data = archive.extractfile("data.tar.gz").read()
        with tarfile.open(fileobj=io.BytesIO(data)) as archive:
            archive.extractall(part, filter="data")
    else:
        (part / file).write_bytes(data)
    if "program" in tool:
        (part / tool["program"]).chmod(0o755)
    part.chmod(0o755)
    part.rename(folder)
    return folder


if sys.version_info[:2] != (3, 12) or (platform.system(), platform.machine()) != ("Linux", "x86_64"):
    this = f"Python {platform.python_version()} on {platform.system()} {platform.machine()}"
    start = shlex.join(sys.argv)
    sys.exit(f"needs Python 3.12 on Linux x86_64, this is {this}. Try: python3.12 {start}, or: uv run --no-project --python 3.12 {start}")

sys.path.insert(0, str(unpack("PyYAML")))
import yaml  # noqa: E402

PYTHON_PROGRAMS = {
    "python-yq": (["python-yq", "PyYAML", "tomlkit", "xmltodict", "argcomplete"], "from yq import cli; cli()"),
    "yq-keep": (["yq-keep"], f"import os; os.environ['YQ'] = {str(OUTPUT / 'programs/yq')!r}; from yq_keep.cli import main; sys.exit(main())"),
    "ruamel_set.py": (["ruamel.yaml"], f"import runpy; runpy.run_path({str(HERE / 'ruamel_set.py')!r}, run_name='__main__')"),
}


def missing_programs():
    return [name for name in ("bash", TIME, *USUAL_PROGRAMS) if not shutil.which(name, path=USUAL_PLACES)]


def install(own=()):
    """A folder with all programs under the names that the commands use. own: other programs for some of the names."""
    programs = OUTPUT / "programs"
    shutil.rmtree(programs, ignore_errors=True)
    programs.mkdir(parents=True)
    for name, tool in TOOLS.items():
        if "program" in tool:
            (programs / name).symlink_to(own[name] if name in own else unpack(name) / tool["program"])
    for name, (packages, start) in PYTHON_PROGRAMS.items():
        folders = [str(unpack(package) / TOOLS[package].get("folder", "")) for package in packages]
        code = f"import sys; sys.path[:0] = {folders}; {start}"
        (programs / name).write_text(f'#!/bin/sh\nexec {shlex.quote(sys.executable)} -I -c {shlex.quote(code)} "$@"\n')
        (programs / name).chmod(0o755)
    install_counters()


def install_counters():
    """A second folder where every program writes down that it was started. jq is left out, only yq (Python) starts it."""
    counters = OUTPUT / "counters"
    shutil.rmtree(counters, ignore_errors=True)
    counters.mkdir(parents=True)
    own = {program.name: program for program in (OUTPUT / "programs").iterdir()}
    for name, program in {**{name: shutil.which(name, path=USUAL_PLACES) for name in USUAL_PROGRAMS}, **own}.items():
        note = "" if name == "jq" else f'echo {name} >> "$STARTED"\n'
        (counters / name).write_text(f'#!/bin/sh\n{note}exec {shlex.quote(str(program))} "$@"\n')
        (counters / name).chmod(0o755)


# ---- what a file means ----

STANDARD = "tag:yaml.org,2002:"
TEXT, NUMBER, MERGE = STANDARD + "str", STANDARD + "int", STANDARD + "merge"


class Reader11(yaml.CSafeLoader):
    """YAML 1.1 as in PyYAML: no is false."""


class Reader12(yaml.CSafeLoader):
    """The core schema of YAML 1.2: no is a text."""

    yaml_implicit_resolvers = {}


for kind, pattern, first_letters in (
    ("null", r"~|null|Null|NULL|", ["~", "n", "N", ""]),
    ("bool", r"true|True|TRUE|false|False|FALSE", list("tTfF")),
    ("int", r"[-+]?[0-9]+|0o[0-7]+|0x[0-9a-fA-F]+", list("-+0123456789")),
    ("float", r"[-+]?(\.[0-9]+|[0-9]+(\.[0-9]*)?)([eE][-+]?[0-9]+)?|[-+]?\.(inf|Inf|INF)|\.(nan|NaN|NAN)", list("-+.0123456789")),
    ("merge", r"<<", ["<"]),
):
    Reader12.add_implicit_resolver(STANDARD + kind, re.compile(rf"(?:{pattern})\Z"), first_letters)

READERS = {"1.1": Reader11, "1.2": Reader12}
BUILDER = yaml.constructor.SafeConstructor()


class NotJson(yaml.YAMLError):
    pass


JSON_PART = re.compile(
    r"""(?P<space>\s+)|(?P<comment>//[^\r\n]*|/\*.*?\*/)|(?P<text>"(?:[^"\\\r\n]|\\.)*")|(?P<mark>[][{}:,])|(?P<word>[^][{}:,"/\s]+)""", re.DOTALL
)
JSON_WORDS = (("bool", r"true|false"), ("null", r"null"), ("int", r"-?(0|[1-9][0-9]*)"), ("float", r"-?(0|[1-9][0-9]*)(\.[0-9]+)?([eE][-+]?[0-9]+)?"))


def json_parts(text):
    """The kind of each part, its text and its place."""
    position = 0
    while position < len(text):
        part = JSON_PART.match(text, position)
        if not part:
            raise NotJson(f"no JSON at character {position}")
        yield part.lastgroup, part.group(), position
        position = part.end()


def compose_json(text):
    """The same nodes as those of PyYAML. Comments and a comma behind the last entry are allowed, as in VS Code."""
    starts = [0, *(match.end() for match in re.finditer(r"\r\n|\r|\n", text))]
    parts = [part for part in json_parts(text) if part[0] not in ("space", "comment")] + [("end", "", len(text))]
    parts.reverse()

    def mark(index):
        line = bisect.bisect_right(starts, index) - 1
        return yaml.Mark("json", index, line, index - starts[line], None, None)

    def take(*wanted):
        kind, content, start = parts.pop()
        if content not in wanted:
            raise NotJson(f"{content!r} at character {start}")
        return content, mark(start + len(content))

    def scalar():
        kind, content, start = parts.pop()
        if kind == "text":
            tag, value = TEXT, json.loads(content, strict=False)
        else:
            tag = next((STANDARD + name for name, pattern in JSON_WORDS if kind == "word" and re.fullmatch(pattern, content)), None)
            value = content
            if not tag:
                raise NotJson(f"{content!r} at character {start}")
        return yaml.ScalarNode(tag, value, mark(start), mark(start + len(content)), style='"' if kind == "text" else None)

    def node():
        _, content, start = parts[-1]
        if content not in ("{", "["):
            return scalar()
        parts.pop()
        close, entries = {"{": "}", "[": "]"}[content], []
        while parts[-1][1] != close:
            if content == "{":
                key = scalar()
                take(":")
                entries.append((key, node()))
            else:
                entries.append(node())
            if parts[-1][1] != close:
                take(",")
        _, end = take(close)
        kind, tag = (yaml.MappingNode, "map") if content == "{" else (yaml.SequenceNode, "seq")
        return kind(STANDARD + tag, entries, mark(start), end, flow_style=True)

    root = node()
    if parts[-1][0] != "end":
        raise NotJson("more than one value")
    return [root]


def compose(data, version):
    text = data.decode("utf-8-sig")
    return compose_json(text) if version == JSON else list(yaml.compose_all(text, Loader=READERS[version]))


def scalar_meaning(node, version):
    kind, text = node.tag.removeprefix(STANDARD), node.value
    if version != "1.1" and kind == "int":
        return kind, int(text, 0) if text[:2] in ("0o", "0x") else int(text)
    if version != "1.1" and kind == "bool":
        return kind, text.lower() == "true"
    if kind in ("int", "float", "bool", "null", "timestamp"):
        try:
            return kind, repr(BUILDER.construct_object(node))
        except (ValueError, KeyError, yaml.YAMLError):
            pass
    return node.tag, text


def meaning(node, version, known):
    """Equal for two nodes that mean the same: the order of keys does not count, << and aliases are filled in."""
    if id(node) in known:
        return known[id(node)]
    if isinstance(node, yaml.ScalarNode):
        result = scalar_meaning(node, version)
    elif isinstance(node, yaml.SequenceNode):
        result = (node.tag, tuple(meaning(value, version, known) for value in node.value))
    else:
        own, merged = {}, {}
        for key, value in node.value:
            if key.tag == MERGE:
                for source in value.value if isinstance(value, yaml.SequenceNode) else [value]:
                    for name, content in meaning(source, version, known)[1]:
                        merged.setdefault(name, content)
            else:
                own[meaning(key, version, known)] = meaning(value, version, known)
        result = (node.tag, frozenset({**merged, **own}.items()))
    known[id(node)] = result
    return result


def meanings(documents, version):
    known = {}
    return [meaning(node, version, known) for node in documents]


def find(documents, number, path):
    node = documents[number]
    for step in path:
        node = node.value[step] if isinstance(step, int) else next(value for key, value in node.value if key.value == step)
    return node


def expected(data, change, versions=tuple(READERS)):
    """What each kind of reader should see after a change of the nodes."""
    result = {}
    for version in versions:
        documents = compose(data, version)
        change(documents)
        result[version] = meanings(documents, version)
    return result


def one_new_value(number, path, value, is_text):
    def change(documents):
        node = find(documents, number, path)
        node.tag, node.value = TEXT if is_text else NUMBER, value

    return change


def nothing(_documents):
    pass


def compared(wanted, data):
    """right, wrong, unreadable, or right for the readers of one version only."""
    fits = []
    try:
        for version, content in wanted.items():
            if meanings(compose(data, version), version) == content:
                fits.append(version)
    except (yaml.YAMLError, UnicodeDecodeError, RecursionError):
        return "unreadable"
    return "right" if len(fits) == len(wanted) else f"right for YAML {fits[0]}" if fits else "wrong"


# ---- counting ----

COMMENT = re.compile(r"(?<![^ \t\n])#[^\n]*")


def lines(data):
    found = data.decode("utf-8-sig", errors="replace").replace("\r\n", "\n").split("\n")
    return found[:-1] if found[-1] == "" else found


def common(old, new):
    """The length of the longest common subsequence. It is one fixed number, the output of a diff program is not."""
    start = 0
    while start < min(len(old), len(new)) and old[start] == new[start]:
        start += 1
    end = 0
    while end < min(len(old), len(new)) - start and old[-1 - end] == new[-1 - end]:
        end += 1
    old, new = old[start : len(old) - end], new[start : len(new) - end]
    places = collections.defaultdict(int)
    for index, line in enumerate(old):
        places[line] |= 1 << index
    full = rest = (1 << len(old)) - 1
    for line in new:
        hit = rest & places.get(line, 0)
        rest = ((rest + hit) | (rest - hit)) & full
    return start + end + len(old) - rest.bit_count()


def surroundings(data):
    """Every comment with the values before and behind it, and the number of blank lines outside of values."""
    text = data.decode("utf-8-sig").replace("\r\n", "\n")
    comments, blank, position = [], 0, 0
    # null, ~ and nothing are three ways to write the same, so they are no neighbours
    names, waiting = [None], []

    def look(start, end):
        for match in COMMENT.finditer(text, start, end):
            waiting.append(len(comments))
            comments.append((match.group().rstrip(), names[-1]))

    def pass_value(value):
        for index in waiting:
            comments[index] += (value,)
        waiting.clear()
        names.append(value)

    for token in yaml.scan(text, Loader=yaml.CSafeLoader):
        if not isinstance(token, yaml.ScalarToken):
            continue
        start, end = token.start_mark.index, token.end_mark.index
        look(position, start)
        blank += blank_lines(text, position, start)
        if token.style in ("|", ">"):
            header = text[start:end].partition("\n")[0]
            look(start, start + len(header))
            if "+" not in header.partition("#")[0]:
                end = start + len(text[start:end].rstrip())
        if token.style or token.value not in ("null", "Null", "NULL", "~"):
            pass_value(token.value)
        position = end
    look(position, len(text))
    pass_value(None)
    return comments, blank + blank_lines(text, position, len(text))


def json_surroundings(data):
    """The same for JSON with comments. A comment over several lines may move with its lines."""
    text = data.decode("utf-8-sig").replace("\r\n", "\n")
    comments, blank, before, waiting = [], 0, None, []
    for kind, content, start in [*json_parts(text), ("text", "null", len(text))]:
        if kind == "space":
            blank += blank_lines(text, start, start + len(content))
        elif kind == "comment":
            waiting.append("\n".join(line.strip() for line in content.split("\n")))
        elif kind in ("text", "word"):
            value = json.loads(content, strict=False) if kind == "text" else content
            comments += [(comment, before, value) for comment in waiting]
            waiting, before = [], value
    return comments, blank


def blank_lines(text, start, end):
    full = text[start:end] if start == 0 or text[start - 1] == "\n" else text[start:end].partition("\n")[2]
    return sum(not line.strip() for line in full.split("\n")[:-1])


def count(before, after, own=(), more=0, renamed=None, look=surroundings):
    """Lines, comments and blank lines that changed without need.

    own: the lines on which the change was asked for. more: how many new lines were asked for. renamed: the new value and the old one.
    """
    old, new = lines(before), lines(after)
    rest = [line for index, line in enumerate(old) if index not in own]
    kept = common(rest, new)
    removed, added = len(rest) - kept, max(0, len(new) - kept - (len(old) - len(rest)) - more)
    old_comments, old_blank = look(before)
    new_comments, new_blank = look(after)
    texts = collections.Counter(text for text, *_ in old_comments)
    lost = (texts - collections.Counter(text for text, *_ in new_comments)).total()
    renamed = renamed or {}
    placed = [
        collections.Counter((text, *(renamed.get(value, value) for value in around)) for text, *around in found)
        for found in (old_comments, new_comments)
    ]
    return {
        "lines": len(old),
        "other lines": max(removed, added),
        "comments": len(old_comments),
        "comments lost": lost,
        "comments moved": (placed[0] - placed[1]).total() - lost,
        "blank lines": old_blank,
        "blank lines lost": max(0, old_blank - new_blank),
        "same bytes": before == after,
    }


# ---- files and values ----

SHORT, LONG_TEXT, BLOCK = "short", "long", "block"


@dataclasses.dataclass(frozen=True)
class Case:
    """A file and the value in it that is changed."""

    name: str
    kind: str
    data: bytes
    documents: int
    number: int
    path: tuple
    old: str
    is_text: bool
    own: tuple
    written: str
    quote: str
    layout: tuple
    told_by: tuple = ()
    sort: str = SHORT

    @property
    def new(self):
        """A number gets 1 more. A text gets -new at its end, before the line break of a block text."""
        text = self.old.rstrip("\n") if self.sort == BLOCK else self.old
        return text + "-new" + self.old[len(text) :] if self.is_text else str(int(self.old) + 1)

    @property
    def lines(self):
        return self.data.count(b"\n")

    @property
    def file(self):
        """Some programs know JSON with comments by the name of the file."""
        return self.name.rsplit("/", 1)[1] if self.kind in JSON_KINDS else FILE

    def rewritten(self, value):
        """The text of the file for another value, in the same quotes."""
        if self.old in self.written:
            return self.written.replace(self.old, value, 1)
        if self.sort != BLOCK:
            return self.written + value.removeprefix(self.old)
        text = self.written.rstrip()
        return text + value.rstrip("\n").removeprefix(self.old.rstrip("\n")) + self.written[len(text) :]


def children(node):
    if isinstance(node, yaml.MappingNode):
        return [part for pair in node.value for part in pair]
    return node.value if isinstance(node, yaml.SequenceNode) else []


def entries(node):
    return {key.value: value for key, value in node.value if isinstance(key, yaml.ScalarNode)} if isinstance(node, yaml.MappingNode) else {}


def visit(node, visits):
    """Counts the ways to each node. More than one means an alias."""
    visits[id(node)] += 1
    if visits[id(node)] == 1:
        for child in children(node):
            visit(child, visits)


def sort_of(node):
    """short: a whole number or a text of at most 100 characters. long: any other text in or without quotes. block: a text behind | or >."""
    if node.tag == NUMBER and not node.style and re.fullmatch(r"-?(0|[1-9][0-9]{0,14})", node.value):
        return SHORT
    if node.tag != TEXT or not node.value:
        return None
    if node.style in ("|", ">"):
        return BLOCK if node.value.strip() else None
    return SHORT if "\n" not in node.value and len(node.value) <= 100 else LONG_TEXT


def values(node, path, visits, sort=SHORT):
    """All values of a sort that have one clear place."""
    if visits[id(node)] > 1:
        return
    if isinstance(node, yaml.MappingNode):
        names = collections.Counter(key.value for key, _ in node.value if isinstance(key, yaml.ScalarNode))
        for key, value in node.value:
            if key.tag == TEXT and key.value != "<<" and names[key.value] == 1:
                yield from values(value, (*path, key.value), visits, sort)
    elif isinstance(node, yaml.SequenceNode):
        for index, value in enumerate(node.value):
            yield from values(value, (*path, index), visits, sort)
    elif path and sort_of(node) == sort:
        yield path, node


def is_template(node):
    """{{ x }} without quotes is read as a map inside a key."""
    if isinstance(node, yaml.MappingNode) and any(not isinstance(key, yaml.ScalarNode) for key, _ in node.value):
        return True
    return any(is_template(child) for child in children(node))


def layout(documents):
    """The most common indentation of maps and of lists below a key."""
    found = {yaml.MappingNode: collections.Counter(), yaml.SequenceNode: collections.Counter()}
    waiting = list(documents)
    while waiting:
        node = waiting.pop()
        waiting += children(node)
        if isinstance(node, yaml.MappingNode) and not node.flow_style:
            for key, value in node.value:
                if type(value) in found and not value.flow_style and value.start_mark.line > key.start_mark.line:
                    found[type(value)][value.start_mark.column - key.start_mark.column] += 1
    maps, lists = (counter.most_common(1) for counter in found.values())
    return (maps[0][0] if maps else 2), (max(0, lists[0][0]) if lists else 0)


def told_by(documents, number):
    """One or two texts near the top that only this document has, for tools that cannot count documents."""
    found = []
    for document in documents:
        near = {(key,): value for key, value in entries(document).items()}
        near |= {(*path, key): value for path, node in [*near.items()] for key, value in entries(node).items()}
        found.append({path: node.value for path, node in near.items() if node.tag == TEXT and node.style not in ("|", ">")})
    own, others = found[number].items(), found[:number] + found[number + 1 :]
    for size in (1, 2):
        for texts in itertools.combinations(own, size):
            if not any(all(other.get(path) == text for path, text in texts) for other in others):
                return texts
    return ()


def lines_of(node, data):
    """The numbers of the lines on which a value stands."""
    written = data.decode("utf-8-sig")[node.start_mark.index : node.end_mark.index]
    # blank lines behind a block text are only a part of it with a plus sign
    is_kept = node.style in ("|", ">") and "+" in written.partition("\n")[0].partition("#")[0]
    start = node.start_mark.line
    return tuple(range(start, start + len(lines((written if is_kept else written.rstrip()).encode()))))


def make_case(kind, repository, path, data, seed, sort=SHORT):
    """The value with the smallest checksum is chosen, so everybody gets the same one."""
    documents = compose(data, JSON if kind in JSON_KINDS else "1.1")
    if any(is_template(document) for document in documents):
        return None
    visits = collections.Counter()
    for document in documents:
        visit(document, visits)
    found = [(number, *value) for number, document in enumerate(documents) for value in values(document, (), visits, sort)]
    if kind == "large":
        # these are only for the time, so every tool should be able to change the value
        found = [value for value in found if value[2].start_mark.line == value[2].end_mark.line]
    if not found:
        return None
    number, place, node = min(found, key=lambda value: sha256(f"{seed} {repository} {path} {value[0]} {json.dumps(value[1])}".encode()))
    written = data.decode("utf-8-sig")[node.start_mark.index : node.end_mark.index]
    is_quoted = node.style in ("'", '"')
    return Case(
        name=f"{repository}/{path}",
        kind=kind,
        data=data,
        documents=len(documents),
        number=number,
        path=place,
        old=node.value,
        is_text=node.tag == TEXT,
        own=lines_of(node, data),
        written=written[1:-1] if is_quoted else written,
        quote=node.style if is_quoted else "",
        layout=layout(documents),
        told_by=told_by(documents, number) if len(documents) > 1 else (),
        sort=sort,
    )


# ---- the commands ----

YQ_LAYOUTS = (["-I2"], ["-I2", "-c"], ["-I4"], ["-I4", "-c"])
CHOSEN = "NEW"  # yq reads the new text from this variable


def dots(path):
    return "." + "".join(f"[{json.dumps(step, ensure_ascii=False)}]" for step in path)


def pointer(path):
    return "".join("/" + str(step).replace("~", "~0").replace("/", "~1") for step in path)


def selector(path):
    """yerba has no way to write a key with a dot, but a star fits every key."""
    return "".join(f"[{step}]" if isinstance(step, int) else ".*" if "." in step else f".{step}" for step in path).removeprefix(".")


def in_rt(case, value):
    """yaml-rt takes the value as YAML, and so does fig with --raw. A block text starts with two spaces there, whatever the depth in the file."""
    if case.sort == LONG_TEXT:
        return json.dumps(value, ensure_ascii=False)
    if case.sort == SHORT:
        return case.quote + case.rewritten(value) + case.quote
    head, *text = case.rewritten(value).split("\n")
    depth = min(len(line) - len(line.lstrip(" ")) for line in text if line.strip())
    return "\n".join([head, *("  " + line[depth:] if len(line) > depth else "" for line in text)])


def in_fig(path):
    return "".join(f"[{json.dumps(step, ensure_ascii=False)}]" for step in path)


def in_stury(case):
    """stury chooses a document by its content."""
    return " and ".join(f"{dots(path)}? == {json.dumps(text, ensure_ascii=False)}" for path, text in case.told_by)


def in_yq(case):
    return f"select(di == {case.number}) | {dots(case.path)}" if case.documents > 1 else dots(case.path)


@dataclasses.dataclass(frozen=True)
class Piped:
    """A program that reads the file from its input. With new_file its output replaces the file."""

    words: tuple
    new_file: bool = False


def in_dasel(case, change="", others="$this"):
    """dasel chooses a document by its content, it has no number for it."""
    place = "$this" + dots(case.path)[1:] + change
    if case.documents == 1:
        return place
    tests = [f"($this{dots(path)[1:]} ?? \"\") == {json.dumps(text, ensure_ascii=False)}" for path, text in case.told_by]
    return f"if ({' && '.join(tests)}) {{ {place} }} else {{ {others} }}"


def for_sed(text):
    return re.sub(r"([\\.*\[\]^$|&])", r"\\\1", text)


def with_sed(case, value):
    """yq finds the place, and sed changes the text there."""
    if len(case.own) == 1:
        # not with <( ), because then nobody would count the time and the memory of yq
        place = shlex.quote(f"{in_yq(case)} | (line, column - 1)")
        old, new = (for_sed(text) for text in (case.written, case.rewritten(value)))
        start, rest = shlex.quote(r"s|^\(.\{"), shlex.quote(rf"\}}{case.quote}\){old}|\1{new}|")
        return f'at=($(yq {place} {FILE})) && sed -i "${{at[0]}}"{start}"${{at[1]}}"{rest} {FILE}'
    # only the last line of the text gets longer
    more = for_sed(value.rstrip("\n").removeprefix(case.old.rstrip("\n")))
    if case.written.startswith("|"):
        place, change = r'line + (sub("\n+$", "") | split("\n") | length)', f"s|$|{more}|"
    else:
        last = for_sed(case.written.rstrip().rpartition("\n")[2].strip())
        end = "$" if case.sort == BLOCK else case.quote
        place, change = "line", rf",\|^ *{last}{end}|s|^\( *{last}\){end}|\1{more}{case.quote}|"
    return f'line=$(yq {shlex.quote(f"{in_yq(case)} | {place}")} {FILE}) && sed -i "$line"{shlex.quote(change)} {FILE}'


def with_layouts(command):
    return [command.replace("LAYOUT", " ".join(flags)) for flags in YQ_LAYOUTS]


def change_commands(case, value):
    """The command of each tool. With several, the best result of each file counts. None: the tool cannot choose the document."""
    place, alone = dots(case.path), case.documents == 1
    literal = json.dumps(value, ensure_ascii=False) if case.is_text else value
    in_confq = [] if alone else ["--document", str(case.number + 1)]
    rt_document = [] if alone else ["--doc", str(case.number)]
    with_yq = f"({in_yq(case)}) = " + (f"strenv({CHOSEN})" if case.is_text else value)
    in_quotes = case.quote + case.rewritten(value) + case.quote
    for_yerba = [] if case.is_text and case.sort == SHORT else ["--plain"]
    in_yerba = value if case.sort == SHORT else in_quotes.rstrip()
    for_fig = [(["--string"] if case.is_text else [], value)]
    if case.sort == BLOCK:
        for_fig.insert(0, (["--raw"], in_rt(case, value).rstrip("\n")))
    one_yq, patch = shlex.quote(with_yq), f"patch -s --no-backup-if-mismatch {FILE}"
    python_yq = ["python-yq", "-i", "-Y", "-w", "0", "--yml-out-ver", "1.2"]
    in_jq = [f"{place} = {literal}"] if alone else ["-s", f"(.[{case.number}]{place[1:]} = {literal}) | .[]"]
    ruamel = ["ruamel_set.py", FILE, str(case.number), json.dumps(case.path), json.dumps(value if case.is_text else int(value))]
    return {
        "confq": [["confq", "set", *in_confq, *(["--text"] if case.is_text else []), "--", FILE, pointer(case.path), value]],
        "yq": [["yq", "-i", with_yq, FILE]],
        "yq, best layout": [["yq", "-i", *flags, with_yq, FILE] for flags in YQ_LAYOUTS],
        "yq for the place, then sed": [with_sed(case, value)],
        "yq-keep": [["yq-keep", with_yq, FILE]],
        "yq, then diff and patch": [
            command for flags in ("-Bw", "-B") for command in with_layouts(f"yq LAYOUT {one_yq} {FILE} | diff {flags} {FILE} - | {patch}")
        ],
        "yq twice, then diff and patch": with_layouts(
            f"yq LAYOUT {one_yq} {FILE} > new.yml && yq LAYOUT . {FILE} | diff -B - new.yml | {patch}"
        ),
        "yqr": [["yqr", "-i", f"{place} = {literal}", FILE]] if alone else None,
        "edikt": [["edikt", "-i", f"{'' if alone else f'^d{case.number}'}{place} = {literal}", FILE]],
        "fig": [["fig", "set", *flags, "--", FILE, in_fig(case.path), text] for flags, text in for_fig] if alone else None,
        "stury": [["stury", "edit", "-i", *([] if alone else ["--doc-where", in_stury(case)]), f"{place} = {literal}", FILE]]
        if alone or case.told_by
        else None,
        "yaml-rt": [["yaml-rt", "replace", "-i", *rt_document, f"--value={in_rt(case, value)}", "--", pointer(case.path), FILE]],
        "yerba": [["yerba", "set", *for_yerba, "--", FILE, selector(case.path), in_yerba]] if alone else None,
        "yq (Python)": [[*python_yq, *flags, *in_jq, FILE] for flags in ([], ["--indentless"])],
        "ruamel.yaml": [ruamel],
        "ruamel.yaml, best layout": [[*ruamel, *map(str, case.layout)]],
        "dasel": [Piped(("dasel", "-i", "yaml", "--root", in_dasel(case, f" = {literal}")), new_file=True)]
        if alone or case.told_by
        else None,
    }


def read_commands(case):
    place, alone = dots(case.path), case.documents == 1
    return {
        "confq": ["confq", "get", *([] if alone else ["--document", str(case.number + 1)]), "--", FILE, pointer(case.path)],
        "yq": ["yq", in_yq(case), FILE],
        "yqr": ["yqr", "-r", place, FILE] if alone else None,
        "edikt": ["edikt", "-r", ("" if alone else f"^d{case.number}") + place, FILE],
        "fig": ["fig", "get", "--", FILE, in_fig(case.path)] if alone else None,
        "stury": ["stury", "-r", place if alone else f"select({in_stury(case)}) | {place}", FILE] if alone or case.told_by else None,
        "yaml-rt": ["yaml-rt", "get", *([] if alone else ["--doc", str(case.number)]), "--", pointer(case.path), FILE],
        "yerba": ["yerba", "get", "--raw", "--", FILE, selector(case.path)] if alone else None,
        "yq (Python)": ["python-yq", "-r", *([place] if alone else ["-s", f".[{case.number}]{place[1:]}"]), FILE],
        "dasel": Piped(("dasel", *([] if alone else ["--unstable"]), "-i", "yaml", "-o", "plain", in_dasel(case, others="ignore()")))
        if alone or case.told_by
        else None,
    }


def json_commands(case, value):
    """Change a value in JSON with comments. fig reads a comma behind the last entry only as JSON5."""
    place, literal = dots(case.path), json.dumps(value, ensure_ascii=False) if case.is_text else value
    is_text = ["--string"] if case.is_text else []
    return {
        "confq": [["confq", "set", *(["--text"] if case.is_text else []), "--", case.file, pointer(case.path), value]],
        "edikt": [["edikt", "-i", f"{place} = {literal}", case.file]],
        "fig": [["fig", "set", "--lang", kind, *is_text, "--", case.file, in_fig(case.path), value] for kind in ("jsonc", "json5")],
        "stury": [["stury", "edit", "-i", "--from", "jsonc", f"{place} = {literal}", case.file]],
        "yq": [["yq", "-i", f"{place} = " + (f"strenv({CHOSEN})" if case.is_text else value), case.file]],
        "jq": [Piped(("jq", f"{place} = {literal}"), new_file=True)],
        "dasel": [Piped(("dasel", "-i", "json", "--root", f"$this{place[1:]} = {literal}"), new_file=True)],
    }


SERVICES_TO_PARTS = {
    "confq": [f"confq split {FILE} --at services -o parts && confq combine parts --into {FILE} --at services"],
    "yq": with_layouts(
        f"""yq -s '"parts/" + (.services | keys | .[0]) + ".yml"' 'explode(.) | .services[] | {{"services": {{key: .}}}}' {FILE} """
        f"""&& yq ea -i LAYOUT '. as $part ireduce ({{}}; . * $part)' {FILE} parts/*.yml"""
    ),
}
DOCUMENTS_TO_PARTS = {
    "confq": [f"confq split {FILE} -o parts && confq combine parts --into {FILE}"],
    "yq": with_layouts(
        f"""yq LAYOUT -s '"parts/" + ($index + 1000 | tostring) + ".yml"' {FILE} && yq LAYOUT '.' parts/*.yml > {FILE}"""
    ),
    "csplit and cat": [f"csplit -s -z -n 4 -f part- {FILE} '/^---/' '{{*}}' && cat part-* > {FILE}"],
}
OBJECTS_TO_FILES = {
    "confq": [f"confq split {FILE} -o parts"],
    "yq": with_layouts(f"""yq LAYOUT --no-doc -s '"parts/" + .kind + "-" + .metadata.name' {FILE}"""),
    "kubectl-slice": [f"kubectl-slice -f {FILE} -o parts"],
}
WITHOUT_RESTART = {
    "confq": [f"confq get --path {FILE} 'services[*]' --without 'services[*].restart' | sed 's/^services\\.//'"],
    "yq": [f"yq '.services[] | select(has(\"restart\") | not) | key' {FILE}"],
    "yq (Python)": [f"python-yq -r '.services | to_entries | .[] | select(.value.restart == null) | .key' {FILE}"],
    "stury": [f"""stury -r '.services | to_entries | .[] | select(.value | has("restart") | not) | .key' {FILE}"""],
    "edikt": [f"""edikt '.services | to_entries | .[] | select(.value | has("restart") | not) | .key' {FILE}"""],
    "yaml-rt": [f"""yaml-rt query '$.services[?!@.restart]' {FILE} | grep -oP '^"/services/\\K[^"]*'"""],
    "yerba": [
        f"""yerba get {FILE} 'services.*' --condition ".restart not_contains ''" --select '.*' --raw """
        """| grep -oP '"__selector":"services\\.\\K[^"]*'"""
    ],
    "yqr": [
        f"paste <(yqr -r '.services | to_entries[] | .key' {FILE}) <(yqr -r '.services[].restart' {FILE}) "
        """| awk '$2 == "null" { print $1 }'"""
    ],
    "dasel": [
        f"""dasel -i yaml -o plain 'services.entries().filter(value.has("restart") == false).map(key).join("\\n")' < {FILE}""",
    ],
}
ALL_RESTART = {
    "confq": [f"confq set {FILE} 'services[*].restart' unless-stopped"],
    "yq": with_layouts(f"yq -i LAYOUT '.services[].restart = \"unless-stopped\"' {FILE}"),
    "yq writes for sed": [
        """yq '.services[] | ((select(has("restart")) | .restart | (line | tostring) + "s/: .*/: unless-stopped/"), """
        """(select(has("restart") | not) | (line | tostring) + "i\\\\" + (" " * (column - 1)) + "restart: unless-stopped"))' """
        f"{FILE} | sed -i -f - {FILE}"
    ],
    "yq-keep": [f"yq-keep '.services[].restart = \"unless-stopped\"' {FILE}"],
    "yq (Python)": [
        f'python-yq -i -Y -w 0 {flag}\'(.services[] | select(type == "object")).restart = "unless-stopped"\' {FILE}'
        for flag in ("", "--indentless ")
    ],
    "stury": [f"stury edit -i '.services[].restart = \"unless-stopped\"' {FILE}"],
    "edikt": [f"edikt -i '(.services | .[]).restart = \"unless-stopped\"' {FILE}"],
    "yaml-rt": [
        f"""yaml-rt query '$.services[*]' {FILE} | sed -n 's|^"\\(/services/[^"]*\\)": .*|- {{op: add, path: "\\1/restart", value: unless-stopped}}|p' """
        f"> patch.yml && yaml-rt patch -i --patch-file patch.yml {FILE}"
    ],
    "yerba": [
        f"""yerba get {FILE} 'services.*' --select '.*' --raw | sed "s|.*\\"__selector\\":\\"\\([^\\"]*\\)\\".*"""
        """|- insert: {selector: \\1.restart, value: unless-stopped, condition: \\".restart not_contains ''\\"}"""
        f"""\\n- set: {{selector: \\1.restart, value: unless-stopped}}|; 1s|^|pipeline:\\n|" > Yerbafile && yerba apply {FILE}"""
    ],
    "dasel": [
        f"""dasel -i yaml --root 'services = services.mapValues({{$this..., "restart": "unless-stopped"}})' < {FILE} > new.yml && mv new.yml {FILE}"""
    ],
}
# all programs of Linux that the commands use
USUAL_PROGRAMS = ("awk", "cat", "csplit", "diff", "grep", "mv", "paste", "patch", "sed")
TIME = "/usr/bin/time"  # bash has a time of its own that shows no memory
USUAL_PLACES = "/usr/bin:/bin"


# ---- running ----


@dataclasses.dataclass
class Outcome:
    code: int | None  # None: stopped at the time limit
    output: str
    errors: str
    seconds: float
    programs: int = 0


def words(command):
    return ["bash", "-c", command] if isinstance(command, str) else command.words if isinstance(command, Piped) else command


def shown(command, new="", file=FILE):
    """The command as a person would type it."""
    text = command if isinstance(command, str) else shlex.join(words(command))
    if isinstance(command, Piped):
        text += f" < {file}" + (f" > new.yml && mv new.yml {file}" if command.new_file else "")
    return f"{CHOSEN}={shlex.quote(new)} {text}" if f"strenv({CHOSEN})" in text else text


def run(command, folder, new="", limit=60, watcher=(), counted=False, file=FILE):
    programs, started = OUTPUT / ("counters" if counted else "programs"), pathlib.Path(folder, "started")
    environment = {"PATH": f"{programs}:{USUAL_PLACES}", "HOME": str(folder), "TMPDIR": str(folder), "LC_ALL": "C.UTF-8"}
    environment |= {CHOSEN: new, "STARTED": str(started)}
    file, written = pathlib.Path(folder, file), pathlib.Path(folder, "new.yml")
    piped = isinstance(command, Piped)
    with contextlib.ExitStack() as files:
        given = files.enter_context(file.open("rb")) if piped else subprocess.DEVNULL
        taken = files.enter_context(written.open("wb")) if piped and command.new_file else subprocess.PIPE
        start = time.perf_counter()
        process = subprocess.Popen(
            [*watcher, *words(command)],
            cwd=folder,
            env=environment,
            start_new_session=True,
            stdin=given,
            stdout=taken,
            stderr=subprocess.PIPE,
        )
        try:
            output, errors = process.communicate(timeout=limit)
            code = process.returncode
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            (output, errors), code = process.communicate(), None
        seconds = time.perf_counter() - start
    if piped and command.new_file and code == 0:
        written.replace(file)
    number = len(started.read_text().split()) if counted and started.exists() else 0
    return Outcome(code, (output or b"").decode(errors="replace"), errors.decode(errors="replace"), seconds, number)


def fresh_folder():
    return tempfile.TemporaryDirectory(dir=OUTPUT / "work", ignore_cleanup_errors=True)


def judge(before, after, outcome, wanted, own=(), more=0, renamed=None):
    """One word for what happened, and the counts if there is something to count."""
    row = {"message": (outcome.errors or outcome.output).strip()[:300]} if outcome.code != 0 else {}
    if outcome.code is None:
        return {"result": "time limit", **row}
    if outcome.code:
        return {"result": "refused" if before == after else "failed", **row}
    result = compared(wanted, after)
    if before == after and result != "right":
        return {"result": "nothing done"}
    look = json_surroundings if JSON in wanted else surroundings
    return {"result": result} if result == "unreadable" else {"result": result, **count(before, after, own, more, renamed, look)}


def rank(row):
    order = ("right", "right for YAML 1.2", "right for YAML 1.1")
    return order.index(row["result"]) if row["result"] in order else 9, row.get("other lines", 0), row.get("comments lost", 0)


def attempt(command, data, new, wanted, own=(), more=0, renamed=None, counted=False, name=FILE):
    with fresh_folder() as folder:
        file = pathlib.Path(folder, name)
        file.write_bytes(data)
        outcome = run(command, folder, new, counted=counted, file=name)
        after = file.read_bytes() if file.exists() else b""
        row = {"command": shown(command, new, name), **({"programs": outcome.programs} if counted else {})}
        return {**row, **judge(data, after, outcome, wanted, own, more, renamed)}, after


def best(attempts):
    """The best of several attempts, and which one it was."""
    index = min(range(len(attempts)), key=lambda index: rank(attempts[index][0]))
    return index, *attempts[index]


def change_task(case):
    """Change a value, set it to what it already is, and change it in the file that the tool wrote itself."""
    wanted = expected(case.data, one_new_value(case.number, case.path, case.new, case.is_text))
    unchanged = expected(case.data, nothing)
    same_commands = change_commands(case, case.old)
    for tool, commands in change_commands(case, case.new).items():
        if commands is None:
            yield {"task": "change", "tool": tool, "result": "cannot"}
            continue
        index, row, _ = best(
            [attempt(command, case.data, case.new, wanted, case.own, renamed={case.new: case.old}) for command in commands]
        )
        yield {"task": "change", "tool": tool, **row}
        row, written = attempt(same_commands[tool][index], case.data, case.old, unchanged)
        if row["result"] == "nothing done":
            row = {**row, "result": "right"}
        yield {"task": "same", "tool": tool, **row}
        if not row["result"].startswith("right"):
            continue
        node = find(compose(written, "1.1"), case.number, case.path)
        own = tuple(range(node.start_mark.line, node.end_mark.line + 1))
        again = expected(written, one_new_value(case.number, case.path, case.new, case.is_text))
        row, _ = attempt(commands[index], written, case.new, again, own, renamed={case.new: case.old})
        yield {"task": "again", "tool": tool, **row}


def hard_task(case):
    """Change a long text or a block text. Only its last line has to be different then."""
    wanted = expected(case.data, one_new_value(case.number, case.path, case.new, case.is_text))

    def changed(command):
        row, after = attempt(command, case.data, case.new, wanted, case.own, renamed={case.new: case.old})
        if is_right(row):
            # a tool may write the text on more lines than before, they are no other lines
            text = lines_of(find(compose(after, "1.1"), case.number, case.path), after)
            row |= count(case.data, after, case.own, max(0, len(text) - len(case.own)), {case.new: case.old})
            row["only the last line"] = count(case.data, after, case.own[-1:])["other lines"] == 0
        return row, after

    for tool, commands in change_commands(case, case.new).items():
        if commands is None:
            yield {"task": case.sort, "tool": tool, "result": "cannot"}
            continue
        _, row, _ = best([changed(command) for command in commands])
        yield {"task": case.sort, "tool": tool, **row}


def json_task(case):
    """Change a value in JSON with comments, counted in the same way as in YAML."""
    wanted = expected(case.data, one_new_value(case.number, case.path, case.new, case.is_text), [JSON])
    for tool, commands in json_commands(case, case.new).items():
        attempts = [attempt(command, case.data, case.new, wanted, case.own, renamed={case.new: case.old}, name=case.file) for command in commands]
        yield {"task": "json", "tool": tool, **best(attempts)[1]}


def read_task(case):
    for tool, command in read_commands(case).items():
        if command is None:
            yield {"task": "read", "tool": tool, "result": "cannot"}
            continue
        with fresh_folder() as folder:
            pathlib.Path(folder, FILE).write_bytes(case.data)
            outcome = run(command, folder)
        text = outcome.output.removesuffix("\n")
        result = (
            "refused"
            if outcome.code != 0
            else "right"
            if text == case.old
            else "right in quotes"
            if text[1:-1] == case.old
            else "other text"
        )
        yield {"task": "read", "tool": tool, "command": shown(command), "result": result, "output": outcome.output[:200]}


def back_task(case, task, recipes):
    """Take the file apart and put it back without a change."""
    wanted = expected(case.data, nothing)
    for tool, commands in recipes.items():
        _, row, _ = best([attempt(command, case.data, "", wanted, counted=True) for command in commands])
        yield {"task": task, "tool": tool, **row}


def objects_task(case):
    """One file for each Kubernetes object. The names of the files are up to the tool."""
    wanted = {version: collections.Counter(content) for version, content in expected(case.data, nothing).items()}
    old = collections.Counter(line for line in lines(case.data) if line.strip() and line[:3] not in ("---", "..."))
    for tool, commands in OBJECTS_TO_FILES.items():
        rows = []
        for command in commands:
            with fresh_folder() as folder:
                pathlib.Path(folder, FILE).write_bytes(case.data)
                outcome = run(command, folder, counted=True)
                parts = [part.read_bytes() for part in sorted(pathlib.Path(folder, "parts").rglob("*")) if part.is_file()]
            row = {"task": "objects", "tool": tool, "programs": outcome.programs, "command": shown(command), "files": len(parts)}
            if outcome.code != 0:
                rows.append({**row, "result": "refused", "message": outcome.errors[:300]})
                continue
            found = {
                version: collections.Counter(content for part in parts for content in meanings(compose(part, version), version))
                for version in READERS
            }
            lost = old - collections.Counter(line for part in parts for line in lines(part))
            rows.append({**row, "result": "right" if found == wanted else "wrong", "other lines": lost.total()})
        yield min(rows, key=rank)


def services(documents):
    return next(value for key, value in documents[0].value if key.value == "services").value


def list_tasks(case):
    """A question over all services, and the same value at every service."""
    documents = compose(case.data, "1.1")
    known = [
        (name.value, {key.value: value for key, value in node.value}, node)
        for name, node in services(documents)
        if isinstance(node, yaml.MappingNode)
    ]
    without = [name for name, keys, _ in known if "restart" not in keys]
    for tool, commands in WITHOUT_RESTART.items():
        if commands is None:
            yield {"task": "question", "tool": tool, "result": "cannot"}
            continue
        for command in commands:
            with fresh_folder() as folder:
                pathlib.Path(folder, FILE).write_bytes(case.data)
                outcome = run(command, folder, counted=True)
            # yq warns about << and is right, grep ends with 1 if there is no such service
            failed = outcome.code != 0 and (outcome.errors or outcome.code is None)
            result = "right" if outcome.output.split() == without and not failed else "wrong"
            yield {"task": "question", "tool": tool, "programs": outcome.programs, "command": command, "result": result}

    def change(documents):
        for _, node in services(documents):
            if isinstance(node, yaml.MappingNode):
                node.value = [pair for pair in node.value if pair[0].value != "restart"]
                node.value.append((yaml.ScalarNode(TEXT, "restart"), yaml.ScalarNode(TEXT, "unless-stopped")))

    wanted = expected(case.data, change)
    own, more = set(), 0
    for _, keys, node in known:
        if "restart" in keys:
            own.add(keys["restart"].start_mark.line)
        elif node.flow_style:
            own.add(node.start_mark.line)
        else:
            more += 1
    for tool, commands in ALL_RESTART.items():
        _, row, _ = best([attempt(command, case.data, "", wanted, own, more, counted=True) for command in commands])
        yield {"task": "every service", "tool": tool, **row}


def examine(case):
    """All tasks for one file."""
    if case.sort != SHORT:
        about = {"file": case.name, "kind": case.kind, "documents": case.documents, "lines of the text": len(case.own)}
        return [{**about, **row} for row in hard_task(case)]
    if case.kind in JSON_KINDS:
        return [{"file": case.name, "kind": case.kind, "documents": 1, **row} for row in json_task(case)]
    rows = [*change_task(case), *read_task(case)]
    if case.kind == "compose":
        rows += [*back_task(case, "services", SERVICES_TO_PARTS), *list_tasks(case)]
    if case.documents > 1:
        rows += back_task(case, "documents", DOCUMENTS_TO_PARTS)
        rows += objects_task(case) if case.kind == "kubernetes" else []
    return [{"file": case.name, "kind": case.kind, "documents": case.documents, **row} for row in rows]


# ---- time and memory ----

LONG = 20  # seconds, after which a call is not repeated
LARGE = 1_000_000  # bytes
QUIET = 1  # so many processors may be at work for other programs, with more there are no times on the page


def used_by_others(seconds=2):
    """How many processors are at work while this program waits."""

    def look():
        times = [int(part) for part in pathlib.Path("/proc/stat").read_text().partition("\n")[0].split()[1:9]]
        return sum(times), times[3] + times[4]  # idle, and waiting for a disk

    before = look()
    time.sleep(seconds)
    total, idle = (new - old for new, old in zip(look(), before))
    return round((1 - idle / total) * os.cpu_count(), 1)


def timed(commands):
    """For diff and patch the one that is right for all timed files, else the first."""
    return next((command for command in commands if re.search(r"yq -I2 -c .*\| diff -B f\.yml", shown(command), re.DOTALL)), commands[0])


def measure(case, repeats, limit):
    """Wall time, computing time and memory of each tool, one after another and in another order each time."""
    is_large = len(case.data) > LARGE
    commands = {
        ("change", tool): timed(variants)
        for tool, variants in change_commands(case, case.new).items()
        if variants and tool not in ("yq, best layout", "ruamel.yaml")
    }
    commands |= {("read", tool): command for tool, command in read_commands(case).items() if command}
    commands["bash", "bash alone"] = "true"
    found = {key: {"seconds": [], "computing": [], "megabytes": []} for key in commands}
    written, keys = {}, list(commands)
    with fresh_folder() as folder:
        file, note = pathlib.Path(folder, FILE), pathlib.Path(folder, "memory")
        for turn in range(repeats + (not is_large)):
            # starting time costs a millisecond, so small files get a turn of their own for the memory
            with_memory, with_time = is_large or turn == repeats, turn < repeats
            for task, tool in keys[turn % len(keys) :] + keys[: turn % len(keys)]:
                row = found[task, tool]
                if (
                    "result" in row
                    or max(row["seconds"], default=0) > LONG
                    or task == "read"
                    and max(found["change", tool]["seconds"], default=0) > LONG
                ):
                    continue
                watcher = [TIME, "-q", "-f", "%M", "-o", str(note)] if with_memory else []
                file.write_bytes(case.data)
                before = resource.getrusage(resource.RUSAGE_CHILDREN)
                outcome = run(commands[task, tool], folder, case.new, limit, watcher)
                after = resource.getrusage(resource.RUSAGE_CHILDREN)
                if outcome.code != 0:
                    row["result"] = f"over {limit} s" if outcome.code is None else "refused"
                    row["message"] = (outcome.errors or outcome.output).strip()[:300]
                    continue
                if with_memory:
                    row["megabytes"].append(int(note.read_text().split()[-1]) / 1024)
                if with_time:
                    row["seconds"].append(outcome.seconds)
                    row["computing"].append(after.ru_utime + after.ru_stime - before.ru_utime - before.ru_stime)
                if task == "change":
                    written[tool] = file.read_bytes()
    rows = [
        {"file": case.name, "lines": case.lines, "bytes": len(case.data), "task": task, "tool": tool, **row}
        for (task, tool), row in found.items()
    ]
    return rows, written


def check(case, data):
    """Fast is only worth something if the result is right."""
    return compared(expected(case.data, one_new_value(case.number, case.path, case.new, case.is_text)), data)


# ---- the choice of the files ----

WANTED, MOST, FEWEST, SHORTEST = 40, 20, 10, 20
JSON_MOST, JSON_SHORTEST = 2, 10  # these files are short, and one project often has many that are nearly the same
LEFT_OUT = {"testdata", "vendor", "node_modules", "third_party"}


def is_kind(kind, path, documents):
    first, (*folders, name) = entries(documents[0]), path.split("/")
    if kind == "compose":
        return any({"image", "build"} & entries(service).keys() for service in entries(first.get("services")).values())
    if kind == "kubernetes":
        return all({"apiVersion", "kind"} <= entries(document).keys() for document in documents)
    if kind == "actions":
        return path.startswith(".github/workflows/") and "jobs" in first
    if kind == "openapi":
        return bool({"openapi", "swagger"} & first.keys()) and "paths" in first
    if kind == "helm":
        return name in ("values.yaml", "values.yml")
    if kind == "ansible":
        plays = documents[0].value if isinstance(documents[0], yaml.SequenceNode) else []
        in_folder = {"tasks", "handlers", "defaults", "vars", "group_vars", "host_vars", "playbooks"} & set(folders)
        return bool(in_folder) or any("hosts" in entries(play) for play in plays)
    return kind == "home-assistant" and not path.startswith(".github/")


def is_json_kind(data):
    """Without a comment it is plain JSON, which every tool can read."""
    return any(kind == "comment" for kind, *_ in json_parts(data.decode("utf-8-sig")))


def raw_address(repository, commit, path):
    return f"https://raw.githubusercontent.com/{repository}/{commit}/{urllib.parse.quote(path)}"


def files_of(repository, commit):
    """The mode, the checksum and the path of each file. GitHub cuts a very long list, and then git gives it."""
    tree = json.loads(ask(f"https://api.github.com/repos/{repository}/git/trees/{commit}?recursive=1"))
    if not tree["truncated"]:
        return [(entry["mode"], entry["sha"], entry["path"]) for entry in tree["tree"] if entry["type"] == "blob"]
    with tempfile.TemporaryDirectory() as folder:
        git = lambda *words: subprocess.run(["git", "-C", folder, *words], check=True, stdout=subprocess.PIPE, text=True).stdout
        git("init", "--quiet")
        git("fetch", "--quiet", "--depth=1", "--filter=blob:none", f"https://github.com/{repository}", commit)
        lines = git("ls-tree", "-r", "-z", commit).split("\0")
    return [(*line.split("\t")[0].split(" ")[::2], line.split("\t", 1)[1]) for line in lines if line]


def choose_files(source, seed, room):
    """The rule: in the order of their checksums, files of the kind that can be read and have at least 20 lines."""
    repository, commit, is_json = source["repository"], source["commit"], source["kind"] in JSON_KINDS
    pattern = {
        "helm": r"(.*/)?values\.ya?ml",
        "actions": r"\.github/workflows/.*\.ya?ml",
        "tsconfig": r"(.*/)?tsconfig[^/]*\.json",
        "settings": r"(.*/)?\.vscode/settings\.json",
    }.get(source["kind"], r".*\.ya?ml")
    files = {}
    for mode, checksum, path in files_of(repository, commit):
        if mode.startswith("100") and re.fullmatch(pattern, path) and not LEFT_OUT & set(path.split("/")[:-1]):
            files.setdefault(checksum, path)
    taken, passed_over = {}, collections.Counter()
    for checksum, path in sorted(files.items(), key=lambda file: sha256(f"{seed} {repository} {file[1]}".encode())):
        if len(taken) == room:
            break
        data = download(raw_address(repository, commit, path), checksum, git_checksum)
        try:
            documents = compose(data, JSON if is_json else "1.1")
        except (yaml.YAMLError, UnicodeDecodeError):
            passed_over["not readable"] += 1
            continue
        if data.count(b"\n") < (JSON_SHORTEST if is_json else SHORTEST):
            passed_over["too short"] += 1
        elif is_json_kind(data) and make_case(source["kind"], repository, path, data, seed) if is_json else documents and is_kind(source["kind"], path, documents):
            taken[path] = checksum
        else:
            passed_over["another kind"] += 1
    print(f"{repository}: passed over {dict(passed_over)}", flush=True)
    return taken


def choose(seed):
    """Goes through the repositories of files.json and writes the files that the rule gives."""
    listed = json.loads((HERE / "files.json").read_text())
    seed = seed or listed["seed"]
    chosen = collections.Counter()
    for source in listed["repositories"]:
        if source["kind"] == "large":
            continue
        kind, missing = source["kind"], WANTED - chosen[source["kind"]]
        room = JSON_MOST if kind in JSON_KINDS else max(FEWEST, min(MOST, missing))
        taken = choose_files(source, seed, room)
        source["files"] = dict(itertools.islice(taken.items(), missing))
        chosen[kind] += len(source["files"])
        print(f"{kind}: {len(source['files'])} files of {source['repository']}", flush=True)
    (HERE / "files.json").write_text(json.dumps({**listed, "seed": seed}, indent=2, ensure_ascii=False) + "\n")


# ---- the tables ----


def table(head, rows):
    return "\n".join("| " + " | ".join(map(str, row)) + " |" for row in [head, ["---"] * len(head), *rows]) + "\n"


def share(rows, fits):
    return f"{sum(bool(fits(row)) for row in rows)} of {len(rows)}"


def is_right(row):
    return row["result"].startswith("right")


def is_exact(row):
    return is_right(row) and row["other lines"] == 0


def by_tool(rows, **wanted):
    found = {}
    for row in rows:
        if all(row[key] == value for key, value in wanted.items()):
            found.setdefault(row["tool"], []).append(row)
    return found


def right_cell(rows):
    only = collections.Counter(row["result"] for row in rows if is_right(row) and row["result"] != "right")
    notes = [f"{number} more {result.removeprefix('right ')}{' only' if 'for' in result else ''}" for result, number in only.items()]
    return ", ".join([share(rows, lambda row: row["result"] == "right"), *notes])


def middle_and_most(rows):
    """The middle value, and the one that 90 of 100 files do not exceed."""
    found = sorted(row["other lines"] for row in rows if "other lines" in row)
    return (found[(len(found) - 1) // 2], found[math.ceil(len(found) * 0.9) - 1]) if found else ("-", "-")


def in_order_of_result(rows, task="change"):
    """The changes of each tool in files with one document. The best tool comes first."""
    found = by_tool([row for row in rows if row["documents"] == 1], task=task)
    return dict(sorted(found.items(), key=lambda item: (-sum(map(is_exact, item[1])), -sum(map(is_right, item[1])), item[0].lower())))


def change_table(rows, task="change"):
    result = []
    for tool, found in in_order_of_result(rows, task).items():
        with_blank = [row for row in found if row.get("blank lines")]
        with_comments = [row for row in found if row.get("comments")]
        cells = [
            right_cell(found),
            share(found, is_exact),
            share(with_blank, lambda row: row["blank lines lost"]) if with_blank else "-",
            share(with_comments, lambda row: row["comments lost"] or row["comments moved"]) if with_comments else "-",
        ]
        result.append([tool, *cells])
    head = ["Tool", "Data right", "Only this line changed", "Files that lost blank lines", "Files with comments lost or moved"]
    return table(head, result)


def lines_table(rows):
    again = by_tool([row for row in rows if row["documents"] == 1], task="again")
    result = [
        [tool, *middle_and_most(found), share(again.get(tool, []), is_exact)] for tool, found in in_order_of_result(rows).items()
    ]
    head = ["Tool", "Other lines changed: half of the files have at most", "9 of 10 files have at most", "Next change: only this line"]
    return table(head, result)


def text_table(rows):
    """Long texts and block texts."""
    of_sort = {sort: by_tool(rows, task=sort) for sort in (BLOCK, LONG_TEXT)}
    result = []
    for tool in in_order_of_result(rows):
        result.append([tool, *(cell for sort in (BLOCK, LONG_TEXT) for cell in text_cells(of_sort[sort].get(tool, [])))])
    same = ["Rest of the file the same", "In the text only its last line changed"]
    return table(["Tool", "Block text: data right", *same, "Long text: data right", *same], result)


def text_cells(rows):
    return [right_cell(rows), share(rows, is_exact), share(rows, lambda row: row.get("only the last line"))]


def more_table(rows):
    several = by_tool([row for row in rows if row["documents"] > 1], task="change")
    same, read = by_tool(rows, task="same"), by_tool(rows, task="read")
    result = []
    for tool in in_order_of_result(rows):
        found = several.get(tool, [])
        cells = [
            "cannot choose one" if found and all(row["result"] == "cannot" for row in found) else share(found, is_exact),
            share(same.get(tool, []), lambda row: row.get("same bytes", row["result"] == "right")),
            right_cell([row for row in read[tool] if row["result"] != "cannot"]) if tool in read else "-",
        ]
        result.append([tool, *cells])
    return table(
        ["Tool", "In one of several documents: only this line changed", "Set to the same value: same bytes", "Read a value"], result
    )


TASKS = {
    "services": "Compose file into one file for each service, and back",
    "documents": "File with several documents into one file for each, and back",
    "objects": "One file for each Kubernetes object",
    "question": "Which services have no `restart`?",
    "every service": "Set `restart` at every service",
}


def task_table(rows):
    result = []
    for task, name in TASKS.items():
        lines_count = task != "question"

        def place(item):
            tool, found = item
            exact = sum(map(is_exact, found)) if lines_count else 0
            return -sum(map(is_right, found)), -exact, found[0].get("programs", 0), tool.lower()

        for tool, found in sorted(by_tool(rows, task=task).items(), key=place):
            if found[0]["result"] == "cannot":
                result.append([name, tool, "no command for it", "-", "-"])
            else:
                fewest, most = (function(row["programs"] for row in found) for function in (min, max))
                programs = fewest if fewest == most else f"{fewest} to {most}"
                result.append([name, tool, share(found, is_right), share(found, is_exact) if lines_count else "-", programs])
            name = ""
    return table(["Task", "Tool", "Right", "No other line changed", "Programs to start"], result)


def number(value):
    return f"{value:.0f}" if value >= 9.95 else f"{value:.1f}" if value >= 1 else f"{value:.2f}"


def amount(seconds):
    return f"{number(seconds * 1000)} ms" if seconds < 1 else f"{number(seconds)} s"


def time_cell(seconds):
    spread = f"({amount(min(seconds))} to {amount(max(seconds))})" if len(seconds) > 1 else "(one run)"
    return f"{amount(statistics.median(seconds))} {spread}"


def speed_tables(rows, quiet, is_complete):
    """The times, and the computing time with the memory. The times of a busy computer would only mislead."""
    changes = [row for row in rows if row["task"] == "change"]
    files = dict.fromkeys((row["file"], row["lines"]) for row in changes)
    head = [f"{size:,} lines" for _, size in files]
    measured = "seconds" if quiet else "megabytes"
    middle = lambda row, name: statistics.median(row.get(name) or [math.inf])
    tools = by_tool([row for row in changes if row["file"] == changes[0]["file"]], task="change")
    times, used = [], []
    for tool in sorted(tools, key=lambda tool: middle(tools[tool][0], measured)):
        found = {row["file"]: row for row in changes if row["tool"] == tool}
        times.append([tool])
        used.append([tool])
        for file, _ in files:
            row = found.get(file, {"result": "cannot choose the document"})
            if not row.get("seconds"):
                times[-1].append(row.get("result", "-"))
                used[-1].append(row.get("result", "-"))
                continue
            wrong = "" if row.get("check", "right") == "right" else f", {row['check']}"
            times[-1].append(time_cell(row["seconds"]) + wrong)
            computing = f"{amount(middle(row, 'computing'))}, " if quiet else ""
            used[-1].append(f"{computing}{number(middle(row, 'megabytes'))} MB")
    if not quiet:
        reason = "There are no times here, because the computer was busy with other work."
        reason += "\n" if is_complete else " The complete run has them.\n"
        return reason, table(["Memory to change one value", *head], used)
    bash = next(row for row in rows if row["task"] == "bash")
    line = f"The rows with sed and patch start several programs with bash. bash alone takes {amount(middle(bash, 'seconds'))} of that.\n"
    return table(["Time to change one value", *head], times), line, table(["Computing time and memory", *head], used)


def examples(rows):
    """Each command once, so that everybody can check whether a tool was used well."""
    found = {}
    for row in rows:
        if "command" in row and row["documents"] == (1 if row["task"] not in ("documents", "objects") else row["documents"]):
            found.setdefault((row["task"], row["tool"]), row["command"])
    parts = [f"# {TASKS.get(task, task)}: {tool}\n{command}" for (task, tool), command in found.items() if task in ("change", "read", *TASKS)]
    name = next(row["file"] for row in rows if row["task"] == "change" and row["documents"] == 1)
    about = f"In the commands that change or read one value, {FILE} is {linked(name)}. A script writes the paths\n"
    about += "so that they fit every key. By hand, a short path such as `.services.web.image` is enough for nearly all tools.\n"
    about += "python-yq is yq (Python), and ruamel_set.py is in [comparison](../comparison/ruamel_set.py).\n"
    commands = "```text\n" + "\n\n".join(parts) + "\n```\n"
    return f"<details><summary>One example of every command</summary>\n\n{about}\n{commands}\n</details>\n"


def json_block(rows):
    """The table for JSON with comments, and each command once."""
    found = [row for row in rows if row["task"] == "json"]
    kinds = {kind: len({row["file"] for row in found if row["kind"] == kind}) for kind in JSON_KINDS}
    about = f"{sum(kinds.values())} files with comments: {kinds['tsconfig']} `tsconfig.json` and {kinds['settings']} `.vscode/settings.json`.\n"
    first = found[0]["file"]
    commands = "\n\n".join(f"# {row['tool']}\n{row['command']}" for row in found if row["file"] == first)
    example = f"<details><summary>One example of every command</summary>\n\nThe file is {linked(first)}.\n\n```text\n{commands}\n```\n\n</details>\n"
    return "\n".join([change_table(found, "json"), about, example])


def linked(name):
    """The file at the commit that was used."""
    for source in json.loads((HERE / "files.json").read_text())["repositories"]:
        path = name.removeprefix(source["repository"] + "/")
        if path in source["files"]:
            return f"[{name}](https://github.com/{source['repository']}/blob/{source['commit']}/{urllib.parse.quote(path)})"
    return name


def blocks(results):
    about, rows, speed = results["run"], results["rows"], results["speed"]
    single, block, long = (
        len({row["file"] for row in rows if row["documents"] == 1 and row["task"] == task}) for task in ("change", BLOCK, LONG_TEXT)
    )
    is_complete = about["mode"] == "complete"
    kind = "The complete run" if is_complete else "A quick run"
    about_files = f"{kind}, {about['date']}, {about['machine']}: {about['files']} files, {single} with one document in this table and "
    about_files += f"{about['files'] - single} with several further below."
    if about["left out"]:
        one = len(about["left out"]) == 1
        reason = "is left out, because it is a template or has" if one else "are left out, because they are templates or have"
        about_files += f" {len(about['left out'])} of the {about['all files']} files {reason} no value that fits."
    over_lines = len({row["file"] for row in rows if row["task"] == LONG_TEXT and row["lines of the text"] > 1})
    about_texts = f"{block} files with a block text and {long} with a long text, each with one document. "
    about_texts += f"{over_lines} of the long texts stand on several lines.\n"
    quiet = max(about["processors used by others"]) <= QUIET
    times = speed_tables(speed, quiet, is_complete) if speed else ()
    more = [lines_table(rows), more_table(rows), task_table(rows), *times, examples(rows)]
    found = {"change": f"{change_table(rows)}\n{about_files}\n", "texts": f"{text_table(rows)}\n{about_texts}"}
    if any(row["task"] == "json" for row in rows):
        found["json"] = json_block(rows)
    return {**found, "more": "\n".join(more)}


END_MARK = "<!-- end of numbers -->"


def start_mark(name, script="compare.py"):
    return f"<!-- numbers: {name}, written by comparison/{script} -->\n"


def write_page(results, page=PAGE):
    if own := [name for name, version in results["run"].get("versions", {}).items() if version == "another program"]:
        sys.exit(f"these numbers are not for the page, because {', '.join(own)} is not the program of tools.json")
    write_blocks(blocks(results), page)


def write_blocks(found, page, script="compare.py"):
    """Puts the numbers between the marks. Everything else on the page stays."""
    text = page.read_text(encoding="utf-8")
    for name, block in found.items():
        before, start, rest = text.partition(start_mark(name, script))
        _, end, behind = rest.partition(END_MARK)
        if not end:
            sys.exit(f"{page}: the marks for the numbers of {name} are missing")
        text = f"{before}{start}{block}{end}{behind}"
    page.write_text(text, encoding="utf-8")


# ---- the run ----


def machine():
    where = "a GitHub machine" if "GITHUB_ACTIONS" in os.environ else "a computer"
    return f"{where} with {os.cpu_count()} processors"


def processor():
    names = re.findall(r"model name\s*:\s*(.*)", pathlib.Path("/proc/cpuinfo").read_text())
    return names[0] if names else platform.machine()


def load(source, path, checksum, seed, sort=SHORT):
    data = download(raw_address(source["repository"], source["commit"], path), checksum, git_checksum)
    return make_case(source["kind"], source["repository"], path, data, seed, sort)


def pick(cases, seed, number):
    """So many of each kind, in the order of their checksums."""
    ordered = sorted(cases, key=lambda case: sha256(f"{seed} {case.name}".encode()))
    kinds = dict.fromkeys(case.kind for case in cases)
    return [case for kind in kinds for case in [case for case in ordered if case.kind == kind][:number]]


def main():
    options = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    options.add_argument("--complete", action="store_true")
    options.add_argument("--write-page", metavar="FILE", type=pathlib.Path)
    options.add_argument("--choose", action="store_true")
    options.add_argument("--seed", help="with --choose: another text gives other files")
    options.add_argument("--with", action="append", default=[], metavar="NAME=PATH", dest="own")
    options.add_argument("--processes", type=int, default=min(4, os.cpu_count() or 1))
    options = options.parse_args()
    own = {name: pathlib.Path(path).resolve() for name, _, path in (word.partition("=") for word in options.own)}
    if unknown := own.keys() - TOOLS.keys():
        sys.exit(f"there is no tool with the name {', '.join(unknown)}")
    if options.write_page:
        return write_page(json.loads(options.write_page.read_text()))
    if options.choose:
        return choose(options.seed)
    if missing := missing_programs():
        sys.exit(f"needs programs that are not installed: {', '.join(missing)}")

    if used_by_others() > QUIET:
        print("This computer is busy with other work, so this run will probably give no times.", flush=True)
    started, about = time.monotonic(), {"date": datetime.date.today().isoformat(), "machine": machine(), "processor": processor()}
    install(own)
    shutil.rmtree(OUTPUT / "work", ignore_errors=True)
    (OUTPUT / "work").mkdir()
    listed = json.loads((HERE / "files.json").read_text())
    seed = listed["seed"]
    wanted = [
        (source, path, checksum, seed)
        for source in listed["repositories"]
        for path, checksum in source["files"].items()
        if options.complete or source["kind"] != "large"
    ]
    with concurrent.futures.ThreadPoolExecutor(8) as threads:
        list(
            threads.map(
                lambda item: download(raw_address(item[0]["repository"], item[0]["commit"], item[1]), item[2], git_checksum), wanted
            )
        )
    print(f"{len(wanted)} files are here after {time.monotonic() - started:.0f} s", flush=True)

    with concurrent.futures.ProcessPoolExecutor(options.processes, multiprocessing.get_context("fork")) as pool:
        found = dict(zip([f"{source['repository']}/{path}" for source, path, *_ in wanted], pool.map(load, *zip(*wanted))))
        left_out = [f"{source['repository']}/{path}" for source, path, *_ in wanted if not found[f"{source['repository']}/{path}"]]
        print(f"left out, because they are templates or have no value that fits: {', '.join(left_out) or 'none'}")
        large = [case for case in found.values() if case and case.kind == "large"]
        json_cases = [case for case in found.values() if case and case.kind in JSON_KINDS]
        cases = [case for case in found.values() if case and case.kind not in ("large", *JSON_KINDS)]
        in_order = sorted((case for case in cases if case.documents == 1), key=lambda case: (case.lines, case.name))
        texts = []
        for sort in (BLOCK, LONG_TEXT):
            jobs = [(*file, sort) for file in wanted if file[0]["kind"] not in ("large", *JSON_KINDS)]
            of_sort = [case for case in pool.map(load, *zip(*jobs)) if case and case.documents == 1]
            texts += of_sort if options.complete else pick(of_sort, seed, QUICK_TEXTS)
        chosen = cases if options.complete else pick(cases, seed, QUICK_FILES)
        with_comments = json_cases if options.complete else pick(json_cases, seed, QUICK_FILES)
        rows = [row for found in pool.map(examine, [*chosen, *texts, *with_comments]) for row in found]
        print(f"{len(chosen) + len(with_comments)} files are compared after {time.monotonic() - started:.0f} s", flush=True)

        speed, results_of, others = [], {}, [used_by_others()]
        small, middle, very_large = (50, 10, 3) if options.complete else (10, 5, 0)
        timed = [(in_order[len(in_order) // 2], small), (in_order[-1], middle), *((case, very_large) for case in large)]
        for case, repeats in timed:
            found, results_of[case.name] = measure(case, repeats, 120)
            speed += found
        others.append(used_by_others())
        # only now, so that nothing else runs while the time is taken; many tools write the same bytes
        checks = {(case.name, data): pool.submit(check, case, data) for case, _ in timed for data in set(results_of[case.name].values())}
        for row in speed:
            data = results_of[row["file"]].get(row["tool"])
            if row["task"] == "change" and data is not None:
                row["check"] = checks[row["file"], data].result()

    versions = {name: tool["version"] for name, tool in TOOLS.items()} | {name: "another program" for name in own}
    about |= {
        "mode": "complete" if options.complete else "quick",
        "seed": seed,
        "files": len(chosen),
        "all files": len(cases) + len(left_out),
        "left out": left_out,
        "processors used by others": others,
        "versions": versions,
    }
    about |= {"python": platform.python_version(), "seconds": round(time.monotonic() - started)}
    results = {"run": about, "rows": rows, "speed": speed}
    (OUTPUT / "results.json").write_text(json.dumps(results, indent=1, ensure_ascii=False) + "\n")
    (OUTPUT / "table.md").write_text("\n".join(blocks(results).values()))
    shutil.rmtree(OUTPUT / "work")
    print((OUTPUT / "table.md").read_text())
    print(f"{about['seconds']} s, everything is in {OUTPUT}")


if __name__ == "__main__":
    main()
