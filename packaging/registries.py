#!/usr/bin/env python3
"""Puts the finished programs of a release into packages for npm and PyPI.

Usage: registries.py VERSION FOLDER_WITH_ARCHIVES OUTPUT_FOLDER
Nothing is compiled here: every package holds the same bytes as the archive of the release.
"""

import base64
import hashlib
import json
import os
import pathlib
import re
import sys
import tarfile
import zipfile

NAME = "ymlio"
DESCRIPTION = "Takes big YAML files apart and puts them together again without changing anything you did not touch"
REPOSITORY = "https://github.com/mekkyz/ymlio"
ROOT = pathlib.Path(__file__).resolve().parent.parent

# Name in the archive: (system and processor for npm, tags for PyPI). The Linux program needs no
# library, so one wheel serves distributions with glibc and with musl.
TARGETS = {
    "linux-x86_64": ("linux", "x64", "manylinux_2_17_x86_64.manylinux2014_x86_64.musllinux_1_1_x86_64"),
    "linux-aarch64": ("linux", "arm64", "manylinux_2_17_aarch64.manylinux2014_aarch64.musllinux_1_1_aarch64"),
    "darwin-x86_64": ("darwin", "x64", "macosx_11_0_x86_64"),
    "darwin-aarch64": ("darwin", "arm64", "macosx_11_0_arm64"),
    "windows-x86_64": ("win32", "x64", "win_amd64"),
    "windows-aarch64": ("win32", "arm64", "win_arm64"),
}


def program(folder, version, target):
    """The name and the bytes of the program in the archive of one target."""
    base = f"{NAME}-{version}-{target}"
    if "windows" in target:
        with zipfile.ZipFile(folder / f"{base}.zip") as archive:
            return f"{NAME}.exe", archive.read(f"{base}/{NAME}.exe")
    with tarfile.open(folder / f"{base}.tar.gz") as archive:
        return NAME, archive.extractfile(f"{base}/{NAME}").read()


def readme(version):
    """The README with whole addresses, because the pages of npm and PyPI do not know the folder around it."""
    text = (ROOT / "README.md").read_text(encoding="utf-8")
    place = f"github.com/mekkyz/{NAME}/blob/v{version}"
    raw = f"raw.githubusercontent.com/mekkyz/{NAME}/v{version}"
    text = re.sub(r"(!\[[^]]*\]\()(?!https?:|#)", rf"\g<1>https://{raw}/", text)
    text = re.sub(r"((?<!!)\[[^]]*\]\()(?!https?:|#)", rf"\g<1>https://{place}/", text)
    return text.encode()


def write(path, data, mode=0o644):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data if isinstance(data, bytes) else data.encode())
    path.chmod(mode)


def npm_package(folder, version, description, files, **fields):
    data = {
        "name": folder.name if folder.name == NAME else f"@{NAME}/{folder.name}",
        "version": version,
        "description": description,
        "license": "MIT",
        "repository": {"type": "git", "url": f"git+{REPOSITORY}.git"},
        "publishConfig": {"access": "public"},
        "files": files,
        **fields,
    }
    write(folder / "package.json", json.dumps(data, indent=2) + "\n")
    write(folder / "LICENSE", (ROOT / "LICENSE").read_bytes())


def npm(version, programs, output):
    for target, (binary, data) in programs.items():
        system, processor, _ = TARGETS[target]
        folder = output / f"{system}-{processor}"
        npm_package(folder, version, f"The program {NAME} for {system} {processor}", [binary], os=[system], cpu=[processor])
        write(folder / binary, data, 0o755)
    main = output / NAME
    names = [f"@{NAME}/{system}-{processor}" for system, processor, _ in TARGETS.values()]
    npm_package(
        main,
        version,
        DESCRIPTION,
        ["bin"],
        bin={NAME: f"bin/{NAME}.js"},
        engines={"node": ">=18"},
        keywords=["yaml", "split", "combine", "merge", "lint", "cli"],
        optionalDependencies=dict.fromkeys(names, version),
    )
    write(main / "bin" / f"{NAME}.js", (ROOT / "packaging" / "npm" / f"{NAME}.js").read_bytes(), 0o755)
    write(main / "README.md", readme(version))


def wheel(version, target, binary, data, output):
    tags = TARGETS[target][2]
    info = f"{NAME}-{version}.dist-info"
    wheel_tags = "".join(f"Tag: py3-none-{tag}\n" for tag in tags.split("."))
    metadata = (
        f"Metadata-Version: 2.4\nName: {NAME}\nVersion: {version}\nSummary: {DESCRIPTION}\n"
        "License-Expression: MIT\nLicense-File: LICENSE\nRequires-Python: >=3.8\n"
        f"Project-URL: Source, {REPOSITORY}\nDescription-Content-Type: text/markdown\n\n"
    )
    files = [
        (f"{NAME}-{version}.data/scripts/{binary}", data, 0o755),
        (f"{info}/METADATA", metadata.encode() + readme(version), 0o644),
        (f"{info}/WHEEL", f"Wheel-Version: 1.0\nGenerator: {NAME}\nRoot-Is-Purelib: false\n{wheel_tags}".encode(), 0o644),
        (f"{info}/licenses/LICENSE", (ROOT / "LICENSE").read_bytes(), 0o644),
    ]
    record = ""
    for path, content, _ in files:
        digest = base64.urlsafe_b64encode(hashlib.sha256(content).digest()).rstrip(b"=").decode()
        record += f"{path},sha256={digest},{len(content)}\n"
    files.append((f"{info}/RECORD", f"{record}{info}/RECORD,,\n".encode(), 0o644))
    output.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(output / f"{NAME}-{version}-py3-none-{tags}.whl", "w", zipfile.ZIP_DEFLATED) as archive:
        for path, content, mode in files:
            entry = zipfile.ZipInfo(path, (1980, 1, 1, 0, 0, 0))
            entry.create_system = 3
            entry.compress_type = zipfile.ZIP_DEFLATED
            entry.external_attr = (0o100000 | mode) << 16
            archive.writestr(entry, content)


def main():
    version, folder, output = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
    if not re.fullmatch(r"\d+\.\d+\.\d+", version):
        sys.exit(f"{version} is not a version such as 1.2.3")
    if output.exists() and any(output.iterdir()):
        sys.exit(f"{output} is not empty")
    programs = {target: program(folder, version, target) for target in TARGETS}
    npm(version, programs, output / "npm")
    for target, (binary, data) in programs.items():
        wheel(version, target, binary, data, output / "pypi")


if __name__ == "__main__":
    os.umask(0o022)
    main()
