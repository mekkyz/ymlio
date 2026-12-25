"""Checks the judgement about merges with small files where the answer is known. Usage: python3 comparison/test_merge.py"""

import pathlib
import subprocess
import sys
import tempfile
import unittest
from unittest import mock

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import merge


def judged(base, ours, theirs, result, is_json=False):
    return merge.judge(*(text.encode() for text in (base, ours, theirs, result)), is_json)


class Case(unittest.TestCase):
    def right(self, *texts, **more):
        found = judged(*texts, **more)
        self.assertEqual(found["verdict"], "right", found)
        return found

    def wrong(self, reason, *texts, **more):
        found = judged(*texts, **more)
        self.assertEqual((found["verdict"], found["reason"]), ("wrong", reason), found)
        return found


LOST, NEW = "a change is lost", "something that nobody wrote"


class Maps(Case):
    base = "web:\n  image: nginx:1.27\n  replicas: 1\n"
    ours = base.replace("replicas: 1", "replicas: 3")
    theirs = base.replace("1.27", "1.29")

    def test_both_changes(self):
        self.right(self.base, self.ours, self.theirs, self.ours.replace("1.27", "1.29"))

    def test_the_change_of_one_side_is_lost(self):
        self.assertEqual(self.wrong(LOST, self.base, self.ours, self.theirs, self.ours)["lost"], ["web.image"])
        self.wrong(LOST, self.base, self.ours, self.theirs, self.theirs)

    def test_both_sides_changed_the_same_value(self):
        other = self.base.replace("1.27", "1.28")
        self.wrong(LOST, self.base, self.theirs, other, self.theirs)
        self.right(self.base, self.theirs, self.theirs, self.theirs)

    def test_an_entry_that_one_side_took_out(self):
        without = "web:\n  image: nginx:1.27\n"
        self.right(self.base, without, self.theirs, without.replace("1.27", "1.29"))
        self.wrong(LOST, self.base, without, self.theirs, self.theirs)

    def test_an_entry_that_one_side_took_out_and_the_other_one_changed(self):
        without = "web:\n  image: nginx:1.27\n"
        self.wrong(LOST, self.base, without, self.ours, self.ours)
        self.wrong(LOST, self.base, without, self.ours, without)

    def test_the_order_of_the_keys_does_not_count(self):
        self.right(self.base, self.ours, self.theirs, "web:\n  replicas: 3\n  image: nginx:1.29\n")

    def test_a_key_that_is_there_twice(self):
        self.wrong("a key is there twice", self.base, self.ours, self.ours, self.ours + "  replicas: 3\n")

    def test_a_key_that_was_there_twice(self):
        texts = [text + "web: {}\n" for text in (self.base, self.ours, self.theirs)]
        self.right(*texts, texts[1].replace("1.27", "1.29"))
        self.assertEqual(judged(*texts, texts[1])["reason"], "a key was there twice before")

    def test_a_file_that_cannot_be_read(self):
        self.wrong("cannot be read", self.base, self.ours, self.theirs, "web: [\n")
        self.assertEqual(judged("web: [\n", self.ours, self.theirs, self.ours)["verdict"], "not judged")

    def test_both_sides_added_the_file(self):
        self.right("", "a: 1\n", "b: 1\n", "a: 1\nb: 1\n")
        self.wrong(LOST, "", "a: 1\n", "b: 1\n", "a: 1\n")


class NewNames(Case):
    base = "old:\n  image: nginx\n  replicas: 1\n  port: 80\nother: 1\n"
    renamed = base.replace("old:", "new:")
    changed = base.replace("80", "81")

    def test_the_change_goes_to_the_new_name(self):
        self.right(self.base, self.renamed, self.changed, self.renamed.replace("80", "81"))
        self.wrong(LOST, self.base, self.renamed, self.changed, self.renamed)

    def test_both_sides_chose_the_same_new_name(self):
        base = "alias:\n  dev-master: 1.12-dev\n"
        theirs = "alias:\n  dev-main: 1.12-dev\n"
        ours = "alias:\n  dev-main: 1.13-dev\n"
        self.right(base, ours, theirs, ours)
        self.wrong(LOST, base, ours, theirs, theirs)

    def test_a_new_entry_that_looks_like_many_others(self):
        def entry(name):
            return f"{name}:\n  type: hub\n  flow: true\n  class: cloud\n  text: {name}\n"

        base = entry("a") + entry("b") + entry("c")
        ours, theirs = entry("a") + entry("b") + entry("c") + entry("d"), entry("a") + entry("c")
        self.right(base, ours, theirs, entry("a") + entry("c") + entry("d"))

    def test_a_renamed_entry_that_looks_like_the_others(self):
        def job(number, image="v1"):
            return f"- name: k{number}\n  image: {image}\n  make: e2e\n  runner: sh\n  version: {number}\n"

        base, ours = job(20) + job(21), job(20, "v2") + job(21, "v2")
        self.right(base, ours, job(21) + job(22), job(21, "v2") + job(22, "v2"))
        self.wrong(LOST, base, ours, job(21) + job(22), job(21) + job(22))

    def test_both_sides_chose_the_same_new_name_and_changed_much(self):
        base = "old:\n  uses: v6\n  a: 1\n  b: 1\n"
        theirs = "new:\n  uses: v6\n  c: 1\n  d: 1\n"
        self.right(base, theirs.replace("v6", "v7"), theirs, theirs.replace("v6", "v7"))

    def test_the_other_side_has_both_names(self):
        both = self.base + self.renamed.replace("other: 1\n", "")
        self.right(self.base, both, self.renamed, self.renamed)
        self.wrong(LOST, self.base, both, self.renamed, both)

    def test_a_step_that_moved_to_another_job(self):
        base = "a:\n  steps:\n  - name: x\n    uses: v1\nb:\n  steps:\n  - name: y\n    uses: v1\n"
        ours = "a:\n  steps:\n  - name: x\n    uses: v1\n  - name: y\n    uses: v1\n"
        theirs = base.replace("name: y\n    uses: v1", "name: y\n    uses: v2")
        followed = ours.replace("name: y\n    uses: v1", "name: y\n    uses: v2")
        self.assertEqual(judged(base, ours, theirs, followed)["verdict"], "not judged")
        self.wrong(LOST, base, ours, theirs, ours)

    def test_a_change_at_another_entry(self):
        base = "a:\n  title: x\nb: 1\n"
        found = judged(base, base.replace("x", "z"), base.replace("a:", "c:"), "c:\n  title: z\nb: 1\n")
        self.assertEqual(found["verdict"], "not judged", found)


class Lists(Case):
    base = "- name: a\n  run: one\n- name: b\n  run: two\n"

    def test_items_with_a_name(self):
        ours, theirs = self.base.replace("one", "1"), self.base.replace("two", "2")
        self.right(self.base, ours, theirs, ours.replace("two", "2"))
        self.wrong(LOST, self.base, ours, theirs, ours)

    def test_an_item_without_a_name_that_both_sides_changed(self):
        base = "- a: 1\n  b: 1\n  c: 1\n- d: 1\n"
        ours, theirs = base.replace("a: 1", "a: 2"), base.replace("c: 1", "c: 2")
        self.right(base, ours, theirs, ours.replace("c: 1", "c: 2"))
        self.wrong(LOST, base, ours, theirs, ours)
        self.wrong(NEW, base, ours, theirs, ours.replace("c: 1", "c: 3"))

    def test_both_sides_added_the_same_item_and_one_has_more_in_it(self):
        one, two = "- match: a\n  host: c\n  port: 1\n", "- match: a\n  host: c\n  port: 1\n  socket: true\n"
        self.right("", one, two, two)
        self.wrong(LOST, "", one, two, one)
        self.wrong(LOST, "", "- a: 1\n", "- b: 1\n", "- a: 1\n")

    def test_a_side_with_all_changes_in_a_long_list(self):
        base = "".join(f"- text: {number}\n  then: x\n  test: {{}}\n" for number in range(60))
        theirs = base[: -len("{}\n")] + "{a: b}\n"
        ours = theirs.replace("then: x", "then: {type: y, z: 1}")
        self.right(base, ours, theirs, ours)

    def test_an_item_that_nobody_wrote(self):
        base = "- {from: 1, to: 3}\n- {from: 3, to: 4}\n"
        both = "- {from: 1, to: 2}\n- {from: 2, to: 3}\n- {from: 3, to: 4}\n"
        self.right(base, both, both, both)
        self.wrong(NEW, base, both, both, "- {from: 1, to: 2}\n- {from: 2, to: 2}\n- {from: 2, to: 3}\n- {from: 3, to: 4}\n")

    def test_an_item_that_is_there_twice(self):
        base = "- b\n"
        self.wrong(NEW, base, "- a\n- b\n", "- b\n- a\n", "- a\n- b\n- a\n")

    def test_new_items_that_share_a_value(self):
        base = "- b: 1\n"
        self.right(base, "- a: 1\n  c: x\n" + base, base + "- d: 1\n  c: x\n", "- a: 1\n  c: x\n" + base + "- d: 1\n  c: x\n")

    def test_another_order(self):
        self.wrong("an order that nobody wrote", "- a\n- b\n- c\n", "- a\n- b\n- c\n- d\n", "- a\n- b\n- c\n", "- d\n- c\n- b\n- a\n")

    def test_documents(self):
        base = "kind: Service\nmetadata: {name: a}\nport: 1\n---\nkind: Service\nmetadata: {name: b}\nport: 1\n"
        ours, theirs = base.replace("port: 1\n---", "port: 2\n---"), base[:-2] + "3\n"
        self.right(base, ours, theirs, ours[:-2] + "3\n")
        self.wrong(LOST, base, ours, theirs, ours)


class Texts(Case):
    base = "run: |\n  npm ci\n  npm test\n"

    def test_both_sides_changed_other_lines_of_a_script(self):
        ours, theirs = self.base.replace("npm ci", "npm install"), self.base.replace("npm test", "npm run check")
        self.right(self.base, ours, theirs, ours.replace("npm test", "npm run check"))
        self.wrong(LOST, self.base, ours, theirs, ours)

    def test_one_side_has_the_change_of_the_other_one_and_more(self):
        ours, theirs = "run: |\n  set -e\n  npm install\n  npm run lint\n  npm test\n", self.base.replace("npm ci", "npm install")
        self.right(self.base, ours, theirs, ours)
        self.wrong(LOST, self.base, ours, theirs, theirs)

    def test_both_sides_changed_the_same_line(self):
        self.wrong(LOST, self.base, self.base.replace("ci", "ci -s"), self.base.replace("ci", "install"), self.base.replace("ci", "ci -s"))

    def test_words(self):
        self.assertEqual(merge.join(list("abc"), list("xbc"), list("aby")), list("xby"))
        self.assertIsNone(merge.join(list("abc"), list("xbc"), list("ybc")))
        self.assertEqual(merge.join(list("abc"), list("abc"), list("a")), list("a"))

    def test_an_alias_is_no_copy(self):
        base = "a: &a\n  b: 1\n  c: 1\n"
        self.right(base, base.replace("b: 1", "b: 2"), base + "d: *a\n", base.replace("b: 1", "b: 2") + "d: *a\n")


class Comments(Case):
    base = "a: 1 # one\n\nb: 1\nc: 1\n"

    def test_a_lost_comment(self):
        ours, theirs = self.base.replace("c: 1", "c: 2"), self.base.replace("b: 1", "b: 2 # new")
        found = self.right(self.base, ours, theirs, "a: 1 # one\n\nb: 2 # new\nc: 2\n")
        self.assertFalse(found["comments"] or found["blank lines"])
        found = self.right(self.base, ours, theirs, "a: 1\nb: 2 # new\nc: 2\n")
        self.assertTrue(found["comments"] and found["blank lines"])

    def test_no_comment(self):
        self.assertEqual(merge.comments_of("a: 'x # y' # z\nb: x#y\nc: |\n  # w\n", False), ["# z"])

    def test_comments_in_json(self):
        self.assertEqual(merge.comments_of('{"a": "// x"} // y', True), ["// y"])


class Json(Case):
    base = '{\n  "a": 1,\n  "b": [1, 2]\n}\n'

    def test_both_changes(self):
        ours, theirs = self.base.replace('"a": 1', '"a": 2'), self.base.replace("2]", "2, 3]")
        self.right(self.base, ours, theirs, ours.replace("2]", "2, 3]"), is_json=True)
        self.wrong(LOST, self.base, ours, theirs, ours, is_json=True)
        self.wrong("cannot be read", self.base, ours, theirs, ours[:-2], is_json=True)


class Run(unittest.TestCase):
    def test_the_tables(self):
        merges = [{"file": "a/b/c.yml", "commit": "1"}, {"file": "a/b/package-lock.json", "commit": "2"}]
        rows = [one | {"tool": tool, "state": "conflict", "seconds": 0.01} for one in merges for tool in merge.TOOLS]
        rows[2] |= {"state": "solved", "verdict": "wrong", "comments": True}
        rows[4] |= {"state": "solved", "verdict": "right", "comments": False}
        about = {"date": "2026-12-25", "machine": "a computer", "versions": {"git": "git version 2.52.1"}}
        found = merge.blocks({"run": about, "rows": rows})
        self.assertIn("| 1 YAML files with a conflict | git alone | confq | Mergiraf |", found["yaml"])
        self.assertIn("nobody wrote | 0 | 0 | 1 |", found["yaml"])
        self.assertIn("nothing is lost | 0 | 1 | 0 |", found["json"])
        self.assertIn("1 of the JSON files are lock files", found["about"])

    def test_the_versions_come_out_of_git(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch.object(merge, "OUTPUT", pathlib.Path(folder)):
            place = pathlib.Path(folder) / "repositories/a_b"
            subprocess.run(["git", "init", "-q", "--bare", place], check=True)
            write = ["git", "-C", place, "hash-object", "-w", "--stdin"]
            one, two = (subprocess.run(write, input=text, capture_output=True, check=True).stdout.decode().strip() for text in (b"a: 1\n", b""))
            found = list(merge.load("a/b", [{"path": "c.yml", "commit": "1", "base": "", "ours": one, "theirs": two}]))
        self.assertEqual(found, [{"file": "a/b/c.yml", "commit": "1", "base": b"", "ours": b"a: 1\n", "theirs": b""}])

    def test_the_list(self):
        for repository, merges in merge.LIST["repositories"].items():
            with self.subTest(repository):
                self.assertEqual(len({tuple(one[side] for side in merge.SIDES) for one in merges}), len(merges))
                self.assertTrue(all(len(one[side]) == 40 for one in merges for side in ("commit", "ours", "theirs")))


if __name__ == "__main__":
    unittest.main()
