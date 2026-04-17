#!/usr/bin/env python3
"""Writes the crate ymlio, which installs confq with both commands. Usage: crate.py VERSION OUTPUT_FOLDER"""

import pathlib
import shutil
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent.parent
MANIFEST = """\
[package]
name = "ymlio"
description = "The new name is confq, and this crate installs it with both commands"
version = "{version}"
edition = "2024"
rust-version = "{rust}"
license = "MIT AND Apache-2.0"
homepage = "https://confq.dev"
repository = "https://github.com/mekkyz/confq"
readme = "README.md"
default-run = "ymlio"

[dependencies]
confq = "={version}"

[package.metadata.binstall]
pkg-url = "{ repo }/releases/download/v{ version }/confq-{ version }-{ target-family }-{ target-arch }{ archive-suffix }"
bin-dir = "confq-{ version }-{ target-family }-{ target-arch }/{ bin }{ binary-ext }"
"""
MAIN = """\
//! Starts confq, which looks at the name that was typed.

fn main() -> std::process::ExitCode {
    confq::run()
}
"""


def main():
    version, folder = sys.argv[1], pathlib.Path(sys.argv[2])
    settings = (ROOT / "Cargo.toml").read_text()
    rust = settings.split('rust-version = "')[1].split('"')[0]
    (folder / "src" / "bin").mkdir(parents=True)
    (folder / "Cargo.toml").write_text(MANIFEST.replace("{version}", version).replace("{rust}", rust))
    for name in ("confq", "ymlio"):
        (folder / "src" / "bin" / f"{name}.rs").write_text(MAIN)
    for name in ("README.md", "LICENSE"):
        shutil.copy(ROOT / name, folder / name)


if __name__ == "__main__":
    main()
