"""Installs target/debug/confq with its module from a wheel. Usage: cargo build && python3 packaging/python/test_confq.py"""

import concurrent.futures
import contextlib
import copy
import datetime
import io
import os
import pathlib
import pickle
import platform
import re
import shutil
import signal
import subprocess
import sys
import tempfile
import time
import unittest
import zipfile
from unittest import mock

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent
sys.path.insert(0, str(ROOT / "packaging"))
import registries

VERSION = re.search('^version = "(.*)"$', (ROOT / "Cargo.toml").read_text(), re.MULTILINE).group(1)
PROGRAM, SCRIPTS = ("confq.exe", "Scripts") if os.name == "nt" else ("confq", "bin")
PROCESSOR = {"amd64": "x86_64", "arm64": "aarch64"}.get(platform.machine().lower(), platform.machine())
TARGET = f"{platform.system().lower()}-{PROCESSOR}"
WORK = tempfile.TemporaryDirectory()
WHEELS = pathlib.Path(WORK.name, "wheels")
SITE = pathlib.Path(WORK.name, "site")


def install(*arguments, python=sys.executable):
    pip = [python, "-m", "pip", "install", "--quiet", "--disable-pip-version-check", "--no-index", "--ignore-installed"]
    subprocess.run([*pip, *arguments, *WHEELS.iterdir()], check=True)


# only a release writes the right file
registries.LICENSE_FILES["THIRD-PARTY-LICENSES"] = ROOT / "LICENSE"
registries.wheel("confq-cli", VERSION, TARGET, PROGRAM, (ROOT / "target" / "debug" / PROGRAM).read_bytes(), WHEELS)
install("--target", str(SITE))
sys.path.insert(0, str(SITE))
import confq
from confq import _program

COMPOSE = """\
# demo
services:
  web:
    image: nginx:1.27 # the page
    replicas: 3
  db:
    image: postgres
"""
STREAM = "kind: Deployment\nmetadata: {name: web}\nreplicas: 1\n---\nkind: Service\nmetadata: {name: web}\nreplicas: 2\n"


class Case(unittest.TestCase):
    """Each test is in an empty folder of its own."""

    def setUp(self):
        self.folder = pathlib.Path(tempfile.mkdtemp(dir=WORK.name)).resolve()
        self.addCleanup(os.chdir, os.getcwd())
        os.chdir(self.folder)

    def write(self, name, text):
        path = self.folder / name
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_bytes(text.encode())
        path.chmod(0o755)
        return path

    def read(self, name):
        return (self.folder / name).read_bytes().decode()

    def stops(self, kind, action, *arguments, **more):
        """The error of a call. It names no flag and none of the values that are a password here."""
        with self.assertRaises(kind) as caught:
            action(*arguments, **more)
        self.assertIs(type(caught.exception), kind)
        self.assertNotIn(" --", str(caught.exception))
        self.assertNotIn("hunter2", str(caught.exception))
        return caught.exception


class Document(Case):
    def test_a_script_changes_a_file(self):
        self.write("compose.yml", COMPOSE)
        doc = confq.open("compose.yml")
        doc.set("services.web.image", "nginx:1.29")
        doc.set("services.web.replicas", 4)
        doc.set("services[*].restart", "no")
        doc.delete("services.db.image")
        self.assertEqual(self.read("compose.yml"), COMPOSE)
        doc.save()
        expected = (
            COMPOSE.replace("1.27", "1.29")
            .replace("3\n", '4\n    restart: "no"\n')
            .replace("image: postgres", 'restart: "no"')
        )
        self.assertEqual((doc.text, self.read("compose.yml")), (expected, expected))

    def test_open_takes_every_path_and_keeps_the_errors_of_python(self):
        path = self.write("compose.yml", COMPOSE)
        self.assertEqual(confq.open(path).text, COMPOSE)
        self.stops(FileNotFoundError, confq.open, "nothing.yml")
        for text in ["a: hunter2\n", b"a: hunter2\n" * 1000]:
            self.assertIn("confq.Config(text)", str(self.stops(TypeError, confq.open, text)))

    def test_a_text_and_bytes_stay_as_they_are(self):
        for text in ["a: 1\r\nä: '\u2028 \U0001f600'\r\n", "\ufeffa: 1", ""]:
            self.assertEqual((confq.Config(text).text, confq.Config(text.encode()).text), (text, text))

    def test_get_and_paths(self):
        doc = confq.Config(COMPOSE)
        self.assertEqual((doc.get("services.web.replicas"), doc.get("services.db")), (3, {"image": "postgres"}))
        entry = doc.paths("services.web")[1]
        self.assertEqual(entry, confq.Entry(path="services.web.replicas", value=3, line=5, document="1"))
        # so a later version can add a field
        self.stops(TypeError, tuple, entry)
        self.assertEqual([entry.path for entry in doc.paths("[**].image")], ["services.web.image", "services.db.image"])
        self.assertEqual(len(doc.paths()), 3)

    def test_values_of_python_and_their_text(self):
        doc = confq.Config("a: 1.10\nb: no\nc: False\nd:\ne: [.inf, 0x1F, 2026-01-02]\nf: |\n  x\n  \\ty\ng: '1'\n")
        for path, value, source in [
            ("a", 1.1, "1.10"),
            ("b", "no", "no"),
            ("c", False, "False"),
            ("d", None, ""),
            ("e", [float("inf"), 31, "2026-01-02"], "[.inf, 0x1F, 2026-01-02]"),
            ("f", "x\n\\ty\n", "|\n  x\n  \\ty\n"),
            ("g", "1", "'1'"),
        ]:
            found = doc.get(path)
            self.assertEqual((type(found), found, doc.source(path)), (type(value), value, source))
        before = doc.text
        for path in ["a", "c", "d", "e[1]", "e[2]", "f", "g"]:
            doc.set(path, doc.get(path))
        self.assertEqual((doc.text, doc.notes), (before, []))
        for path in ["a", "e", "f", "g"]:
            doc.set("copy", doc.source(path), parse=True)
            self.assertEqual((doc.get("copy"), doc.source("copy")), (doc.get(path), doc.source(path)))

    def test_a_default_for_what_is_not_there(self):
        doc = confq.Config("a: {b: null}\nc: {{ x }}\n")
        self.assertEqual([doc.get("a.x", "y"), doc.get("a.x", None), doc.get("a.b", "y")], ["y", None, None])
        self.stops(confq.MissingError, doc.get, "a.x")
        self.stops(confq.ConfqError, doc.get, "a[", "y")
        # only the template knows if it is there
        self.stops(confq.ConfqError, doc.get, "c.x", "y")

    def test_wrong_types_of_a_text_and_of_options(self):
        for text in [None, 5, pathlib.Path("a.yml"), "compose.yml", "../k8s/web 1.yaml", "C:\\a\\package.json"]:
            self.assertIn("confq.open", str(self.stops(TypeError, confq.Config, text)))
        for text, value in [
            ("a.yml\n", "a.yml"),
            (b"a.yml", "a.yml"),
            ("- a.yml", ["a.yml"]),
            ("file: a.yml", {"file": "a.yml"}),
            ("a: 1\n# see a.yml", {"a": 1}),
            ("# see a.yml", None),
        ]:
            self.assertEqual(confq.Config(text).get("", None), value)
        doc = confq.Config("a: 1\n")
        self.assertIn("a str as YAML", str(self.stops(TypeError, doc.set, "a", 2, parse=True)))
        doc.set("b.c", 1, create=1)
        self.assertEqual(doc.text, "a: 1\nb:\n  c: 1\n")

    def test_a_copy_is_a_document_of_its_own(self):
        self.write("a.yml", "a: 1\n")
        doc = confq.open("a.yml")
        for other in [copy.copy(doc), copy.deepcopy(doc), pickle.loads(pickle.dumps(doc))]:
            other.set("b", 2)
            self.assertEqual((doc.text, doc.notes, other.text), ("a: 1\n", [], "a: 1\nb: 2\n"))
        other.save()
        self.assertEqual(self.read("a.yml"), "a: 1\nb: 2\n")

    def test_a_path_is_a_text_or_a_list_of_keys(self):
        doc = confq.Config("a.b:\n  x y: [1, 2]\n")
        self.assertEqual((doc.get(["a.b", "x y", 1]), doc.source(("a.b", "x y"))), (2, "[1, 2]"))
        self.assertEqual((doc.get([]), len(doc.paths(["a.b"]))), ({"a.b": {"x y": [1, 2]}}, 2))
        self.assertEqual(doc.get(["a.b", "[*]"], "none"), "none")
        doc.set(["a.b", "x y", 0], 3)
        doc.set(["a.b", "c.d"], "e")
        doc.delete(["a.b", "x y", 1])
        self.assertEqual(doc.text, "a.b:\n  x y: [3]\n  c.d: e\n")
        for action in [doc.get, doc.source, doc.paths, doc.delete, lambda path: doc.set(path, 1)]:
            for wrong in [5, None, ["a.b", True], ["a.b", ["x y"]], {"a.b"}, pathlib.Path("a.b")]:
                self.assertIn("a path is a str", str(self.stops(TypeError, action, wrong)))

    def test_update_is_like_the_one_of_a_dict(self):
        text = "a:\n  b: 1.10 # one\n  c: {d: 'x'}  # two\n  e: [1]\n"
        doc = confq.Config(text)
        whole = doc.get("a")
        doc.update("a", whole)
        self.assertEqual((doc.text, doc.notes), (text, []))
        whole.update(b=2, f="3.10")
        doc.update(["a"], whole)
        self.assertEqual(doc.text, text.replace("1.10", "2") + '  f: "3.10"\n')
        self.assertEqual(doc.get("a"), whole)
        before = doc.text
        self.assertEqual(self.stops(confq.ConfqError, doc.update, "a", {"b": 3, "e": "x"}).code, "other-type")
        self.stops(confq.MissingError, doc.update, "x.y", {"z": 1})
        for wrong in [None, [("b", 3)], "b", {3: "b"}, {"b": 3, "g": {1, 2}}]:
            self.stops(TypeError, doc.update, "a", wrong)
        endless = {"b": 3}
        endless["g"] = [endless]
        self.assertIn("contains itself", str(self.stops(ValueError, doc.update, "a", endless)))
        self.assertEqual(doc.text, before)
        doc.update("a", {"e": "x"}, change_type=True)
        doc.update("x.y", {"z": 1}, create=True)
        self.assertEqual((doc.get("a.e"), doc.get("x")), ("x", {"y": {"z": 1}}))
        doc = confq.Config(STREAM)
        doc.update("", {"replicas": 7}, document=2)
        self.assertEqual(doc.get("replicas", document=2), 7)

    def test_the_top_of_a_markdown_page(self):
        self.write("page.md", "---\ntitle: Hello\n---\n# Hello\n\na: {\n")
        doc = confq.open("page.md")
        doc.set("title", doc.get("title") + " you")
        doc.save()
        self.assertEqual(self.read("page.md"), "---\ntitle: Hello you\n---\n# Hello\n\na: {\n")

    def test_one_of_several_documents(self):
        for document, value in [(1, 1), ("Deployment/web", 1), (2, 2)]:
            doc = confq.Config(STREAM)
            self.assertEqual(doc.get("replicas", document=document), value)
            self.assertEqual([entry.value for entry in doc.paths("replicas", document=document)], [value])
            doc.set("replicas", 7, document=document)
            self.assertEqual(doc.text, STREAM.replace(f"replicas: {value}", "replicas: 7"))
            doc.delete("replicas", document=document)
            self.assertEqual(doc.text, STREAM.replace(f"replicas: {value}\n", ""))
        self.assertIn("document=1", str(self.stops(confq.ConfqError, doc.get, "kind")))

    def test_create_change_type_and_parse(self):
        doc = confq.Config(COMPOSE)
        self.assertIn("create=True", str(self.stops(confq.MissingError, doc.set, "services.cache.image", "redis")))
        doc.set("services.cache.image", "redis", create=True)
        self.assertIn("change_type=True", str(self.stops(confq.ConfqError, doc.set, "services.web.replicas", "4")))
        doc.set("services.web.replicas", "4", parse=True)
        self.assertEqual(doc.text, COMPOSE.replace("3", "4") + "  cache:\n    image: redis\n")
        doc.set("services.web.replicas", "4", change_type=True)
        doc.set("services.cache", None, change_type=True)
        self.assertEqual(doc.text, COMPOSE.replace("3", '"4"') + "  cache: null\n")

    def test_a_broken_text_is_a_problem_at_once(self):
        for content in ['a: 1\nb: "hunter2\n', b"a: 1\nb: hunter2 \xe4\n"]:
            self.assertEqual(self.stops(confq.ConfqError, confq.Config, content).line, 2)
        self.write("a.yml", "a: 1\nb: [hunter2\n")
        self.assertEqual(str(self.stops(confq.ConfqError, confq.open, "a.yml")), "a.yml: this is not valid YAML (line 2)")

    def test_a_change_that_stops_leaves_the_ones_before_it(self):
        doc = confq.Config(COMPOSE)
        doc.set("services.web.replicas", 4)
        problem = self.stops(confq.MissingError, doc.delete, "services.web.hunter")
        self.assertEqual((problem.line, doc.text), (4, COMPOSE.replace("3", "4")))

    def test_notes_since_open(self):
        self.write("a.yml", "a: 1\n# hunter2\n\nb: 2\n")
        doc = confq.open("a.yml")
        self.assertEqual(doc.notes, [])
        doc.delete("a")
        doc.set("c", "x")
        with mock.patch.object(confq, "ask", return_value={"notes": [{"message": "from save", "line": None}]}):
            doc.save()
        first = ("a.yml: the comment below a goes with it", 2)
        notes = [(note.message, note.line) for note in doc.notes]
        self.assertEqual(notes, [first, ("a.yml: c is a new key", None), ("from save", None)])

    def test_no_value_is_in_the_name_of_a_document(self):
        self.write("a.yml", "a: hunter2\n")
        self.assertEqual(f"{confq.open('a.yml')} {confq.open('a.yml')!r}", "<confq.Config a.yml> <confq.Config a.yml>")
        self.assertEqual(str(confq.Config("a: hunter2")), "<confq.Config without a file>")

    def test_threads_lose_no_change(self):
        doc = confq.Config("a: 1\n")
        with concurrent.futures.ThreadPoolExecutor(8) as pool:
            list(pool.map(lambda number: doc.set(f"key{number}", number), range(40)))
        self.assertEqual({entry.path for entry in doc.paths()}, {"a", *(f"key{number}" for number in range(40))})


class Save(Case):
    def test_every_other_byte_stays(self):
        self.write("a.yml", "\ufeff# ä\r\na: 1  # one\r\n\r\nb: 'x'")
        doc = confq.open("a.yml")
        doc.set("a", 2)
        doc.save()
        self.assertEqual(self.read("a.yml"), "\ufeff# ä\r\na: 2  # one\r\n\r\nb: 'x'")

    def test_a_thread_can_change_while_another_one_saves(self):
        self.write("a.yml", "a: 0\n")
        doc = confq.open("a.yml")
        with concurrent.futures.ThreadPoolExecutor(2) as pool:
            changes = pool.submit(lambda: [doc.set("a", number) for number in range(1, 40)])
            saves = pool.submit(lambda: [doc.save() for _ in range(40)])
            changes.result(), saves.result()
        doc.save()
        self.assertEqual(self.read("a.yml"), "a: 39\n")

    def test_a_signal_handler_can_save_in_the_middle_of_a_change(self):
        self.write("a.yml", "a: 1\n")
        doc = confq.open("a.yml")
        with doc._lock:
            self.assertTrue(doc._lock.acquire(timeout=1))
            doc._lock.release()
            doc.save()

    def test_a_deleted_folder_is_no_problem_for_a_full_path(self):
        path = self.write("a.yml", "a: 1\n")
        with mock.patch.object(os, "getcwd", side_effect=FileNotFoundError):
            self.assertEqual(confq.open(path).get("a"), 1)

    def test_it_can_be_called_again(self):
        self.write("a.yml", "a: 1\n")
        doc = confq.open("a.yml")
        for value in [2, 3]:
            doc.set("a", value)
            doc.save()
            self.assertEqual(self.read("a.yml"), f"a: {value}\n")

    def test_it_never_writes_over_the_work_of_somebody_else(self):
        self.write("a.yml", "a: 1\n")
        doc = confq.open("a.yml")
        doc.set("a", 2)
        self.write("a.yml", "a: 5\n")
        self.assertIn("changed in the meantime", str(self.stops(confq.ConfqError, doc.save)))
        self.assertEqual(self.read("a.yml"), "a: 5\n")

    def test_it_finds_the_file_from_another_folder(self):
        for name in ["a.yml", "other/a.yml"]:
            self.write(name, "a: 1\n")
        doc = confq.open("a.yml")
        doc.set("a", 2)
        os.chdir("other")
        doc.save()
        self.assertEqual((self.read("a.yml"), self.read("other/a.yml")), ("a: 2\n", "a: 1\n"))

    @unittest.skipIf(os.name == "nt", "not everybody can make a link there")
    def test_dots_behind_a_link(self):
        for name in ["a.yml", "far/a.yml", "far/away/b.yml"]:
            self.write(name, "a: 1\n")
        (self.folder / "link").symlink_to(self.folder / "far" / "away")
        doc = confq.open("link/../a.yml")
        doc.set("a", 2)
        doc.save()
        self.assertEqual((self.read("a.yml"), self.read("far/a.yml")), ("a: 1\n", "a: 2\n"))

    def test_a_document_without_a_file(self):
        self.assertIn("write doc.text", str(self.stops(confq.ConfqError, confq.Config("a: 1\n").save)))


class Values(Case):
    def test_the_type_decides(self):
        for value, expected in [
            ("nginx:1.29", "nginx:1.29"),
            ("3.10", '"3.10"'),
            (True, "true"),
            (None, "null"),
            (2**70, "1180591620717411303424"),
            (1e-05, "1.0e-05"),
            (("x", ["no"]), '\n  - x\n  - - "no"'),
            ({"b": {"c": 1.5}, "d": []}, "\n  b:\n    c: 1.5\n  d: []"),
        ]:
            doc = confq.Config("a: 1\n")
            doc.set("new", value)
            self.assertEqual(doc.text, f"a: 1\nnew: {expected}\n".replace(": \n", ":\n"))

    def test_what_yaml_cannot_hold_is_never_sent(self):
        doc = confq.Config("a: 1\n")
        with mock.patch.object(subprocess, "run") as run:
            for kind, value in [
                (ValueError, float("nan")),
                (ValueError, [float("-inf")]),
                (ValueError, "hunter2 \ud800"),
                (ValueError, {"\udcff": 1}),
                (TypeError, datetime.date(2026, 1, 2)),
                (TypeError, b"hunter2"),
                (TypeError, {"a": ({"hunter2"},)}),
                (TypeError, {1: "hunter2"}),
            ]:
                self.assertRegex(str(self.stops(kind, doc.set, "a", value)), "first|with parse=True")
            self.assertIn("datetime.date", str(self.stops(TypeError, doc.set, "a", datetime.date(2026, 1, 2))))
        run.assert_not_called()

    def test_the_error_for_a_date_says_how_to_write_one(self):
        doc = confq.Config("a: 1\n")
        for value in [datetime.date(2026, 1, 2), datetime.datetime(2026, 1, 2, 3, 4)]:
            message = str(self.stops(TypeError, doc.set, "a", value))
            self.assertIn("set with parse=True writes a date from str(value)", message)
            doc.set("a", str(value), parse=True)
            self.assertEqual(doc.text, f"a: {value}\n")
        # YAML 1.1 reads 12:30:00 as a number
        for value in [datetime.time(12, 30), datetime.timedelta(1)]:
            self.assertIn("turn it into a str", str(self.stops(TypeError, doc.set, "a", value)))


class Problems(Case):
    def test_they_come_out_of_a_pool_of_processes(self):
        doc = confq.Config(COMPOSE)
        problem = self.stops(confq.ConfqError, doc.set, "services.web", "x")
        self.assertEqual(problem.line, 3)
        for error in [problem, self.stops(confq.MissingError, doc.get, "services.web.x")]:
            for other in [pickle.loads(pickle.dumps(error)), copy.copy(error), copy.deepcopy(error)]:
                self.assertEqual((type(other), str(other), vars(other)), (type(error), str(error), vars(error)))
        self.assertTrue(issubclass(confq.MissingError, confq.ConfqError))

    def test_the_page_has_every_code(self):
        self.assertEqual(self.stops(confq.MissingError, confq.Config(COMPOSE).get, "x").code, "missing")
        self.assertEqual(self.stops(confq.ConfqError, confq.Config, b"a: \xff").code, "not-valid")
        self.assertEqual(self.stops(confq.ConfqError, confq.Config("a: 1").save).code, "no-file")
        page = (ROOT / "docs" / "python.md").read_text(encoding="utf-8")
        table = page.partition("| `code` |")[2].partition("\n\n")[0]
        self.assertEqual(sorted(re.findall(r"^\| `([a-z-]+)`", table, re.MULTILINE)), sorted(_program.Code.__args__))


class Page(Case):
    def test_every_example_of_the_page(self):
        """`file: NAME` above a block writes a file, `now: NAME` compares it. `text` is what the script above it prints."""
        page = (ROOT / "docs" / "python.md").read_text(encoding="utf-8")
        blocks = re.findall(r"^(?:<!-- ([\w ]+): ([^\n]+) -->\n)?```(\w+)\n(.*?)^```$", page, re.DOTALL | re.MULTILINE)
        self.assertEqual(len(blocks), page.count("\n```") // 2)
        names, printed = {}, ""
        for mark, name, language, text in blocks:
            if language == "text":
                self.assertEqual(printed.rstrip(), text.rstrip())
                printed = ""
                continue
            self.assertEqual(printed, "", "the page does not show this")
            if language == "python":
                with contextlib.redirect_stdout(io.StringIO()) as output:
                    exec(text, names)
                printed = output.getvalue()
            elif mark == "file":
                self.write(name, text)
            elif mark == "now":
                self.assertEqual(self.read(name), text)
            else:
                self.assertEqual(mark, "not run", f"nobody looks at this block:\n{text}")
        self.assertEqual(printed, "", "the page does not show this")


class Program(Case):
    def find(self, packages):
        """The program for a module in this folder, without the one that was found before."""
        with mock.patch.object(_program, "PACKAGES", str(packages)):
            return _program.find.__wrapped__()

    def test_the_order_of_the_places(self):
        packages = self.folder / "lib" / "packages"
        self.write(
            f"lib/packages/confq_cli-{VERSION}.dist-info/RECORD", f"confq/__init__.py,,\n../../scripts/{PROGRAM},sha256=x,1\n"
        )
        written_down, target, path = [
            self.write(f"{name}/{PROGRAM}", "x") for name in ["scripts", "lib/packages/bin", "path"]
        ]
        self.write(PROGRAM, "nobody asks a program that only lies in the current folder")
        self.write(f"weak/{PROGRAM}", "nobody can start this one").chmod(0o644)
        with mock.patch.dict(os.environ, PATH=os.pathsep.join(["", *(["weak"] if os.name != "nt" else []), "path"])):
            self.assertEqual(self.find(packages), str(target))
            target.unlink()
            self.assertEqual(self.find(packages), str(written_down))
            written_down.write_bytes(b"the program of somebody else has another size")
            self.assertEqual(self.find(packages), str(path))
            path.unlink()
            self.assertIn("missing", str(self.stops(confq.ConfqError, self.find, packages)))

    def test_a_module_without_a_record(self):
        path = self.write(f"path/{PROGRAM}", "x")
        with mock.patch.dict(os.environ, PATH=str(self.folder / "path")):
            self.assertEqual(self.find(self.folder / "lib"), str(path))

    def test_a_record_without_sizes_and_with_strange_lines(self):
        program = self.write(f"scripts/{PROGRAM}", "x")
        record = self.write(f"lib/confq_cli-{VERSION}.dist-info/RECORD", "")
        record.write_bytes(f"\nconfq/__init__.py\n\xe4,,\n../scripts/{PROGRAM},,\n".encode("latin-1"))
        self.assertEqual(self.find(self.folder / "lib"), str(program))

    @unittest.skipIf(os.name == "nt", "not everybody can make a link there")
    def test_a_link_on_the_way(self):
        program = self.write(f"scripts/{PROGRAM}", "x")
        self.write(f"far/away/confq_cli-{VERSION}.dist-info/RECORD", f"../scripts/{PROGRAM},,1\n")
        (self.folder / "lib").symlink_to(self.folder / "far" / "away")
        self.assertEqual(self.find(self.folder / "lib"), str(program))
        # the way in the record can also start in the real folder
        shutil.move(str(self.folder / "scripts"), str(self.folder / "far" / "scripts"))
        self.assertEqual(self.find(self.folder / "lib"), str(self.folder / "far" / "scripts" / PROGRAM))

    def test_every_way_to_install(self):
        script = self.write("script.py", "import confq; print(confq.Config('a: 1').get('a')); print(confq._program.find())")
        subprocess.run([sys.executable, "-m", "venv", "environment"], check=True)
        scripts = self.folder / "environment" / SCRIPTS
        install(python=str(scripts / "python"))
        install("--prefix", str(self.folder / "prefix"))
        in_prefix = next(self.folder.glob("prefix/**/confq/__init__.py")).parent.parent
        for python, packages, program in [
            (scripts / "python", "", scripts / PROGRAM),
            (sys.executable, in_prefix, next(self.folder.glob(f"prefix/**/{SCRIPTS}/{PROGRAM}"))),
            (sys.executable, SITE, SITE / "bin" / PROGRAM),
        ]:
            environment = {**os.environ, "PYTHONPATH": str(packages)}
            ran = subprocess.run([str(python), str(script)], env=environment, stdout=subprocess.PIPE, check=True)
            value, found = ran.stdout.decode().splitlines()
            self.assertEqual((value, os.path.realpath(found)), ("1", os.path.realpath(program)))

    def test_a_program_that_does_not_answer(self):
        with mock.patch.object(_program, "VERSION", "0.9.0"):
            problem = self.stops(confq.ConfqError, confq.Config, "a: 1")
        self.assertIn(f"the module has the version 0.9.0, and the program has {VERSION}", str(problem))
        for said in [b"hello\n", b"", b"1\n", b"[1]\n"]:
            with mock.patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], 0, said, b"")):
                self.assertIn("another program", str(self.stops(confq.ConfqError, confq.Config, "a: 1")))
        for code, said, expected in [(2, b"error: unknown flag: --library\n", "it is too old"), (-9, b"", "exit code -9")]:
            with mock.patch.object(subprocess, "run", return_value=subprocess.CompletedProcess([], code, b"", said)):
                self.assertIn(expected, str(self.stops(confq.ConfqError, confq.Config, "a: 1")))
        with mock.patch.object(_program, "find", return_value=str(self.write("broken.exe", "\0"))):
            self.assertIn("does not start", str(self.stops(confq.ConfqError, confq.Config, "a: 1")))

    @mock.patch.object(subprocess, "CREATE_NO_WINDOW", 0x08000000, create=True)
    def test_no_window_flashes_up(self):
        answer = subprocess.CompletedProcess([], 0, b"{}")
        with mock.patch.object(subprocess, "run", return_value=answer) as run:
            _program.ask()
        self.assertEqual(run.call_args[1]["creationflags"], 0x08000000)

    def test_a_quick_import_and_no_output(self):
        self.write("a.yml", "a: 1\n# below\n\nb: 2\n")
        script = """
import sys
sys.path.insert(0, sys.argv[1])
import confq
assert not {"json", "subprocess", "csv", "inspect", "shutil", "importlib.metadata"} & set(sys.modules)
doc = confq.open("a.yml")
doc.delete("a")
doc.save()
assert doc.notes
try:
    doc.get("a")
except confq.MissingError:
    pass
"""
        ran = subprocess.run(
            [sys.executable, "-S", "-c", script, str(SITE)], stdout=subprocess.PIPE, stderr=subprocess.STDOUT
        )
        self.assertEqual((ran.returncode, ran.stdout), (0, b""))

    @unittest.skipIf(os.name == "nt", "the slow program is a shell script")
    def test_ctrl_c_ends_the_script(self):
        slow = self.write("slow", "#!/bin/sh\ntouch started\nexec sleep 60\n")
        script = f"import confq; confq._program.find = lambda: {str(slow)!r}; confq.Config('a: 1')"
        environment = {**os.environ, "PYTHONPATH": str(SITE)}
        with subprocess.Popen([sys.executable, "-c", script], env=environment, stderr=subprocess.PIPE) as process:
            while process.poll() is None and not (self.folder / "started").exists():
                time.sleep(0.01)
            process.send_signal(signal.SIGINT)
            self.assertEqual(process.communicate(timeout=20)[1].split()[-1], b"KeyboardInterrupt")


class Wheels(Case):
    def test_six_wheels_with_the_module(self):
        for output in ["one", "two"]:
            for target in registries.TARGETS:
                registries.wheel("confq-cli", VERSION, target, PROGRAM, target.encode(), self.folder / output)
        wheels = sorted((self.folder / "one").iterdir())
        tags = [tag for _, _, tag in registries.TARGETS.values()]
        self.assertEqual([wheel.name for wheel in wheels], sorted(f"confq_cli-{VERSION}-py3-none-{tag}.whl" for tag in tags))
        folder = ROOT / "packaging" / "python" / "confq"
        module = {path.name for path in folder.iterdir() if path.is_file()}
        for path in wheels:
            self.assertEqual(path.read_bytes(), (self.folder / "two" / path.name).read_bytes())
            with zipfile.ZipFile(path) as wheel:
                self.assertEqual({entry.date_time[0] for entry in wheel.infolist()}, {1980})
                names = wheel.namelist()
                self.assertEqual({name[6:] for name in names if name.startswith("confq/")}, module)
                record = wheel.read(f"confq_cli-{VERSION}.dist-info/RECORD").decode()
                self.assertEqual([line.split(",")[0] for line in record.splitlines()], names)
                self.assertIn(f'VERSION = "{VERSION}"', wheel.read("confq/_program.py").decode())

    def test_the_types_are_complete(self):
        if not shutil.which("mypy"):
            # nobody would see in GitHub that it was left out
            stop = self.fail if "GITHUB_ACTIONS" in os.environ else self.skipTest
            stop("mypy is not installed")
        script = 'import confq\nenv = {"LANG": "C"}\ndoc = confq.open("a.yml")\ndoc.set("env", env)\ndoc.update("env", env)\n'
        files = [str(SITE / "confq"), str(self.write("script.py", script))]
        environment = {**os.environ, "MYPYPATH": str(SITE)}
        ran = subprocess.run(["mypy", "--strict", *files], stdout=subprocess.PIPE, env=environment)
        self.assertEqual(ran.returncode, 0, ran.stdout.decode())


if __name__ == "__main__":
    unittest.main()
