#!/usr/bin/env python3
"""Packs the finished programs for npm and PyPI. Usage: registries.py VERSION FOLDER_WITH_ARCHIVES OUTPUT_FOLDER"""

import base64
import hashlib
import json
import os
import pathlib
import re
import subprocess
import sys
import tarfile
import tempfile
import zipfile

NAME = "confq"
OLD_NAME = "ymlio"  # before version 1.4
PYPI_NAME = "confq-cli"  # PyPI does not allow confq
DESCRIPTION = "Change YAML, JSON and TOML files without touching anything else in them"
HOMEPAGE = "https://confq.dev"
REPOSITORY = "https://github.com/mekkyz/confq"
ROOT = pathlib.Path(__file__).resolve().parent.parent
# The schemas and the crates inside the program have their own licences.
LICENSE = "MIT AND Apache-2.0"
LICENSE_FILES = {
    "LICENSE": ROOT / "LICENSE",
    "schemas/LICENSE": ROOT / "crates" / NAME / "schemas" / "LICENSE",
    "schemas/NOTICE": ROOT / "crates" / NAME / "schemas" / "NOTICE",
    # written by licences.py before the programs are built
    "THIRD-PARTY-LICENSES": ROOT / "out" / "THIRD-PARTY-LICENSES",
}

# System and processor for npm, tags for PyPI. The Linux programs are static, so one wheel fits glibc and musl.
TARGETS = {
    "linux-x86_64": ("linux", "x64", "manylinux_2_17_x86_64.manylinux2014_x86_64.musllinux_1_1_x86_64"),
    "linux-aarch64": ("linux", "arm64", "manylinux_2_17_aarch64.manylinux2014_aarch64.musllinux_1_1_aarch64"),
    "darwin-x86_64": ("darwin", "x64", "macosx_11_0_x86_64"),
    "darwin-aarch64": ("darwin", "arm64", "macosx_11_0_arm64"),
    "windows-x86_64": ("win32", "x64", "win_amd64"),
    "windows-aarch64": ("win32", "arm64", "win_arm64"),
}


def program(folder, version, target):
    """The file name and the bytes of the program for one target."""
    base = f"{NAME}-{version}-{target}"
    if "windows" in target:
        with zipfile.ZipFile(folder / f"{base}.zip") as archive:
            return f"{NAME}.exe", archive.read(f"{base}/{NAME}.exe")
    with tarfile.open(folder / f"{base}.tar.gz") as archive:
        return NAME, archive.extractfile(f"{base}/{NAME}").read()


def write(path, data, mode=0o644):
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_bytes(data if isinstance(data, bytes) else data.encode())
    path.chmod(mode)


def npm_package(folder, version, description, files, **fields):
    data = {
        "name": f"@{NAME}/{folder.name}",
        "version": version,
        "description": description,
        "license": "MIT",
        "homepage": HOMEPAGE,
        "repository": {"type": "git", "url": f"git+{REPOSITORY}.git"},
        "publishConfig": {"access": "public"},
        "files": files,
        **fields,
    }
    write(folder / "package.json", json.dumps(data, indent=2) + "\n")
    write(folder / "LICENSE", (ROOT / "LICENSE").read_bytes())


def compile_module(output):
    """Makes the scripts and the types for npm out of TypeScript."""
    source = ROOT / "packaging" / "npm"
    compiler = source / "node_modules" / "typescript" / "bin" / "tsc"
    if not compiler.exists():
        sys.exit("TypeScript is missing. Run this first: npm ci --prefix packaging/npm --ignore-scripts")
    subprocess.run(["node", str(compiler), "--project", str(source), "--outDir", str(output)], check=True, stdout=sys.stderr)
    # The compiler writes two lines too many. With the first one, webpack looks for a default that is not there. With the
    # second one, nothing that a test puts in the place of a Config fits.
    for name, line in (("index.js", 'Object.defineProperty(exports, "__esModule", { value: true });\n'), ("index.d.ts", "    #private;\n")):
        before, after = (output / name).read_bytes().split(line.encode())
        write(output / name, before + after)


def npm(version, programs, output):
    for target, (binary, data) in programs.items():
        system, processor, _ = TARGETS[target]
        folder = output / f"{system}-{processor}"
        about = f"The program {NAME} for {system} {processor}"
        npm_package(folder, version, about, [binary, "schemas", "THIRD-PARTY-LICENSES"], license=LICENSE, os=[system], cpu=[processor])
        write(folder / binary, data, 0o755)
        for path, source in LICENSE_FILES.items():
            write(folder / path, source.read_bytes())
    main = output / "cli"
    names = [f"@{NAME}/{system}-{processor}" for system, processor, _ in TARGETS.values()]
    files = ["bin/confq.js", "index.d.ts", "index.js", "program.js"]
    npm_package(
        main,
        version,
        DESCRIPTION,
        files,
        main="index.js",
        types="index.d.ts",
        # only these can be loaded, so that a later version can move the other files and add more names
        exports={
            ".": {"types": "./index.d.ts", "default": "./index.js"},
            f"./bin/{NAME}.js": f"./bin/{NAME}.js",
            "./package.json": "./package.json",
        },
        # npx only starts a package with two commands if both are the same file
        bin=dict.fromkeys((NAME, OLD_NAME), f"bin/{NAME}.js"),
        engines={"node": ">=18"},
        keywords=["yaml", "json", "toml", "config", "lint", "cli"],
        optionalDependencies=dict.fromkeys(names, version),
    )
    with tempfile.TemporaryDirectory() as folder:
        source = pathlib.Path(folder)
        compile_module(source)
        for name in files:
            write(main / name, (source / name).read_bytes(), 0o755 if name.startswith("bin") else 0o644)
    write(main / "README.md", (ROOT / "README.md").read_bytes())
    old = output / "old-cli"
    npm_package(
        old,
        version,
        f"The new name is @{NAME}/cli, which this package installs",
        ["bin"],
        name=f"@{OLD_NAME}/cli",
        bin=dict.fromkeys((OLD_NAME, NAME), f"bin/{OLD_NAME}.js"),
        engines={"node": ">=18"},
        dependencies={f"@{NAME}/cli": version},
    )
    write(old / "bin" / f"{OLD_NAME}.js", f'#!/usr/bin/env node\nrequire("@{NAME}/cli/bin/{NAME}.js");\n', 0o755)
    write(old / "README.md", (ROOT / "README.md").read_bytes())


def module(version):
    """The Python module, which asks only a program with the same version."""
    for name in ("__init__.py", "_program.py", "py.typed"):
        content = (ROOT / "packaging" / "python" / NAME / name).read_bytes()
        yield f"{NAME}/{name}", content.replace(b'VERSION = "0.0.0"', f'VERSION = "{version}"'.encode()), 0o644


def wheel(name, version, target, binary, data, output):
    """Both names have both commands, because pip removes the files of an old version after it has installed what it needs."""
    tags = TARGETS[target][2]
    start = f"{name.replace('-', '_')}-{version}"
    info = f"{start}.dist-info"
    wheel_tags = "".join(f"Tag: py3-none-{tag}\n" for tag in tags.split("."))
    licenses = "".join(f"License-File: {path}\n" for path in LICENSE_FILES)
    about = DESCRIPTION if name == PYPI_NAME else f"The new name is {PYPI_NAME}, and this package has the same two commands"
    metadata = (
        f"Metadata-Version: 2.4\nName: {name}\nVersion: {version}\nSummary: {about}\n"
        f"License-Expression: {LICENSE}\n{licenses}Requires-Python: >=3.8\n"
        f"Project-URL: Homepage, {HOMEPAGE}\nProject-URL: Source, {REPOSITORY}\nDescription-Content-Type: text/markdown\n\n"
    )
    files = [
        # the package with the old name never had a module
        *(module(version) if name == PYPI_NAME else ()),
        *(
            (f"{start}.data/scripts/{binary.replace(NAME, command)}", data, 0o755)
            for command in (NAME, OLD_NAME)
        ),
        (f"{info}/METADATA", metadata.encode() + (ROOT / "README.md").read_bytes(), 0o644),
        (f"{info}/WHEEL", f"Wheel-Version: 1.0\nGenerator: {NAME}\nRoot-Is-Purelib: false\n{wheel_tags}".encode(), 0o644),
        *((f"{info}/licenses/{path}", source.read_bytes(), 0o644) for path, source in LICENSE_FILES.items()),
    ]
    record = ""
    for path, content, _ in files:
        digest = base64.urlsafe_b64encode(hashlib.sha256(content).digest()).rstrip(b"=").decode()
        record += f"{path},sha256={digest},{len(content)}\n"
    files.append((f"{info}/RECORD", f"{record}{info}/RECORD,,\n".encode(), 0o644))
    output.mkdir(parents=True, exist_ok=True)
    with zipfile.ZipFile(output / f"{start}-py3-none-{tags}.whl", "w", zipfile.ZIP_DEFLATED) as archive:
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
        for name in (PYPI_NAME, OLD_NAME):
            wheel(name, version, target, binary, data, output / "pypi")


if __name__ == "__main__":
    os.umask(0o022)
    main()
