# Installation

Version 1.0 is not released yet. These ways work after the release. The commands for each system are in the
[README](../README.md#install).

ymlio is a single program without other files. It runs on x86_64 and aarch64, on Linux, macOS 11 or newer and Windows 10 or newer.
`ymlio log` and the older values in the view need `git`.

## The script

[install.sh](../install.sh) downloads the newest release, compares its checksum and puts the program into `~/.local/bin`, without
`sudo`. To choose a version or another folder:

<!-- not run: loads from the internet, packaging/test-install.sh tries it with a small server -->
```sh
curl --proto '=https' -fsSL https://raw.githubusercontent.com/mekkyz/ymlio/main/install.sh | YMLIO_VERSION=1.0.0 YMLIO_FOLDER=~/bin sh
```

Run it again to update. To remove ymlio, delete the program.

## macOS

The programs are not notarised by Apple, so macOS probably blocks one that you downloaded with a browser. The script, Homebrew, pip and
npm do not have this problem.

## Windows

`winget install mekkyz.ymlio` works as soon as Microsoft has accepted the package. Scoop, npm, pip and the `.zip` file of the release
work right away.

## Debian and Ubuntu

The apt source works from Debian 12 and Ubuntu 22.04 on. The `.deb` file of a release works without it, but gets no updates.

## Fedora, openSUSE and Alpine

The files are not signed, so [check the download](#check-a-download) first.

<!-- not run: changes the system -->
```sh
sudo dnf install ./ymlio-1.0.0-1.x86_64.rpm
sudo zypper install --allow-unsigned-rpm ./ymlio-1.0.0-1.x86_64.rpm
sudo apk add --allow-untrusted ./ymlio_1.0.0_x86_64.apk
```

## npm and pip

Both packages contain the program and download nothing during the installation. With npm, each start goes through Node.js and takes
about 40 milliseconds longer.

## Cargo

`cargo binstall ymlio` downloads the program. `cargo install ymlio` compiles it, with Rust 1.95 or newer.

## Tab completion

The `.deb`, `.rpm`, `.apk` and Homebrew packages set it up, together with the manual pages. Otherwise add a line to the settings of your
shell:

| Shell | Line |
|---|---|
| bash, in `~/.bashrc` | `eval "$(ymlio completion bash)"` |
| zsh, in `~/.zshrc`, below `compinit` | `source <(ymlio completion zsh)` |
| fish, in `~/.config/fish/config.fish` | `ymlio completion fish \| source` |
| PowerShell, in `$PROFILE` | `ymlio completion powershell \| Out-String \| Invoke-Expression` |

It also completes the keys of a file: press tab after `ymlio get compose.yml services.` to see the services.

## Check a download

`install.sh` and the package managers compare the checksum for you. For a file that you downloaded yourself, put `checksums.txt` of the
release next to it:

<!-- not run: needs the files of a release -->
```sh
sha256sum --check --ignore-missing checksums.txt
```

On macOS use `shasum -a 256` with the same options. On Windows, `Get-FileHash FILE` prints the checksum.

Each file is signed on GitHub while it is built. [gh](https://cli.github.com) tells you which workflow built it and from which commit:

<!-- not run: needs a release -->
```sh
gh attestation verify ymlio-1.0.0-linux-x86_64.tar.gz --repo mekkyz/ymlio
```

Two builds of one commit give the same bytes, so you can also build a file yourself and compare. The list of all crates is in the
`.sbom.json` file next to each archive and in the program itself: `cargo audit bin ymlio` looks for known vulnerabilities.
