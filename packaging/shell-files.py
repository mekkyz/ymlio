#!/usr/bin/env python3
"""Writes the manual pages and the completion scripts that the packages bring along.

Usage: shell-files.py PROGRAM OUTPUT_FOLDER
The manual pages are made from the pages of "ymlio docs", so they never say something else than the help.
"""

import gzip
import pathlib
import re
import subprocess
import sys
import tempfile

# zsh loads the file at the first tab key and would only answer the second one without this line.
ZSH_FIRST_TAB = b'\n[ "$funcstack[1]" = _ymlio ] && _clap_dynamic_completer_ymlio "$@"\n'
COMPLETION = {"bash": "ymlio.bash", "zsh": "_ymlio", "fish": "ymlio.fish", "powershell": "ymlio.ps1"}


def escaped(text):
    text = text.replace("\\", "\\e").replace("-", "\\-").replace("'", "\\(aq").replace("^", "\\(ha").replace("`", "\\(ga")
    return re.sub(r"^\.", r"\\&.", text.replace("~", "\\(ti"), flags=re.MULTILINE)


def manual_page(name, page):
    """The pages have a fixed form: a title, perhaps a sentence, and sections with one block of text each."""
    parts = re.split(r"^## (.+)\n", page, flags=re.MULTILINE)
    start, sections = parts[0], dict(zip(parts[1::2], parts[2::2]))

    def block(text):
        return re.search(r"```\w*\n(.*?)\n?```", text, re.DOTALL)[1]

    if name == "ymlio":
        sentence = block(sections["Description"]).splitlines()[0].rstrip(".")
        sections.pop("Commands")
    else:
        sentence = start.splitlines()[2].rstrip(".")
        sections = {"Synopsis": start, **sections}
    result = [f'.TH "{name.upper()}" "1"', ".SH NAME", f"{escaped(name)} \\- {escaped(sentence)}"]
    for title, text in sections.items():
        result += [f".SH {title.upper()}", ".nf", escaped(block(text)), ".fi"]
    if name == "ymlio":
        pages = [f"ymlio\\-{command}(1)" for command in re.findall(r"\(ymlio-(\w+)\.md\)", page)]
        result += [".SH SEE ALSO", ", ".join(pages)]
    return "\n".join(result) + "\n"


def main():
    program, output = pathlib.Path(sys.argv[1]).resolve(), pathlib.Path(sys.argv[2])
    for folder in ("man", "completion"):
        (output / folder).mkdir(parents=True, exist_ok=True)
    for shell, file in COMPLETION.items():
        script = subprocess.run([program, "completion", shell], check=True, stdout=subprocess.PIPE).stdout
        if shell == "zsh":
            script += ZSH_FIRST_TAB
        (output / "completion" / file).write_bytes(script)
    with tempfile.TemporaryDirectory() as folder:
        subprocess.run([program, "docs", folder], check=True, stderr=subprocess.DEVNULL)
        for page in sorted(pathlib.Path(folder).glob("*.md")):
            text = manual_page(page.stem, page.read_text(encoding="utf-8"))
            # without a time and a name, so that two builds give the same bytes
            data = gzip.compress(text.encode(), 9, mtime=0)
            (output / "man" / f"{page.stem}.1.gz").write_bytes(data)


if __name__ == "__main__":
    main()
