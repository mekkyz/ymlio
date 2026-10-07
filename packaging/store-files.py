#!/usr/bin/env python3
"""Writes the files for Homebrew, Scoop and winget. Usage: store-files.py VERSION checksums.txt OUTPUT_FOLDER"""

import json
import pathlib
import re
import sys

HOMEPAGE = "https://confq.dev"
REPOSITORY = "https://github.com/mekkyz/confq"
DESCRIPTION = "Change YAML, JSON and TOML files without touching anything else in them"

FORMULA = """\
class Confq < Formula
  desc "{description}"
  homepage "{homepage}"
  license all_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "{base}-darwin-aarch64.tar.gz"
      sha256 "{darwin-aarch64}"
    end
    on_intel do
      url "{base}-darwin-x86_64.tar.gz"
      sha256 "{darwin-x86_64}"
    end
  end

  on_linux do
    on_arm do
      url "{base}-linux-aarch64.tar.gz"
      sha256 "{linux-aarch64}"
    end
    on_intel do
      url "{base}-linux-x86_64.tar.gz"
      sha256 "{linux-x86_64}"
    end
  end

  def install
    bin.install "confq"
    bin.install_symlink "confq" => "ymlio"
    man1.install Dir["man/*.gz"]
    bash_completion.install "completion/confq.bash" => "confq"
    bash_completion.install "completion/ymlio.bash" => "ymlio"
    zsh_completion.install "completion/_confq", "completion/_ymlio"
    fish_completion.install "completion/confq.fish", "completion/ymlio.fish"
    doc.install "schemas", "THIRD-PARTY-LICENSES"
  end

  test do
    assert_match version.to_s, shell_output("#{{bin}}/confq --version")
    assert_match "ymlio version", shell_output("#{{bin}}/ymlio --version")
  end
end
"""

WINGET = {
    "": """\
# yaml-language-server: $schema=https://aka.ms/winget-manifest.version.1.28.0.schema.json

PackageIdentifier: mekkyz.confq
PackageVersion: {version}
DefaultLocale: en-US
ManifestType: version
ManifestVersion: 1.28.0
""",
    ".installer": """\
# yaml-language-server: $schema=https://aka.ms/winget-manifest.installer.1.28.0.schema.json

PackageIdentifier: mekkyz.confq
PackageVersion: {version}
InstallerType: zip
NestedInstallerType: portable
Commands:
- confq
- ymlio
Installers:
- Architecture: x64
  InstallerUrl: {base}-windows-x86_64.zip
  InstallerSha256: {windows-x86_64}
  NestedInstallerFiles:
  - RelativeFilePath: confq-{version}-windows-x86_64\\confq.exe
    PortableCommandAlias: confq
  - RelativeFilePath: confq-{version}-windows-x86_64\\ymlio.exe
    PortableCommandAlias: ymlio
- Architecture: arm64
  InstallerUrl: {base}-windows-aarch64.zip
  InstallerSha256: {windows-aarch64}
  NestedInstallerFiles:
  - RelativeFilePath: confq-{version}-windows-aarch64\\confq.exe
    PortableCommandAlias: confq
  - RelativeFilePath: confq-{version}-windows-aarch64\\ymlio.exe
    PortableCommandAlias: ymlio
ManifestType: installer
ManifestVersion: 1.28.0
""",
    ".locale.en-US": """\
# yaml-language-server: $schema=https://aka.ms/winget-manifest.defaultLocale.1.28.0.schema.json

PackageIdentifier: mekkyz.confq
PackageVersion: {version}
PackageLocale: en-US
Publisher: mekkyz
PublisherUrl: https://github.com/mekkyz
PublisherSupportUrl: {repository}/issues
PackageName: confq
PackageUrl: {homepage}
License: MIT AND Apache-2.0
LicenseUrl: {repository}/blob/v{version}/LICENSE
ShortDescription: {description}
Moniker: confq
Tags:
- cli
- docker-compose
- helm
- json
- kubernetes
- linter
- toml
- yaml
ReleaseNotesUrl: {repository}/releases/tag/v{version}
Documentations:
- DocumentLabel: Documentation
  DocumentUrl: {homepage}/docs/
ManifestType: defaultLocale
ManifestVersion: 1.28.0
""",
}


def scoop(values):
    def entry(architecture, version, digest):
        folder = f"confq-{version}-windows-{architecture}"
        return {"url": f"{REPOSITORY}/releases/download/v{version}/{folder}.zip", **digest, "extract_dir": folder}

    names = {"64bit": "x86_64", "arm64": "aarch64"}
    return {
        "version": values["version"],
        "description": DESCRIPTION,
        "homepage": HOMEPAGE,
        "license": "MIT,Apache-2.0",
        "architecture": {
            key: entry(name, values["version"], {"hash": values[f"windows-{name}"]}) for key, name in names.items()
        },
        "bin": ["confq.exe", "ymlio.exe"],
        "checkver": {"github": REPOSITORY},
        "autoupdate": {
            "architecture": {key: entry(name, "$version", {}) for key, name in names.items()},
            "hash": {"url": "$baseurl/checksums.txt"},
        },
    }


def main():
    version, checksums, output = sys.argv[1], pathlib.Path(sys.argv[2]), pathlib.Path(sys.argv[3])
    values = {
        "version": version,
        "homepage": HOMEPAGE,
        "repository": REPOSITORY,
        "description": DESCRIPTION,
        "base": f"{REPOSITORY}/releases/download/v{version}/confq-{version}",
    }
    for line in checksums.read_text().splitlines():
        digest, name = line.split()
        if match := re.fullmatch(rf"confq-{re.escape(version)}-(\w+-\w+)\.(?:tar\.gz|zip)", name):
            values[match[1]] = digest
    files = {
        "Formula/confq.rb": FORMULA.format_map(values),
        # Homebrew moves an installed ymlio to the new name with this
        "formula_renames.json": json.dumps({"ymlio": "confq"}, indent=2) + "\n",
    }
    # Scoop and winget know no new names, so the old one stays and brings the same files
    for name in ("confq", "ymlio"):
        files[f"bucket/{name}.json"] = json.dumps(scoop(values), indent=4) + "\n"
        for part, text in WINGET.items():
            manifest = text.format_map(values)
            manifest = manifest.replace("PackageIdentifier: mekkyz.confq", f"PackageIdentifier: mekkyz.{name}")
            files[f"winget/{name}/mekkyz.{name}{part}.yaml"] = manifest
    for name, text in files.items():
        (output / name).parent.mkdir(parents=True, exist_ok=True)
        (output / name).write_text(text)


if __name__ == "__main__":
    main()
