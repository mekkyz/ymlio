"""Checks how licences.py is called. Usage: python3 packaging/test_licences.py"""

import pathlib
import subprocess
import sys
import tempfile
import unittest

SCRIPT = pathlib.Path(__file__).resolve().parent / "licences.py"


class Call(unittest.TestCase):
    def test_a_wrong_call_prints_the_usage_and_writes_nothing(self):
        for words in [[], ["--help"], ["-h"], ["--chek", "a", "b"], ["--check"], ["--check", "a"], ["a", "b"], ["a", "--check"]]:
            with self.subTest(words), tempfile.TemporaryDirectory() as folder:
                ran = subprocess.run([sys.executable, SCRIPT, *words], cwd=folder, capture_output=True, text=True, check=False)
                self.assertEqual((ran.returncode, ran.stdout), (2, ""))
                self.assertIn("Usage: licences.py OUTPUT_FILE", ran.stderr)
                self.assertNotIn("Traceback", ran.stderr)
                self.assertEqual(list(pathlib.Path(folder).iterdir()), [])


if __name__ == "__main__":
    unittest.main()
