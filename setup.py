"""Only for pre-commit: installs the finished program of the same version from PyPI, so nothing is compiled."""

import pathlib
import re

from setuptools import setup

text = (pathlib.Path(__file__).parent / "Cargo.toml").read_text(encoding="utf-8")
version = re.search(r'^version = "(.+)"$', text, re.MULTILINE)[1]

setup(name="ymlio-hook", version=version, packages=[], py_modules=[], install_requires=[f"ymlio=={version}"])
