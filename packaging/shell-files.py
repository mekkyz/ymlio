#!/usr/bin/env python3
"""Writes the manual pages and completion scripts for the packages. Usage: shell-files.py PROGRAM OUTPUT_FOLDER"""

import gzip
import pathlib
import re
import subprocess
import sys

COMPLETION = {"bash": "{}.bash", "zsh": "_{}", "fish": "{}.fish", "powershell": "{}.ps1"}
# The program also has the name from before version 1.4.
NAMES = ("confq", "ymlio")


def said(program, *arguments):
    return subprocess.run([program, *arguments], check=True, stdout=subprocess.PIPE).stdout.decode()


def escaped(text):
    text = text.replace("\\", "\\e").replace("-", "\\-").replace("'", "\\(aq").replace("^", "\\(ha").replace("`", "\\(ga")
    return re.sub(r"^\.", r"\\&.", text.replace("~", "\\(ti"), flags=re.MULTILINE)


def without_indentation(lines):
    return re.sub(r"^  ", "", lines, flags=re.MULTILINE)


def manual_page(name, sentence, sections):
    result = [f'.TH "{name.upper()}" "1"', ".SH NAME", f"{escaped(name)} \\- {escaped(sentence.rstrip('.'))}"]
    for title, text in sections.items():
        result += [f".SH {title}", ".nf", escaped(text), ".fi"]
    return "\n".join(result) + "\n"


def front_page(page, commands):
    """Expects what "confq --help" prints."""
    examples = page.split("\nTry\n")[1].split("\n\n")[0]
    text = manual_page("confq", page.splitlines()[0], {"DESCRIPTION": page.rstrip(), "EXAMPLES": without_indentation(examples)})
    return text + ".SH SEE ALSO\n" + ", ".join(f"confq\\-{command}(1)" for command in commands) + "\n"


def command_page(command, page):
    """Expects what "confq help COMMAND" prints: a sentence, a text, and the parts Usage, Arguments, Options and Examples."""
    start, rest = page.rstrip().split("\nUsage: ")
    sentence, description = start.rstrip().split("\n\n", 1)
    usage, rest = rest.split("\n\n", 1)
    flags, examples = rest.split("Options:\n")[1].split("\n\nExamples:\n")
    sections = {
        "SYNOPSIS": re.sub(r"^ +", "", usage, flags=re.MULTILINE),
        "DESCRIPTION": description,
        "EXAMPLES": without_indentation(examples),
        "FLAGS": flags,
    }
    return manual_page(f"confq-{command}", sentence, sections)


def main():
    program, output = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2])
    for folder in ("man", "completion"):
        (output / folder).mkdir(parents=True, exist_ok=True)
    for name in NAMES:
        for shell, file in COMPLETION.items():
            script = said(program.with_name(name), "completion", shell)
            (output / "completion" / file.format(name)).write_bytes(script.encode())
    front = said(program, "--help")
    commands = [name for name in re.findall(r"^  ([a-z]+)  ", front, re.MULTILINE) if name != "help"]
    pages = {"confq": front_page(front, commands)}
    pages.update({f"confq-{command}": command_page(command, said(program, "help", command)) for command in commands})
    pages.update({name.replace("confq", "ymlio"): f".so man1/{name}.1\n" for name in pages})
    for name, text in pages.items():
        # no time in it, so that two builds give the same bytes
        (output / "man" / f"{name}.1.gz").write_bytes(gzip.compress(text.encode(), 9, mtime=0))


if __name__ == "__main__":
    main()
