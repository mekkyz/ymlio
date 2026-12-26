"""Checks the counting with small files where the answer is known. Usage: python3 comparison/test_compare.py"""

import http.client
import json
import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import compare


def counted(before, after, own=(), **more):
    return compare.count(before.encode(), after.encode(), own, **more)


def judged(before, after):
    return compare.compared(compare.expected(before.encode(), compare.nothing), after.encode())


def case(text, seed="a", kind="compose", sort=compare.SHORT):
    return compare.make_case(kind, "somebody/something", "file.yml", text.encode(), seed, sort)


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


class JsonWithComments(unittest.TestCase):
    text = '{\n  // top\n  "a": "x", // a\n\n  /* b\n     c */\n  "b": [1, true, -0.5, null,],\n}\n'

    def case(self, text, seed="a"):
        return compare.make_case("tsconfig", "somebody/something", "app/tsconfig.json", text.encode(), seed)

    def judged(self, before, after):
        return compare.compared(compare.expected(before.encode(), compare.nothing, [compare.JSON]), after.encode())

    def test_the_same_data_with_other_blanks_and_comments_is_right(self):
        self.assertEqual(self.judged(self.text, '{"b":[1,true,-0.5,null],"a":"\\u0078"}'), "right")
        for wrong in ('{"a":"x","b":[1,true,-0.5]}', '{"a":"x","b":[1,1,-0.5,null]}', '{"a":"x","b":["1",true,-0.5,null]}'):
            self.assertEqual(self.judged(self.text, wrong), "wrong")

    def test_what_is_no_json(self):
        for text in ("", "{a: 1}", "{'a': 1}", '{"a" 1}', '{"a": 1 "b": 2}', '{"a": 01}', '{"a": yes}', "[1] [2]", "[1", '["a\nb"]', "[1 / 2]", "[,]"):
            with self.subTest(text):
                self.assertEqual(self.judged("[1]", text), "unreadable")

    def test_only_values_with_one_clear_place(self):
        found = {(case.path, case.own, case.written) for case in (self.case(self.text, str(seed)) for seed in range(50))}
        self.assertEqual(found, {(("a",), (2,), "x"), (("b", 0), (6,), "1")})
        self.assertEqual(self.case(self.text).file, "tsconfig.json")
        self.assertIsNone(self.case('{"a": true}'))

    def test_comments_and_blank_lines(self):
        count = lambda after: compare.count(self.text.encode(), after.encode(), look=compare.json_surroundings)
        same = count(self.text)
        self.assertEqual((same["comments"], same["blank lines"], same["other lines"]), (3, 1, 0))
        self.assertEqual(count(self.text.replace("     c", "  c"))["comments lost"], 0)
        self.assertEqual(count(self.text.replace(" // a", ""))["comments lost"], 1)
        self.assertEqual(count(self.text.replace('"x", // a', '"x", ').replace("true,", "true, // a\n"))["comments moved"], 1)
        self.assertEqual(count(self.text.replace("\n\n", "\n"))["blank lines lost"], 1)

    def test_a_comment_in_a_text_is_none(self):
        self.assertEqual(compare.json_surroundings(b'{"a": "http://x /* y */"}'), ([], 0))
        self.assertFalse(compare.is_json_kind(b'{"a": "http://x"}'))
        self.assertTrue(compare.is_json_kind(b"[] // x"))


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

    def test_a_line_break_at_the_end_stays_as_it_is_written(self):
        found = case('a: "one\\ntwo\\n"\n', sort=compare.LONG_TEXT)
        self.assertEqual(found.rewritten(found.new), "one\\ntwo\\n-new")

    def test_long_texts_and_block_texts_are_picked_apart(self):
        text = f"a: one\nb: |-  # c\n  two\n\n  three\n\nc: {'x' * 101}\nd: 'four\n\n  five'\ne: '{'x' * 100}'\n"
        picked = lambda sort: {case(text, str(seed), sort=sort).path for seed in range(50)}
        self.assertEqual(picked(compare.SHORT), {("a",), ("e",)})
        self.assertEqual(picked(compare.LONG_TEXT), {("c",), ("d",)})
        block = case(text, sort=compare.BLOCK)
        self.assertEqual((block.path, block.own, block.new), (("b",), (1, 2, 3, 4), "two\n\nthree-new"))
        self.assertIsNone(case("a: one\n", sort=compare.BLOCK))

    def test_a_block_text_keeps_its_line_break(self):
        found = case("a:\n    b: |\n        one\n          two\n    c: 1\n", sort=compare.BLOCK)
        self.assertEqual(found.new, "one\n  two-new\n")
        self.assertEqual(found.rewritten(found.new), "|\n        one\n          two-new\n")
        self.assertEqual(compare.in_rt(found, found.new), "|\n  one\n    two-new\n")

    def test_templates_are_left_out(self):
        self.assertIsNone(case("a: {{ x }}\nb: 1\n"))


class Commands(unittest.TestCase):
    def test_only_a_text_is_given_to_confq_as_a_text(self):
        for text, has_flag in (("a: one\n", True), ("a: 1\n", False)):
            self.assertEqual("--text" in compare.change_commands(case(text), "2")["confq"][0], has_flag)

    def test_yerba_has_a_star_for_a_key_with_a_dot(self):
        self.assertEqual(compare.selector(("a", 1, "b.c", "d")), "a[1].*.d")
        self.assertEqual(compare.selector(("b.c",)), "*")

    def test_yerba_gets_a_long_text_as_it_stands_in_the_file(self):
        text = case("a: 'one\n\n  two'\n", sort=compare.LONG_TEXT)
        self.assertEqual(compare.change_commands(text, text.new)["yerba"], [["yerba", "set", "--plain", "--", "f.yml", "a", "'one\n\n  two-new'"]])

    def test_fig_gets_a_block_text_in_two_ways(self):
        text = case("a:\n    b: |\n        one\n", sort=compare.BLOCK)
        ways = compare.change_commands(text, text.new)["fig"]
        self.assertEqual([(way[2], way[-1]) for way in ways], [("--raw", "|\n  one-new"), ("--string", "one-new\n")])
        self.assertEqual(compare.in_fig(("a.b", 1, "c")), '["a.b"][1]["c"]')

    def test_stury_chooses_a_document_by_its_content(self):
        text = case("kind: A\nx: 1\n---\nkind: B\nx: 2\n")
        commands = compare.change_commands(text, text.new)
        self.assertEqual(commands["stury"][0][3:5], ["--doc-where", f'.["kind"]? == "{"AB"[text.number]}"'])
        self.assertIsNone(commands["fig"])

    def with_sed(self, text, line, column=1, sort=compare.SHORT):
        """The file after the command, with a yq that only gives the place."""
        found = case(text, sort=sort)
        with tempfile.TemporaryDirectory() as folder:
            pathlib.Path(folder, "f.yml").write_text(text)
            script = f"yq() {{ printf '%s\\n' {line} {column}; }}; " + compare.with_sed(found, found.new)
            subprocess.run(["bash", "-c", script], cwd=folder, check=True)
            return pathlib.Path(folder, "f.yml").read_text()

    def test_sed_changes_the_text_at_its_place(self):
        self.assertEqual(self.with_sed("a: a # a\n", 1, 3), "a: a-new # a\n")
        self.assertEqual(self.with_sed("[x, 'it''s']\n".replace("x, ", ""), 1, 1), "['it''s-new']\n")

    def test_sed_changes_the_last_line_of_a_text(self):
        for text, line, sort in (
            ("a: |\n  }\n  }\nb: 1\n", 3, compare.BLOCK),
            ("a: >\n  x }\n  }\nb: 1\n", "1", compare.BLOCK),
            ("a: 'x }\n\n  }' # }\nb: 1\n", "1", compare.LONG_TEXT),
        ):
            with self.subTest(text):
                before, end, rest = text.rpartition("\n  }")
                self.assertEqual(self.with_sed(text, line, "", sort), before + end + "-new" + rest)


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
    """Small scripts take the place of the programs. Every tool is judged in the same way, confq too."""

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

    def judge(self, script, tool="confq", program=None):
        self.write_program(program or tool, script)
        return {row["task"]: row for row in compare.change_task(self.case) if row["tool"] == tool}

    def test_a_careful_confq(self):
        found = self.judge('sed -i "s/^a: .*/a: $6/" f.yml')
        self.assertEqual(
            {task: (row["result"], row["other lines"]) for task, row in found.items()},
            dict.fromkeys(["change", "same", "again"], ("right", 0)),
        )
        self.assertTrue(found["same"]["same bytes"])

    def test_a_careless_confq(self):
        found = self.judge('printf "a: %s\\nb:\\n  - 1\\n  - 2\\n" "$6" > f.yml')
        self.assertEqual(found["change"]["result"], "right")
        self.assertEqual((found["change"]["other lines"], found["change"]["comments lost"], found["change"]["blank lines lost"]), (3, 1, 1))
        self.assertFalse(found["same"]["same bytes"])
        self.assertEqual(found["again"]["other lines"], 0)

    def test_an_confq_that_changes_something_else(self):
        self.assertEqual(self.judge('sed -i "s/one/$6/; s/2/3/" f.yml')["change"]["result"], "wrong")

    def test_a_program_that_reads_its_input(self):
        found = self.judge("""[[ $4 =~ \\"(one.*)\\"$ ]] && sed "s/^a: .*/a: ${BASH_REMATCH[1]}/" """, "dasel")
        self.assertEqual({task: row["other lines"] for task, row in found.items()}, {"change": 0, "same": 0, "again": 0})
        self.assertTrue(found["change"]["command"].endswith("< f.yml > new.yml && mv new.yml f.yml"))
        self.assertEqual(self.judge("echo half; exit 1", "dasel")["change"]["result"], "refused")

    def test_a_yq_that_drops_blank_lines(self):
        script = """[[ $* == *strenv* ]] && value="$NEW" || value=one
        text=$(sed "s/^a: .*/a: $value/; /^$/d" f.yml); [[ $1 == -i ]] && echo "$text" > f.yml || echo "$text" """
        ways = "yq", "yq, best layout", "yq, then diff and patch", "yq twice, then diff and patch"
        self.write_program("yq", script)
        found = {row["tool"]: row for row in compare.change_task(self.case) if row["task"] == "change" and row["tool"] in ways}
        self.assertEqual([found[way]["result"] for way in ways], ["right"] * 4)
        # diff -B sees the blank line right behind the value as a part of the change
        self.assertEqual([found[way]["other lines"] for way in ways], [1, 1, 1, 0])

    def diff_and_patch(self, before, after):
        """The results of all attempts with this output of yq, and the row that counts."""
        self.write_program("yq", f"[[ $* == *strenv* ]] && value=one-new || value=one; printf '{after}' $value")
        text = case(before, kind="actions")
        rows = {row["tool"]: row for row in compare.change_task(text) if row["task"] == "change"}
        wanted = compare.expected(text.data, compare.one_new_value(0, text.path, text.new, True))
        commands = compare.change_commands(text, text.new)["yq, then diff and patch"]
        rest = [compare.attempt(command, text.data, text.new, wanted, text.own)[0] for command in commands]
        return [(row["result"], row.get("other lines")) for row in rest], rows["yq, then diff and patch"]

    def test_diff_with_w_keeps_the_indentation(self):
        attempts, row = self.diff_and_patch("a: one\nb:\n  - 1\n\n  - 2\n", "a: %s\nb:\n- 1\n- 2\n")
        self.assertEqual(attempts, [("right", 0)] * 4 + [("right", 3)] * 4)
        self.assertEqual((row["result"], row["other lines"]), ("right", 0))
        self.assertIn("| diff -Bw f.yml - |", row["command"])

    def test_diff_without_w_counts_where_w_breaks_the_data(self):
        attempts, row = self.diff_and_patch("a:\n    b: one\n    c: true\n", "a:\n  b: %s\n  c: true\n")
        self.assertEqual(attempts, [("unreadable", None)] * 4 + [("right", 1)] * 4)
        self.assertEqual((row["result"], row["other lines"]), ("right", 1))
        self.assertIn("| diff -B f.yml - |", row["command"])

    def test_the_best_layout_counts(self):
        found = self.judge("""sed -i "s/^a: .*/a: $NEW/" f.yml; [[ $* == *-I4*-c* ]] || sed -i "/^$/d" f.yml""", "yq, best layout", "yq")
        self.assertEqual({task: row["other lines"] for task, row in found.items()}, {"change": 0, "same": 0, "again": 0})
        self.assertTrue(found["same"]["same bytes"])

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

    def test_a_long_text_over_several_lines(self):
        text = case("a: 1\nb: 'one\n\n  two'\nc: 2\n", sort=compare.LONG_TEXT)
        on_one_line = "printf 'a: 1\nb: \"one\\\\ntwo-new\"\nc: 2\n' > f.yml"
        for script, only_the_last_line in (("sed -i 's/two/two-new/' f.yml", True), (on_one_line, False)):
            with self.subTest(script):
                self.write_program("confq", script)
                (row,) = (row for row in compare.examine(text) if row["tool"] == "confq")
                self.assertEqual((row["task"], row["result"], row["other lines"], row["lines of the text"]), ("long", "right", 0, 3))
                self.assertEqual(row["only the last line"], only_the_last_line)

    def test_more_lines_for_the_text_are_no_other_lines(self):
        text = case('a: 1\nb: "one\\ntwo"\nc: 2\n', sort=compare.LONG_TEXT)
        for last, other_lines in (("c: 2", 0), ("c: 2\\n# new", 1)):
            with self.subTest(last):
                self.write_program("yqr", f"printf 'a: 1\\nb: |-\\n  one\\n  two-new\\n{last}\\n' > f.yml")
                (row,) = (row for row in compare.examine(text) if row["tool"] == "yqr")
                self.assertEqual((row["result"], row.get("other lines")), ("right", other_lines))

    def test_the_lines_of_a_text_are_joined(self):
        """What a tool does that joins the lines: a: one two."""
        found = counted("a: one\n  two # c\n", "a: one two # c\n")
        self.assertEqual((found["other lines"], found["same bytes"], found["comments lost"]), (2, False, 0))


    def test_a_block_text(self):
        text = case("a: 1\nb: |\n  one\n  two\n\nc: 2\n", sort=compare.BLOCK)
        for script, result in (
            ("sed -i 's/two/two-new/' f.yml", ("right", 0, True)),
            ("printf 'a: 1\\nb: \"one\\\\ntwo-new\\\\n\"\\n\\nc: 2\\n' > f.yml", ("right", 0, False)),
            ("sed -i 's/two/two-new/; /^$/d' f.yml", ("right", 1, False)),
            ("sed -i 's/two/new/' f.yml", ("wrong", 0, None)),
        ):
            with self.subTest(script):
                self.write_program("confq", script)
                (row,) = (row for row in compare.examine(text) if row["tool"] == "confq")
                self.assertEqual((row["task"], row["result"], row["other lines"], row.get("only the last line")), ("block", *result))

    def test_reading(self):
        for script, result in (
            ("echo one", "right"),
            ("echo '\"one\"'", "right in quotes"),
            ("echo on", "other text"),
            ("echo one; exit 1", "refused"),
        ):
            with self.subTest(script):
                self.write_program("confq", script)
                self.assertEqual({row["tool"]: row["result"] for row in compare.read_task(self.case)}["confq"], result)


class JsonTools(StandIns):
    case = compare.make_case("settings", "a/b", ".vscode/settings.json", b'{\n  // x\n  "a": "one"\n}\n', "a")

    def judge(self, script, tool="confq"):
        self.write_program(tool, script)
        return next(row for row in compare.examine(self.case) if row["tool"] == tool)

    def test_every_tool_is_judged_in_the_same_way(self):
        for tool in compare.json_commands(self.case, "x"):
            to_file = "" if tool in ("jq", "dasel") else " -i"
            place = "" if tool in ("jq", "dasel") else " settings.json"
            with self.subTest(tool):
                careful = self.judge(f"sed{to_file} 's/one/one-new/'{place}", tool)
                self.assertEqual((careful["result"], careful["other lines"], careful["comments lost"]), ("right", 0, 0))
                careless = self.judge(f"sed{to_file} 's/one/one-new/; /x$/d'{place}", tool)
                self.assertEqual((careless["result"], careless["other lines"], careless["comments lost"]), ("right", 1, 1))
                self.assertEqual(self.judge("exit 1", tool)["result"], "refused")

    def test_fig_may_read_it_as_json5(self):
        row = self.judge("[[ $3 == json5 ]] && sed -i 's/one/one-new/' settings.json", "fig")
        self.assertEqual((row["result"], row["other lines"]), ("right", 0))
        self.assertIn("--lang json5", row["command"])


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
                self.assertEqual(self.result("confq", script, compare.back_task(self.compose, "services", compare.SERVICES_TO_PARTS)), result)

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
                self.assertEqual(self.result("confq", script, compare.objects_task(self.objects)), result)

    def test_the_question(self):
        rows = lambda text: (row for row in compare.list_tasks(text) if row["task"] == "question")
        self.assertEqual(self.result("yq", "echo web", rows(self.compose)), ("right", None, 1))
        self.assertEqual(self.result("yq", "echo web; echo db", rows(self.compose)), ("wrong", None, 1))
        self.assertEqual(self.result("yaml-rt", """echo '"/services/web": {}'""", rows(self.compose)), ("right", None, 2))
        self.assertEqual(self.result("confq", "echo services.web", rows(self.compose)), ("right", None, 2))
        self.assertEqual(self.result("yq", "echo a warning >&2; echo web", rows(self.compose)), ("right", None, 1))
        nobody = case("services:\n  a:\n    restart: x\n")
        self.assertEqual(self.result("yq", "echo no >&2; exit 1", rows(nobody)), ("wrong", None, 1))
        self.assertEqual(self.result("yaml-rt", "true", rows(nobody)), ("right", None, 2))

    def test_every_service(self):
        only = '[[ $* == "set f.yml services[*].restart unless-stopped" ]] || exit 1\n'
        careful = "sed -i 's/always/unless-stopped/; s/^    image: a.*/&\\n    restart: unless-stopped/' f.yml"
        for script, result in (
            (careful, ("right", 0, 1)),
            (careful + "; echo '# new' >> f.yml", ("right", 1, 1)),
            ("sed -i 's/always/unless-stopped/' f.yml", ("wrong", 0, 1)),
        ):
            with self.subTest(script):
                rows = (row for row in compare.list_tasks(self.compose) if row["task"] == "every service")
                self.assertEqual(self.result("confq", only + script, rows), result)

    def test_examine_does_all_tasks_of_a_kind(self):
        tasks = lambda case: set(row["task"] for row in compare.examine(case)) - {"change", "same", "again", "read"}
        self.assertEqual(tasks(self.compose), {"services", "question", "every service"})
        self.assertEqual(tasks(self.objects), {"documents", "objects"})


class Times(StandIns):
    def test_time_and_memory(self):
        self.write_program("confq", '[[ $1 == get ]] && exit 1; sleep 0.2; sed -i "s/^a: .*/a: $6/" f.yml')
        self.write_program("edikt", "sed -i 's/one/two/' f.yml")
        rows, written = compare.measure(Tools.case, 3, 20)
        found = {(row["task"], row["tool"]): row for row in rows}
        row = found["change", "confq"]
        self.assertEqual((len(row["seconds"]), len(row["computing"]), len(row["megabytes"])), (3, 3, 1))
        self.assertGreaterEqual(min(row["seconds"]), 0.2)
        self.assertLess(max(row["computing"]), 0.2)
        self.assertTrue(0.5 < row["megabytes"][0] < 50, row["megabytes"])
        self.assertEqual((found["read", "confq"]["result"], found["change", "yqr"]["result"]), ("refused", "refused"))
        self.assertEqual(len(found["bash", "bash alone"]["seconds"]), 3)
        self.assertEqual([compare.check(Tools.case, written[tool]) for tool in ("confq", "edikt")], ["right", "wrong"])

    def test_the_way_that_breaks_large_files_is_not_timed(self):
        commands = compare.change_commands(Tools.case, "one-new")
        self.assertIn("yq -I2 -c ", compare.timed(commands["yq, then diff and patch"]))
        self.assertIn("| diff -B f.yml - |", compare.timed(commands["yq, then diff and patch"]))
        self.assertEqual(compare.timed(commands["yq (Python)"]), commands["yq (Python)"][0])

    def test_dasel_starts_without_bash(self):
        self.write_program("dasel", """ps -o comm= $PPID > parent; sed 's/one/one-new/'""")
        with compare.fresh_folder() as folder:
            pathlib.Path(folder, "f.yml").write_text(Tools.text)
            compare.run(compare.change_commands(Tools.case, "one-new")["dasel"][0], folder)
            self.assertNotIn("bash", pathlib.Path(folder, "parent").read_text())
            self.assertIn("a: one-new", pathlib.Path(folder, "f.yml").read_text())

    def test_a_program_that_only_gives_the_place_is_measured_too(self):
        self.write_program("yq", "printf '2\\n3\\n'; for i in {1..60000}; do :; done")
        rows, written = compare.measure(Tools.case, 1, 20)
        (row,) = (row for row in rows if row["tool"] == "yq for the place, then sed")
        self.assertIn(b"a: one-new", written[row["tool"]])
        (alone,) = (row for row in rows if row["tool"] == "bash alone")
        self.assertGreater(row["computing"][0], alone["computing"][0] + 0.03)

    def test_other_work_is_noticed(self):
        busy = [subprocess.Popen([sys.executable, "-c", "while True: pass"]) for _ in range(2)]
        try:
            self.assertGreater(compare.used_by_others(1), 1)
        finally:
            for process in busy:
                process.kill()
                process.wait()


class Downloads(unittest.TestCase):
    def test_a_cut_download_is_tried_again(self):
        answer = mock.MagicMock()
        answer.__enter__.return_value.read.side_effect = [http.client.IncompleteRead(b"a"), b"all"]
        with mock.patch.object(compare.urllib.request, "urlopen", return_value=answer), mock.patch.object(compare.time, "sleep"):
            self.assertEqual(compare.ask("https://example.com/f.yml"), b"all")

    def test_the_address_that_fails_is_named(self):
        with mock.patch.object(compare.urllib.request, "urlopen", side_effect=OSError("gone")), mock.patch.object(compare.time, "sleep"):
            with self.assertRaises(SystemExit) as stop:
                compare.ask("https://example.com/f.yml")
        self.assertEqual(stop.exception.code, "cannot download https://example.com/f.yml: gone")


class Start(unittest.TestCase):
    """What the script says before it does anything."""

    def test_missing_programs(self):
        with tempfile.TemporaryDirectory() as folder:
            for name in {"bash", *compare.USUAL_PROGRAMS} - {"patch", "csplit"}:
                pathlib.Path(folder, name).symlink_to("/bin/true")
            with mock.patch.multiple(compare, USUAL_PLACES=folder, TIME=f"{folder}/time", install=self.fail):
                with mock.patch.object(sys, "argv", ["compare.py"]), self.assertRaises(SystemExit) as stop:
                    compare.main()
            self.assertEqual(stop.exception.code, f"needs programs that are not installed: {folder}/time, csplit, patch")
        self.assertEqual(compare.missing_programs(), [])

    def test_another_program_in_place_of_a_tool(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(compare, "OUTPUT", pathlib.Path(folder)):
            with mock.patch.object(compare, "TOOLS", {"confq": {"program": "confq"}}), mock.patch.object(compare, "PYTHON_PROGRAMS", {}):
                compare.install({"confq": pathlib.Path("/bin/true")})
            self.assertEqual(pathlib.Path(folder, "programs/confq").readlink(), pathlib.Path("/bin/true"))
        with mock.patch.object(sys, "argv", ["compare.py", "--with", "nobody=/bin/true"]), self.assertRaises(SystemExit) as stop:
            compare.main()
        self.assertEqual(stop.exception.code, "there is no tool with the name nobody")
        with self.assertRaises(SystemExit) as stop:
            compare.write_page({"run": {"versions": {"confq": "another program", "yq": "4"}}})
        self.assertIn("not for the page, because confq is not", stop.exception.code)

    def test_another_python(self):
        script = str(compare.HERE / "compare.py")
        start = "import runpy, sys; sys.version_info = (3, 11, 0); sys.argv = sys.argv[1:]; runpy.run_path(sys.argv[0], run_name='__main__')"
        words = [sys.executable, "-I", "-c", start, script, "--complete"]
        found = subprocess.run(words, capture_output=True, text=True, timeout=20)
        self.assertEqual(found.returncode, 1)
        self.assertIn(f"uv run --no-project --python 3.12 {script} --complete", found.stderr)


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

    def test_null_stays_as_it_is_written(self):
        text = "a: 1\nb: null\nc: ~\nd:\ne: 'null'\n"
        self.assertEqual(self.change(text, ["a"], 2, 2, 0), text.replace("1", "2"))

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

    def cells(self, table):
        return [line[2:-2].split(" | ") for line in table.splitlines()[2:]]

    def test_the_best_tool_comes_first(self):
        rows = [self.row("confq", **{"other lines": 7, "comments lost": 1}), self.row("other"), self.row("confq", result="refused")]
        other, confq = self.cells(compare.change_table(rows))
        self.assertEqual(other, ["other", "1 of 1", "1 of 1", "-", "0 of 1"])
        self.assertEqual(confq, ["confq", "1 of 2", "0 of 2", "-", "1 of 2"])

    def test_files_without_comments_and_blank_lines_do_not_count(self):
        rows = [self.row("x", comments=0), self.row("x", **{"comments moved": 1, "blank lines": 3, "blank lines lost": 1})]
        self.assertEqual(self.cells(compare.change_table(rows)), [["x", "2 of 2", "2 of 2", "1 of 1", "1 of 1"]])

    def test_middle_and_most(self):
        self.assertEqual(compare.middle_and_most([{"other lines": value} for value in [0, 0, 0, 5, 1, 0, 9, 0, 100, 2]]), (0, 9))
        rows = [self.row("x", **{"other lines": 4}), self.row("x", task="again", **{"other lines": 1}), self.row("x", task="again")]
        self.assertEqual(self.cells(compare.lines_table(rows)), [["x", "4", "4", "1 of 2"]])

    def test_texts(self):
        rows = [self.row("x"), self.row("x", task="long", **{"other lines": 2})]
        rows += [self.row("x", task="block", **{"only the last line": value}) for value in (True, False)]
        self.assertEqual(self.cells(compare.text_table(rows)), [["x", "2 of 2", "2 of 2", "1 of 2", "1 of 1", "0 of 1", "0 of 1"]])

    def test_more_about_a_change(self):
        rows = [self.row("x"), self.row("x", documents=2, **{"other lines": 1}), self.row("y"), self.row("y", documents=2, result="cannot")]
        rows += [self.row("x", task="same", **{"same bytes": same}) for same in (True, False)]
        rows += [self.row("x", task="read", result=result) for result in ("right", "right in quotes", "other text", "refused", "cannot")]
        x, y = self.cells(compare.more_table(rows))
        self.assertEqual(x, ["x", "0 of 1", "1 of 2", "1 of 4, 1 more in quotes"])
        self.assertEqual(y, ["y", "cannot choose one", "0 of 0", "-"])

    def test_tasks(self):
        rows = [self.row("confq", task="every service", programs=9), self.row("a", task="every service", programs=1)]
        rows += [self.row("b", task="every service", programs=number, **{"other lines": 3}) for number in (2, 3)]
        rows += [self.row("confq", task="question", result="cannot"), self.row("a", task="question", programs=1)]
        name, question = compare.TASKS["every service"], compare.TASKS["question"]
        self.assertEqual(
            self.cells(compare.task_table(rows)),
            [
                [question, "a", "1 of 1", "-", "1"],
                ["", "confq", "no command for it", "-", "-"],
                [name, "b", "2 of 2", "0 of 2", "2 to 3"],
                ["", "a", "1 of 1", "1 of 1", "1"],
                ["", "confq", "1 of 1", "1 of 1", "9"],
            ],
        )

    def speed(self, tool, seconds, megabytes, **more):
        found = {"file": "x", "lines": 1234, "task": "change", "tool": tool, "seconds": seconds, "computing": seconds}
        return {**found, "megabytes": [megabytes], **more}

    def test_times(self):
        rows = [self.speed("confq", [0.02, 0.01, 0.09], 2), self.speed("a", [0.01], 3), self.speed("b", [1.5], 1, check="wrong")]
        rows += [self.speed("c", [], 0, result="over 9 s"), self.speed("bash alone", [0.005], 1, task="bash")]
        times, line, used = compare.speed_tables(rows, quiet=True, is_complete=True)
        self.assertEqual(
            self.cells(times),
            [["a", "10 ms (one run)"], ["confq", "20 ms (10 ms to 90 ms)"], ["b", "1.5 s (one run), wrong"], ["c", "over 9 s"]],
        )
        self.assertIn("1,234 lines", times)
        self.assertIn("5.0 ms", line)
        self.assertEqual(self.cells(used)[1], ["confq", "20 ms, 2.0 MB"])

    def test_a_busy_computer_gives_no_times(self):
        rows = [self.speed("confq", [0.02], 2), self.speed("a", [0.03], 1), self.speed("bash alone", [0.005], 1, task="bash")]
        text = "\n".join(compare.speed_tables(rows, quiet=False, is_complete=False))
        self.assertNotRegex(text, r"\d m?s\b")
        self.assertEqual(self.cells(text.partition("\n\n")[2]), [["a", "1.0 MB"], ["confq", "2.0 MB"]])
        self.assertIn("The complete run has them.", text)
        self.assertNotIn("complete run", "\n".join(compare.speed_tables(rows, quiet=False, is_complete=True)))

    def test_right_for_one_kind_of_reader(self):
        rows = [self.row("x"), self.row("x", result="right for YAML 1.2")]
        self.assertEqual(compare.right_cell(rows), "1 of 2, 1 more for YAML 1.2 only")

    def test_the_page_needs_its_marks(self):
        results = {
            "run": {
                **{"mode": "quick", "files": 1, "all files": 2, "date": "today", "machine": "a computer"},
                **{"left out": ["y"], "processors used by others": [0.1, 5]},
            },
            "rows": [
                self.row("confq"),
                *(self.row("confq", file=name, task="long", **{"lines of the text": size}) for name, size in (("x", 1), ("y", 3))),
            ],
            "speed": [self.speed("confq", [0.02], 2), self.speed("bash alone", [0.005], 1, task="bash")],
        }
        with tempfile.TemporaryDirectory() as folder:
            page = pathlib.Path(folder, "page.md")
            page.write_text("no marks\n")
            self.assertRaises(SystemExit, compare.write_page, results, page)
            page.write_text(
                "first\n" + "".join(f"{compare.start_mark(name)}{compare.END_MARK}\n" for name in ("change", "texts", "more")) + "last\n"
            )
            compare.write_page(results, page)
            once = page.read_text()
            compare.write_page(results, page)
            self.assertIn("| confq | 1 of 1 |", once)
            self.assertIn("1 of the 2 files is left out, because it is a template or has no value that fits.", once)
            self.assertIn("0 files with a block text and 2 with a long text, each with one document. 1 of the long texts", once)
            self.assertNotIn("20 ms", once)
            # a page with a table for JSON keeps it if the numbers come from a run without one
            page.write_text(f"{once}{compare.start_mark('json')}soon\n{compare.END_MARK}\n")
            compare.write_page(results, page)
            self.assertIn("\nsoon\n", page.read_text())
            results["rows"].append(self.row("fig", task="json", kind="settings", command="fig set"))
            compare.write_page(results, page)
            self.assertIn("| fig | 1 of 1 | 1 of 1 | - | 0 of 1 |", page.read_text())
            self.assertIn("1 files with comments: 0 `tsconfig.json` and 1 `.vscode/settings.json`.", page.read_text())
            self.assertNotIn("soon", page.read_text())
            page.write_text(once)
            results["run"]["processors used by others"] = [0.1, 0.2]
            self.assertIn("20 ms", compare.blocks(results)["more"])
            self.assertTrue(once.startswith("first\n") and once.endswith("last\n"))
            self.assertEqual(once, page.read_text())


class Lists(unittest.TestCase):
    def test_every_file_has_a_checksum(self):
        for source in json.loads((compare.HERE / "files.json").read_text())["repositories"]:
            self.assertRegex(source["commit"], "^[0-9a-f]{40}$")
            for checksum in source["files"].values():
                self.assertRegex(checksum, "^[0-9a-f]{40}$")

    def test_every_tool_has_a_version_and_a_checksum(self):
        for name, tool in compare.TOOLS.items():
            self.assertRegex(tool["sha256"], "^[0-9a-f]{64}$")
            self.assertTrue(tool["version"] in tool["address"] or name == "yq-keep", name)


if __name__ == "__main__":
    unittest.main()
