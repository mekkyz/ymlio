"""Finds the program confq, which comes with this module, and asks it."""

import os
from functools import lru_cache
from typing import Any, Dict, Iterator, Literal, Optional

VERSION = "0.0.0"  # registries.py writes the real one
PROGRAM = "confq.exe" if os.name == "nt" else "confq"
# absolute at once, because a script can change its folder
PACKAGES = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))

Code = Literal[
    "alias",
    "file-changed",
    "missing",
    "no-file",
    "no-program",
    "not-possible",
    "not-written",
    "not-valid",
    "other-type",
    "several-places",
    "template",
    "wrong-path",
    "wrong-value",
]


class ConfqError(Exception):
    """Something is wrong, and nothing was changed.

    `line` is the place in the text, or None. `code` is one word such as "missing", and stays when a message changes.
    """

    __module__ = "confq"

    def __init__(self, message: str, line: Optional[int] = None, code: Code = "not-possible") -> None:
        super().__init__(message)
        self.line = line
        self.code = code


class MissingError(ConfqError):
    """The path leads to nothing."""

    __module__ = "confq"


def installed(packages: str) -> Iterator[str]:
    """The program as the installer wrote it down."""
    import csv

    record = os.path.join(packages, f"confq_cli-{VERSION}.dist-info", "RECORD")
    if not os.path.exists(record):
        return
    with open(record, encoding="utf-8", errors="replace", newline="") as file:
        for name, _, size in (row for row in csv.reader(file) if len(row) == 3):
            path = os.path.normpath(os.path.join(packages, name))
            # after `pip install --target` the name can lead to the confq of somebody else
            if os.path.basename(path) == PROGRAM and os.path.isfile(path) and size in ("", str(os.path.getsize(path))):
                yield path


def places() -> Iterator[str]:
    """Where the program can be, the best place first."""
    # only `pip install --target` makes this folder, on Windows too
    yield os.path.join(PACKAGES, "bin", PROGRAM)
    yield from installed(PACKAGES)
    yield from installed(os.path.realpath(PACKAGES))
    for folder in filter(None, os.environ.get("PATH", "").split(os.pathsep)):
        path = os.path.abspath(os.path.join(folder, PROGRAM))
        if os.access(path, os.X_OK):
            yield path


@lru_cache
def find() -> str:
    """The path of the program."""
    for path in places():
        if os.path.isfile(path):
            return path
    raise ConfqError("the program confq is missing, so remove the package confq-cli and install it again", code="no-program")


def ask(**request: object) -> Dict[str, Any]:
    """The answer to one request. An error in it is raised."""
    # not at the top, so that `import confq` is quick
    import json
    import subprocess

    try:
        question = json.dumps({"version": VERSION, "language": "python", **request}, ensure_ascii=False).encode()
    except UnicodeEncodeError:
        message = "a text or a name has half of a character, such as \\ud800, and no file can hold that, take it out first"
        raise ValueError(message) from None
    program = find()
    # without this, a window flashes up on Windows
    flags = getattr(subprocess, "CREATE_NO_WINDOW", 0)
    try:
        ran = subprocess.run([program, "--library"], input=question, capture_output=True, creationflags=flags)
    except OSError as error:
        raise ConfqError(f"the program {program} does not start: {error.strerror}", code="no-program") from error
    if ran.returncode != 0:
        said = ran.stderr.decode(errors="replace").replace("error: ", "", 1).partition("\n")[0]
        why = "it is too old" if "--library" in said else said or f"exit code {ran.returncode}"
        advice = "every Python that uses it needs the same version of confq"
        raise ConfqError(f"the program {program} did not answer: {why}, {advice}", code="no-program")
    try:
        answer: Dict[str, Any] = dict(json.loads(ran.stdout))
    except (TypeError, ValueError):
        raise ConfqError(f"{program} is another program with the name confq", code="no-program") from None
    if "error" in answer:
        wrong = answer["error"]
        raise (MissingError if wrong["code"] == "missing" else ConfqError)(wrong["message"], wrong["line"], wrong["code"])
    return answer
