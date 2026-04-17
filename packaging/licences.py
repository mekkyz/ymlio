#!/usr/bin/env python3
"""Writes the licences of everything from other people that is inside of the program. Usage: licences.py OUTPUT_FILE

licences.py --check PROGRAM FILE    fails if the file does not name every crate that the program shows"""

import json
import pathlib
import re
import subprocess
import sys
import zlib

ROOT = pathlib.Path(__file__).resolve().parent.parent
LINE = "=" * 80
# The words show which file of a crate has which licence. If a crate lets us choose, the first one here is used.
LICENCES = {
    "MIT": "Permission is hereby granted, free of charge, to any person obtaining a copy of this software",
    "Zlib": "This software is provided 'as-is', without any express or implied warranty",
    "Unicode-3.0": "UNICODE LICENSE V3",
    "Apache-2.0": "Apache License Version 2.0, January 2004",
    "BSL-1.0": "Boost Software License - Version 1.0",
}
START = """\
The program confq has the work of other people inside. This file names the crates and the parts that come from the compilers, with their
owners and licences. Some of them are only in the program for one system.
"""


def said(*command):
    return subprocess.run(command, check=True, stdout=subprocess.PIPE, cwd=ROOT).stdout.decode()


def one_line(text):
    return " ".join(text.split())


def crates():
    """What cargo builds into the program for the systems of a release."""
    systems = re.findall(r"^      - (\w+-\w+-[\w-]+)$", (ROOT / ".goreleaser.yaml").read_text(), re.MULTILINE)
    if len(systems) != 6:
        sys.exit(f"this script finds {len(systems)} systems in .goreleaser.yaml, and a release has 6")
    tree = ["cargo", "tree", "--locked", "--package=confq", "--edges=normal,no-proc-macro", "--prefix=none", "--format={p}"]
    inside = {tuple(line.split()[:2]) for line in said(*tree, *(f"--target={system}" for system in systems)).splitlines()}
    known = json.loads(said("cargo", "metadata", "--locked", "--format-version=1"))["packages"]
    # the ones without a source are our own
    return [crate for crate in known if crate["source"] and (crate["name"], f"v{crate['version']}") in inside]


def chosen(crate):
    parts = [re.split(r" OR |/", part.strip("()")) for part in (crate["license"] or "").split(" AND ")]
    found = [next((name for name in LICENCES if name in part), None) for part in parts]
    if None in found:
        sys.exit(f'{crate["name"]}: this script does not know the licence "{crate["license"]}"')
    return found


def texts(crate, licences):
    """The licence files of a crate, without the ones of the licences that were not chosen."""
    folder, found, missing = pathlib.Path(crate["manifest_path"]).parent, [], set(licences)
    for path in sorted(folder.rglob("*")):
        place = path.relative_to(folder).as_posix()
        # some have a folder .licenses
        if not path.is_file() or path.suffix == ".rs" or not re.search(r"(^|/)\.?(licen[cs]e|copying|copyright|notice)", place, re.I):
            continue
        text = path.read_text("utf-8")
        inside = {name for name, words in LICENCES.items() if words in one_line(text)}
        if not inside or inside & set(licences):
            found.append(text.strip("\n"))
            missing -= inside
    return [] if missing else found


def entry(crate, licences):
    owners = ", ".join(re.sub(r"\s*<.*?>", "", owner) for owner in crate["authors"])
    parts = [f"{crate['name']} {crate['version']}", " and ".join(licences), owners and f"by {owners}", crate["repository"]]
    return ", ".join(part for part in parts if part)


def write(output):
    all_crates, groups = crates(), {}
    for crate in all_crates:
        licences = chosen(crate)
        # some crates of a project have no text of their own
        family = [crate, *(other for other in all_crates if crate["repository"] and other["repository"] == crate["repository"])]
        found = next(filter(None, (texts(one, licences) for one in family)), None)
        if not found:
            sys.exit(f"{crate['name']} {crate['version']}: it brings no text of the licence {' and '.join(licences)}")
        for text in found:
            groups.setdefault(one_line(text), (text, []))[1].append(entry(crate, licences))
    blocks = [START, *("\n".join(names) + f"\n\n{text}\n" for text, names in groups.values())]
    blocks.append((ROOT / "packaging" / "compiler-licences.txt").read_text("utf-8"))
    output.parent.mkdir(parents=True, exist_ok=True)
    output.write_bytes(f"{LINE}\n".join(blocks).encode())


def crates_in(program):
    """The list that cargo auditable puts into the programs of a release, and the crates in the places of the source."""
    data, found = memoryview(program), set()
    for start in re.finditer(rb"\x78[\x01\x5e\x9c\xda]", data):
        try:
            listed = json.loads(zlib.decompressobj().decompress(data[start.start() :][:100_000]))["packages"]
        except (zlib.error, ValueError, TypeError, KeyError):
            continue
        found |= {f"{one['name']} {one['version']}" for one in listed if one["source"] != "local" and one.get("kind") != "build"}
    places = {name.decode() for name in re.findall(rb"registry[/\\]+(?:src[/\\]+)?[\w.-]+[/\\]+([\w-]+?)-\d+\.\d+\.\d+", data)}
    return found | (places - {one.split()[0] for one in found})


def check(program, file):
    text = file.read_text("utf-8")
    names = crates_in(program.read_bytes())
    missing = sorted(name for name in names if not re.search(rf"^{re.escape(name)}\b(?!-)", text, re.MULTILINE))
    if missing or not names:
        sys.exit(f"{file}: these crates are missing: {', '.join(missing)}" if names else f"{program} shows no crates")


if __name__ == "__main__":
    if sys.argv[1] == "--check":
        check(pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3]))
    else:
        write(pathlib.Path(sys.argv[1]))
