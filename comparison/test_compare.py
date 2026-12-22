"""Checks the counting with small files where the answer is known. Usage: python3 comparison/test_compare.py"""

import json
import pathlib
import subprocess
import sys
import tempfile
import unittest

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import compare


def counted(before, after, own=(), **more):
    return compare.count(before.encode(), after.encode(), own, **more)


def judged(before, after):
    return compare.compared(compare.expected(before.encode(), compare.nothing), after.encode())


def case(text, seed="a", kind="compose"):
    return compare.make_case(kind, "somebody/something", "file.yml", text.encode(), seed)


class Lines(unittest.TestCase):
    before = "a: 1\nb:\n  - x\n  - y\nc: 3\n"

    def test_nothing_changed(self):
        found = counted(self.before, self.before)
        self.assertEqual((found["other lines"], found["same bytes"]), (0, True))

    def test_the_wanted_line_does_not_count(self):
        self.assertEqual(counted(self.before, self.before.replace("c: 3", "c: 4"), {4})["other lines"], 0)

    def test_other_lines_count_once(self):
        after = "a: 1\nb:\n- x\n- y\nc: 4\n"
        self.assertEqual(counted(self.before, after, {4})["other lines"], 2)

    def test_a_new_line_counts(self):
        self.assertEqual(counted(self.before, "---\n" + self.before)["other lines"], 1)

    def test_a_wanted_new_line_does_not_count(self):
        self.assertEqual(counted(self.before, self.before + "d: 4\n", more=1)["other lines"], 0)

    def test_moved_lines_count(self):
        self.assertEqual(counted("a: 1\nb: 2\nc: 3\n", "c: 3\na: 1\nb: 2\n")["other lines"], 1)

    def test_all_lines_gone(self):
        self.assertEqual(counted(self.before, "")["other lines"], 5)

    def test_the_end_of_a_line_does_not_count(self):
        found = counted(self.before, self.before.replace("\n", "\r\n"))
        self.assertEqual((found["other lines"], found["same bytes"]), (0, False))

    def test_longest_common_part(self):
        self.assertEqual(compare.common(list("abcbdab"), list("bdcaba")), 4)
        self.assertEqual(compare.common([], ["a"]), 0)


class Comments(unittest.TestCase):
    before = "# top\na: 1 # one\n\nb: '# text' # two\nc: |  # three\n  # text\n\nd: x#y\n# end\n"

    def test_only_real_comments_count(self):
        self.assertEqual(
            [text for text, *_ in compare.surroundings(self.before.encode())[0]], ["# top", "# one", "# two", "# three", "# end"]
        )

    def test_lost(self):
        found = counted(self.before, self.before.replace(" # two", "").replace("# end\n", ""))
        self.assertEqual((found["comments"], found["comments lost"], found["comments moved"]), (5, 2, 0))

    def test_one_of_two_equal_comments_is_lost(self):
        self.assertEqual(counted("a: 1 # x\nb: 2 # x\n", "a: 1 # x\nb: 2\n")["comments lost"], 1)

    def test_moved(self):
        found = counted("a: 1\n# about b\nb: 2\nc: 3\n", "a: 1\nb: 2\n# about b\nc: 3\n")
        self.assertEqual((found["comments lost"], found["comments moved"]), (0, 1))

    def test_other_spaces_are_no_move(self):
        found = counted("a: 1   # x\nb:\n    - 2 # y\n", "a: 1 # x\nb:\n- 2 # y\n")
        self.assertEqual((found["comments lost"], found["comments moved"]), (0, 0))

    def test_null_and_nothing_are_the_same_neighbour(self):
        found = counted("a: null\n# b\nb: ~ # c\nc: 1\n", "a:\n# b\nb: null # c\nc: 1\n")
        self.assertEqual((found["comments lost"], found["comments moved"]), (0, 0))

    def test_a_version_at_the_wrong_step(self):
        """What yq (Python) 4.4.5 does with the workflows of several projects."""
        before = "- uses: x # v1\n  with:\n    a: 1\n- uses: y # v2\n  with:\n    b: 1\n"
        after = "- uses: x # v1\n  with: # v2\n    a: 1\n- uses: y\n  with:\n    b: 1\n"
        found = counted(before, after)
        self.assertEqual((found["comments lost"], found["comments moved"]), (0, 1))

    def test_the_wanted_value_is_no_move(self):
        found = counted("a: 1 # x\n", "a: 2 # x\n", {0}, renamed={"2": "1"})
        self.assertEqual((found["comments lost"], found["comments moved"]), (0, 0))


class BlankLines(unittest.TestCase):
    def test_lost(self):
        found = counted("a: 1\n\n\nb: 2\n  \nc: 3\n", "a: 1\n\nb: 2\nc: 3\n")
        self.assertEqual((found["blank lines"], found["blank lines lost"]), (3, 2))

    def test_inside_of_a_text_they_are_data(self):
        text = "a: |\n  one\n\n  two\n\nb: 'x\n\n  y'\n"
        self.assertEqual(compare.surroundings(text.encode())[1], 1)

    def test_at_the_end_of_a_kept_text_they_are_data(self):
        self.assertEqual(compare.surroundings(b"a: |+\n  one\n\nb: 1\n")[1], 0)

    def test_first_and_last_line(self):
        self.assertEqual(compare.surroundings(b"\na: 1\n\n")[1], 2)


class Data(unittest.TestCase):
    def test_another_layout_is_right(self):
        self.assertEqual(judged("a:\n    - 'x' # c\nb: {c: 1}\n", "a:\n- x\nb:\n  c: 1\n"), "right")

    def test_the_order_of_keys_is_no_data_but_the_order_of_a_list_is(self):
        self.assertEqual(judged("a: 1\nb: 2\n", "b: 2\na: 1\n"), "right")
        self.assertEqual(judged("- 1\n- 2\n", "- 2\n- 1\n"), "wrong")

    def test_filled_in_aliases_are_right(self):
        self.assertEqual(judged("a: &x {b: 1}\nc:\n  <<: *x\n  d: 2\ne: *x\n", "a: {b: 1}\nc: {b: 1, d: 2}\ne: {b: 1}\n"), "right")

    def test_the_same_number_is_right(self):
        self.assertEqual(judged("a: 4.10\nb: 0x10\n", "a: 4.1\nb: 16\n"), "right")
        self.assertEqual(judged("a: '4.10'\n", "a: 4.10\n"), "wrong")

    def test_no_without_quotes(self):
        self.assertEqual(judged("a: 'no'\n", "a: no\n"), "right for YAML 1.2")
        self.assertEqual(judged("a: no\n", "a: false\n"), "right for YAML 1.1")

    def test_wrong(self):
        self.assertEqual(judged("a: 1\nb: 2\n", "a: 1\n"), "wrong")
        self.assertEqual(judged("a: 1\n---\nb: 2\n", "a: 1\n"), "wrong")
        self.assertEqual(judged("a: !secret x\n", "a: x\n"), "wrong")
        self.assertEqual(judged("a: '1'\n", "a: 1\n"), "wrong")

    def test_unreadable(self):
        self.assertEqual(judged("a: 1\n", "a: [1\n"), "unreadable")


class Choice(unittest.TestCase):
    text = "a: one\nb: 2\nc: [x, y, z]\nd: &d {e: five}\nf: *d\ng: |\n  text\nh: 1\nh: 2\ni: true\n"

    def test_the_same_seed_gives_the_same_value(self):
        self.assertEqual(case(self.text), case(self.text))
        self.assertGreater(len({case(self.text, str(seed)).path for seed in range(50)}), 3)

    def test_only_values_with_one_clear_place(self):
        paths = {case(self.text, str(seed)).path for seed in range(200)}
        self.assertEqual(paths, {("a",), ("b",), ("c", 0), ("c", 1), ("c", 2)})

    def test_the_new_value_keeps_the_way_of_writing(self):
        for text, new in (("a: 'it''s'\n", "it''s-new"), ('a: "x\\ty"\n', "x\\ty-new"), ("a: one\n", "one-new"), ("a: 9\n", "10")):
            with self.subTest(text):
                self.assertEqual(case(text).rewritten(case(text).new), new)

    def test_templates_are_left_out(self):
        self.assertIsNone(case("a: {{ x }}\nb: 1\n"))


class OneOfSeveralDocuments(unittest.TestCase):
    def told_by(self, *texts, number=0):
        return compare.told_by(compare.compose("\n---\n".join(texts).encode(), "1.1"), number)

    def test_one_text_is_enough(self):
        self.assertEqual(self.told_by("kind: A", "kind: B\nx: 1", number=1), ((("kind",), "B"),))
        self.assertEqual(self.told_by("kind: A\nmetadata: {name: a}", "kind: A\nmetadata: {name: b}"), ((("metadata", "name"), "a"),))

    def test_two_texts(self):
        texts = "kind: A\nmetadata: {name: a}", "kind: A\nmetadata: {name: b}", "kind: B\nmetadata: {name: a}"
        self.assertEqual(self.told_by(*texts), ((("kind",), "A"), (("metadata", "name"), "a")))

    def test_the_same_document_twice(self):
        self.assertEqual(self.told_by("kind: A", "kind: A"), ())


class StandIns(unittest.TestCase):
    """Small scripts take the place of the programs. Every tool is judged in the same way, ymlio too."""

    def setUp(self):
        folder = tempfile.TemporaryDirectory()
        self.addCleanup(folder.cleanup)
        self.addCleanup(setattr, compare, "OUTPUT", compare.OUTPUT)
        compare.OUTPUT = pathlib.Path(folder.name)
        for name in ("programs", "work"):
            (compare.OUTPUT / name).mkdir()
        for name in [*compare.TOOLS, *compare.PYTHON_PROGRAMS]:
            self.write_program(name, "exit 3")
        compare.install_counters()

    def write_program(self, name, script):
        program = compare.OUTPUT / "programs" / name
        program.write_text(f"#!/bin/bash\nPATH=/usr/bin:/bin\n{script}\n")
        program.chmod(0o755)


class Tools(StandIns):
    text = "# top\na: one\n\nb: [1, 2]\n"
    case = compare.Case("file.yml", "compose", text.encode(), 1, 0, ("a",), "one", True, (1,), "one", "", (2, 0))

    def judge(self, script, tool="ymlio"):
        self.write_program(tool, script)
        return {row["task"]: row for row in compare.change_task(self.case) if row["tool"] == tool}

    def test_a_careful_ymlio(self):
        found = self.judge('sed -i "s/^a: .*/a: $5/" f.yml')
        self.assertEqual(
            {task: (row["result"], row["other lines"]) for task, row in found.items()},
            dict.fromkeys(["change", "same", "again"], ("right", 0)),
        )
        self.assertTrue(found["same"]["same bytes"])

    def test_a_careless_ymlio(self):
        found = self.judge('printf "a: %s\\nb:\\n  - 1\\n  - 2\\n" "$5" > f.yml')
        self.assertEqual(found["change"]["result"], "right")
        self.assertEqual((found["change"]["other lines"], found["change"]["comments lost"], found["change"]["blank lines lost"]), (3, 1, 1))
        self.assertFalse(found["same"]["same bytes"])
        self.assertEqual(found["again"]["other lines"], 0)

    def test_an_ymlio_that_changes_something_else(self):
        self.assertEqual(self.judge('sed -i "s/one/$5/; s/2/3/" f.yml')["change"]["result"], "wrong")

    def test_a_program_that_reads_its_input(self):
        found = self.judge("""[[ $4 =~ \\"(one.*)\\"$ ]] && sed "s/^a: .*/a: ${BASH_REMATCH[1]}/" """, "dasel")
        self.assertEqual({task: row["other lines"] for task, row in found.items()}, {"change": 0, "same": 0, "again": 0})
        self.assertTrue(found["change"]["command"].endswith("< f.yml > new.yml && mv new.yml f.yml"))
        self.assertEqual(self.judge("echo half; exit 1", "dasel")["change"]["result"], "refused")

    def test_a_yq_that_drops_blank_lines(self):
        script = """[[ $* == *strenv* ]] && value="$NEW" || value=one
        text=$(sed "s/^a: .*/a: $value/; /^$/d" f.yml); [[ $1 == -i ]] && echo "$text" > f.yml || echo "$text" """
        ways = "yq", "yq, best layout", "yq, then diff -B and patch", "yq twice, then diff and patch"
        self.write_program("yq", script)
        found = {row["tool"]: row for row in compare.change_task(self.case) if row["task"] == "change" and row["tool"] in ways}
        self.assertEqual([found[way]["result"] for way in ways], ["right"] * 4)
        # diff -B sees the blank line right behind the value as a part of the change
        self.assertEqual([found[way]["other lines"] for way in ways], [1, 1, 1, 0])

    def test_the_shown_command_can_be_copied(self):
        self.assertEqual(self.judge("exit 0", "yq")["change"]["command"].partition(" ")[0], "NEW=one-new")

    def test_what_can_go_wrong(self):
        for script, result in (
            ("echo no >&2; exit 2", "refused"),
            ("echo x > f.yml; exit 1", "failed"),
            ("echo x > f.yml; kill -SEGV $$", "failed"),
            ("exit 0", "nothing done"),
            ("rm f.yml", "wrong"),
            ("echo 'a: [' > f.yml", "unreadable"),
        ):
            with self.subTest(script):
                self.assertEqual(self.judge(script)["change"]["result"], result)

    def test_the_time_limit(self):
        with compare.fresh_folder() as folder:
            outcome = compare.run(["sleep", "30"], folder, limit=0.2)
        self.assertIsNone(outcome.code)
        self.assertLess(outcome.seconds, 10)
        self.assertEqual(compare.judge(b"", b"", outcome, {})["result"], "time limit")

    def test_ymlio_joins_the_lines_of_a_text(self):
        """What ymlio 1.0.0 did with: ymlio set f.yml a "one two"."""
        found = counted("a: one\n  two # c\n", "a: one two # c\n")
        self.assertEqual((found["other lines"], found["same bytes"], found["comments lost"]), (2, False, 0))


    def test_reading(self):
        for script, result in (
            ("echo one", "right"),
            ("echo '\"one\"'", "right in quotes"),
            ("echo on", "other text"),
            ("echo one; exit 1", "refused"),
        ):
            with self.subTest(script):
                self.write_program("ymlio", script)
                self.assertEqual({row["tool"]: row["result"] for row in compare.read_task(self.case)}["ymlio"], result)


class Tasks(StandIns):
    compose = case("# top\nservices:\n  web:\n    image: a # x\n\n  db:\n    image: b\n    restart: always\n")
    objects = case("# top\nkind: A\nmetadata:\n  name: a\n---\nkind: B\nmetadata:\n  name: b # c\n", kind="kubernetes")

    def result(self, tool, script, rows):
        self.write_program(tool, script)
        return next((row["result"], row.get("other lines"), row["programs"]) for row in rows if row["tool"] == tool)

    def test_split_and_back(self):
        for script, result in (
            ("[[ $1 == split ]] && cp f.yml part || cp part f.yml", ("right", 0, 2)),
            ("[[ $1 == split ]] && cp f.yml part || grep . part > f.yml", ("right", 1, 2)),
            ("[[ $1 == split ]] && cp f.yml part || grep -v image part > f.yml", ("wrong", 2, 2)),
            ("exit 1", ("refused", None, 1)),
        ):
            with self.subTest(script):
                self.assertEqual(self.result("ymlio", script, compare.back_task(self.compose, "services", compare.SERVICES_TO_PARTS)), result)

    def test_the_best_way_of_several_counts(self):
        script = "[[ $1 != -s ]] && { [[ $* == *I4*-c* ]] && cp f.yml new || grep . f.yml > new; cp new f.yml; }"
        rows = compare.back_task(self.compose, "services", compare.SERVICES_TO_PARTS)
        self.assertEqual(self.result("yq", script + "; true", rows), ("right", 0, 2))

    def test_objects(self):
        split = "mkdir parts; csplit -s -z -n 2 -f parts/ f.yml '/^---/' '{*}'"
        for script, result in (
            (split, ("right", 0, 1)),
            (split + "; sed -i '/^#/d; s/ # c//' parts/*", ("right", 2, 1)),
            (split + "; rm parts/01", ("wrong", 3, 1)),
            ("exit 1", ("refused", None, 1)),
        ):
            with self.subTest(script):
                self.assertEqual(self.result("ymlio", script, compare.objects_task(self.objects)), result)

    def test_the_question(self):
        rows = lambda text: (row for row in compare.list_tasks(text) if row["task"] == "question")
        self.assertEqual(self.result("yq", "echo web", rows(self.compose)), ("right", None, 1))
        self.assertEqual(self.result("yq", "echo web; echo db", rows(self.compose)), ("wrong", None, 1))
        self.assertEqual(self.result("yaml-rt", """echo '"/services/web": {}'""", rows(self.compose)), ("right", None, 2))
        self.assertEqual(self.result("yq", "echo no >&2; exit 1", rows(case("services:\n  a:\n    restart: x\n"))), ("wrong", None, 1))

    def test_every_service(self):
        paths = "[[ $1 == paths ]] && exec printf 'services.web.image\\ta\\nservices.db.image\\tb\\nservices.db.restart\\talways\\n'\n"
        paths += '[[ $* == "set f.yml services.db.restart unless-stopped services.web.restart unless-stopped" ]] || exit 1\n'
        careful = "sed -i 's/always/unless-stopped/; s/^    image: a.*/&\\n    restart: unless-stopped/' f.yml"
        for script, result in (
            (careful, ("right", 0, 9)),
            (careful + "; echo '# new' >> f.yml", ("right", 1, 9)),
            ("sed -i 's/always/unless-stopped/' f.yml", ("wrong", 0, 9)),
        ):
            with self.subTest(script):
                rows = (row for row in compare.list_tasks(self.compose) if row["task"] == "every service")
                self.assertEqual(self.result("ymlio", paths + script, rows), result)

    def test_examine_does_all_tasks_of_a_kind(self):
        tasks = lambda case: set(row["task"] for row in compare.examine(case)) - {"change", "same", "again", "read"}
        self.assertEqual(tasks(self.compose), {"services", "question", "every service"})
        self.assertEqual(tasks(self.objects), {"documents", "objects"})


class Ruamel(unittest.TestCase):
    """The layout of a file must not get lost because of our own script."""

    def change(self, text, place, value, *layout):
        folders = [str(compare.unpack("ruamel.yaml"))]
        with tempfile.TemporaryDirectory() as folder:
            file = pathlib.Path(folder, "f.yml")
            file.write_text(text)
            start = f"import sys, runpy; sys.path[:0] = {folders}; runpy.run_path({str(compare.HERE / 'ruamel_set.py')!r}, run_name='__main__')"
            words = [sys.executable, "-I", "-c", start, file, "0", json.dumps(place), json.dumps(value), *map(str, layout)]
            subprocess.run(words, check=True, timeout=20)
            return file.read_text()

    def test_a_list_at_the_top(self):
        text = "- hosts: all\n  tasks:\n    - name: one\n      run: |\n        x\n\n          y\n- hosts: b\n"
        self.assertEqual(self.change(text, [0, "hosts"], "all-new", 2, 2), text.replace("all", "all-new"))

    def test_a_list_below_a_key(self):
        text = "a:\n  - b:\n      - 1\n"
        self.assertEqual(self.change(text, ["a", 0, "b", 0], 2, 2, 2), text.replace("1", "2"))

    def test_the_first_dashes(self):
        for text, dashes in (("# one\n\n# two\n---\na: 1\n", True), ("\n" * 40 + "# one\na: 1\n", False), ("a: 1 # ---\n", False)):
            with self.subTest(text):
                self.assertEqual("---\n" in self.change(text, ["a"], 2, 2, 0).replace("# ---", ""), dashes)


class Tables(unittest.TestCase):
    def row(self, tool, **more):
        found = {
            "file": "x",
            "documents": 1,
            "task": "change",
            "tool": tool,
            "result": "right",
            "other lines": 0,
            "comments": 1,
            "comments lost": 0,
            "comments moved": 0,
        }
        return {**found, "blank lines": 0, "blank lines lost": 0, **more}

    def test_the_best_tool_comes_first(self):
        rows = [self.row("ymlio", **{"other lines": 7, "comments lost": 1}), self.row("other"), self.row("ymlio", result="refused")]
        first, second = compare.change_table(rows).splitlines()[2:]
        self.assertEqual(first, "| other | 1 of 1 | 1 of 1 | 0 (0) | 0 of 1 | 0 of 0 | 0 of 0 |")
        self.assertTrue(second.startswith("| ymlio | 1 of 2 | 0 of 2 | 0 (7) | 1 of 2 |"), second)

    def test_middle_and_most(self):
        self.assertEqual(compare.middle_and_most([{"other lines": value} for value in [0, 0, 0, 5, 1, 0, 9, 0, 100, 2]]), "0 (9)")

    def test_right_for_one_kind_of_reader(self):
        rows = [self.row("x"), self.row("x", result="right for YAML 1.2")]
        self.assertEqual(compare.right_cell(rows), "1 of 2, 1 more for YAML 1.2 only")

    def test_the_page_needs_its_marks(self):
        results = {
            "run": {"mode": "quick", "files": 1, "all files": 2, "date": "today", "machine": "a computer"},
            "rows": [self.row("ymlio")],
            "speed": [],
        }
        with tempfile.TemporaryDirectory() as folder:
            page = pathlib.Path(folder, "page.md")
            page.write_text("no marks\n")
            self.assertRaises(SystemExit, compare.write_page, results, page)
            page.write_text(
                "first\n" + "".join(f"{compare.start_mark(name)}{compare.END_MARK}\n" for name in ("change", "more")) + "last\n"
            )
            compare.write_page(results, page)
            once = page.read_text()
            compare.write_page(results, page)
            self.assertIn("| ymlio | 1 of 1 |", once)
            self.assertTrue(once.startswith("first\n") and once.endswith("last\n"))
            self.assertEqual(once, page.read_text())


class Lists(unittest.TestCase):
    def test_every_file_has_a_checksum(self):
        for source in json.loads((compare.HERE / "files.json").read_text())["repositories"]:
            self.assertRegex(source["commit"], "^[0-9a-f]{40}$")
            for checksum in source["files"].values():
                self.assertRegex(checksum, "^[0-9a-f]{40}$")


if __name__ == "__main__":
    unittest.main()
