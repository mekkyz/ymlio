"""Changes values in YAML, TOML and JSON files and leaves every other byte as it is.

    import confq
    doc = confq.open("compose.yml")
    doc.set("services.web.image", "nginx:1.29")
    doc.save()
"""

import io
import math
import os
import threading
from types import SimpleNamespace
from typing import Any, Dict, List, Optional, Sequence, Tuple, Union

from ._program import MissingError, ConfqError, ask

__all__ = ["Config", "Entry", "MissingError", "Note", "ConfqError", "open"]

Value = Union[str, bool, int, float, None, List[Any], Tuple[Any, ...], Dict[str, Any]]
Document = Union[int, str, None]
Path = Union[str, Sequence[Union[str, int]]]


# no tuples, or a new field breaks each script that takes one apart
class Entry(SimpleNamespace):
    """A value and where it is. `document` works as `document=` too."""

    path: str
    value: Any
    line: int
    document: str


class Note(SimpleNamespace):
    """Something to know about a change that was made."""

    message: str
    line: Optional[int]


def open(file: Union[str, "os.PathLike[str]"]) -> "Config":
    """Reads a YAML, JSON or TOML file. It stays as it is until save."""
    name = os.fspath(file)
    try:
        with io.open(name, "rb") as opened:
            content = opened.read()
    except OSError:
        # the error would show the whole text
        if "\n" in os.fsdecode(name):
            raise TypeError("open takes the name of a file, and confq.Config(text) takes a text") from None
        raise
    return Config(content, name)


class Config:
    """The text of a YAML, TOML or JSON file. A text without a file is read as YAML or JSON.

    A path is a text such as `services.web.ports[0]`, or a list of keys such as `["services", name, "ports", 0]`.
    """

    def __init__(self, text: Union[str, bytes], _file: Optional[str] = None) -> None:
        if not isinstance(text, (str, bytes)):
            raise TypeError("a text is a str or bytes, and confq.open reads a file")
        if _file is None and _is_name(text):
            raise TypeError("Config takes a text, and confq.open('compose.yml') reads a file")
        if isinstance(text, bytes):
            try:
                text = text.decode()
            except UnicodeDecodeError as error:
                line = error.object.count(b"\n", 0, error.start) + 1
                message = f"{_file or 'this'} is not UTF-8 text, save it as UTF-8 (line {line})"
                raise ConfqError(message, line, "not-valid") from None
        self._name = _file
        # the script can change its folder before it saves
        self._place = _file if _file is None or os.path.isabs(_file) else os.path.join(os.getcwd(), _file)
        self._text = self._saved = text
        # a signal handler can save in the middle of a change
        self._lock = threading.RLock()
        self.notes: List[Note] = []
        self._change([])

    def __getstate__(self) -> Dict[str, Any]:
        state = {**self.__dict__, "notes": list(self.notes)}
        del state["_lock"]
        return state

    def __setstate__(self, state: Dict[str, Any]) -> None:
        self.__dict__.update(state, _lock=threading.RLock())

    def __repr__(self) -> str:
        return f"<confq.Config {self._name or 'without a file'}>"

    @property
    def text(self) -> str:
        """The whole text with all changes."""
        return self._text

    def get(self, path: Path, default: Any = ..., *, document: Document = None) -> Any:
        """The value at the path, a list and a dict as a copy. With `default`, a path that is not there is no error."""
        try:
            return self._ask("get", document, path=_checked(path))["value"]
        except MissingError:
            if default is ...:
                raise
            return default

    def source(self, path: Path, *, document: Document = None) -> str:
        """The value as it is written in the file, such as 1.10 for the number 1.1, and a text with its quotes."""
        return str(self._ask("source", document, path=_checked(path))["source"])

    def paths(self, path: Path = "", *, document: Document = None) -> List[Entry]:
        """All single values at the path and below it."""
        return [Entry(**entry) for entry in self._ask("paths", document, path=_checked(path))["entries"]]

    def set(
        self,
        path: Path,
        value: Value,
        *,
        document: Document = None,
        create: bool = False,
        change_type: bool = False,
        parse: bool = False,
    ) -> None:
        """Changes a value or adds a key.

        `create` also adds the keys on the way. `change_type` allows a text in place of a number, and a single value
        in place of a whole list or dict. `parse` reads the value as YAML, or as TOML in a TOML file.
        """
        _check(value)
        if parse and not isinstance(value, str):
            raise TypeError("parse=True reads a str as YAML, such as '[a, 1]'")
        self._change([{"set": _checked(path), "value": value}], document, bool(create), bool(change_type), bool(parse))

    def update(
        self,
        path: Path,
        values: Dict[str, Any],
        *,
        document: Document = None,
        create: bool = False,
        change_type: bool = False,
    ) -> None:
        """Gives several keys of a map their values, like `update` of a dict, all of them or none.

        What is the same already stays as it is written, and other keys stay too. For `create` and `change_type` see `set`.
        """
        if not isinstance(values, dict):
            raise TypeError("update takes a path and a dict, such as doc.update('services.web', {'replicas': 4})")
        _check(values)
        self._change([{"update": _checked(path), "values": values}], document, bool(create), bool(change_type))

    def delete(self, path: Path, *, document: Document = None) -> None:
        """Removes a key or an item, with its comments."""
        self._change([{"delete": _checked(path)}], document)

    def save(self) -> None:
        """Writes the file. It is a ConfqError if somebody else has written another text there since open."""
        if self._place is None:
            raise ConfqError("this document has no file, so write doc.text where you want it", code="no-file")
        with self._lock:
            answer = ask(do="save", file=self._place, text=self._text, document=None, before=self._saved)
            self._saved = self._text
            self._keep_notes(answer)

    def _ask(self, task: str, document: Document, **fields: object) -> Dict[str, Any]:
        chosen = None if document is None else str(document)
        return ask(do=task, file=self._name, text=self._text, document=chosen, **fields)

    def _change(
        self,
        steps: List[Dict[str, Value]],
        document: Document = None,
        create: bool = False,
        change_type: bool = False,
        parse: bool = False,
    ) -> None:
        # one after the other, or a thread loses the change of another one
        with self._lock:
            answer = self._ask("change", document, steps=steps, create=create, change_type=change_type, parse=parse)
            self._text = answer["text"]
            self._keep_notes(answer)

    def _keep_notes(self, answer: Dict[str, Any]) -> None:
        self.notes += [Note(**note) for note in answer["notes"]]


def _is_name(text: Union[str, bytes]) -> bool:
    """True for `compose.yml`, which YAML would read as a text. With a line break behind it, it is one."""
    if not isinstance(text, str) or "\n" in text or ": " in text or text.startswith(("-", "#", "?", "&", "!")):
        return False
    return text.endswith((".yml", ".yaml", ".json", ".toml"))


def _checked(path: Path) -> Union[str, List[Union[str, int]]]:
    if isinstance(path, str):
        return path
    if isinstance(path, (list, tuple)) and all(isinstance(key, (str, int)) and not isinstance(key, bool) for key in path):
        return list(path)
    raise TypeError("a path is a str, such as 'services.web.ports[0]', or a list of keys, each a str or an int")


def _check(value: object, around: Tuple[int, ...] = ()) -> None:
    """Stops at what YAML cannot hold, before anything is sent."""
    if id(value) in around:
        raise ValueError("the new value contains itself")
    inside = (*around, id(value))
    if isinstance(value, dict):
        for key, item in value.items():
            if not isinstance(key, str):
                raise TypeError(f"a key of the type {type(key).__name__} is not possible, turn it into a str first")
            _check(item, inside)
    elif isinstance(value, (list, tuple)):
        for item in value:
            _check(item, inside)
    elif isinstance(value, float) and not math.isfinite(value):
        raise ValueError('nan and infinity are not possible, set with parse=True writes ".nan" or ".inf"')
    elif value is not None and not isinstance(value, (str, int, float)):
        kind = type(value)
        name = kind.__name__ if kind.__module__ == "builtins" else f"{kind.__module__}.{kind.__name__}"
        # datetime is slow to import
        if any(base.__module__ == "datetime" and base.__name__ == "date" for base in kind.__mro__):
            raise TypeError(f"a value of the type {name} is not possible, set with parse=True writes a date from str(value)")
        raise TypeError(f"a value of the type {name} is not possible, turn it into a str, int, float, bool, list or dict first")
