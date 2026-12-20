# Installation

Version 1.0 is not released yet, and these ways only work after that. The shortest way for each system is in the
[README](../README.md#install).

| System | Processors | Needs |
|---|---|---|
| Linux | x86_64, aarch64 | nothing, the program is static |
| macOS | x86_64, aarch64 | macOS 11 or newer |
| Windows | x86_64, aarch64 | Windows 10 or newer |

It is one program without other files. `ymlio log`, `ymlio merge --install` and the older values in the view need `git`.

## The script

`install.sh` loads the newest release, compares its checksum and puts the program into `~/.local/bin`, without `sudo`. It can be
read in two minutes: [install.sh](../install.sh). To choose a version or another folder:

<!-- not run: loads from the internet, packaging/test-install.sh tries it with a small server -->
```sh
curl -fsSL https://raw.githubusercontent.com/mekkyz/ymlio/main/install.sh | YMLIO_VERSION=1.0.0 YMLIO_FOLDER=~/bin sh
```

Run it again for a newer version. To remove ymlio, delete the program.

## macOS

The programs are not checked by Apple (not notarised), because that needs a paid account. A file that a browser loaded is
probably blocked at the first start. The script, Homebrew, pip and npm do not have this problem, so use one of them.

## Windows

`winget install mekkyz.ymlio` works from the day on which Microsoft has accepted the new package. Scoop, npm, pip and the
`.zip` file of the release work at once.

## Debian and Ubuntu

The file `mekkyz.sources` holds the address and the key of the source. One source serves all versions from Debian 12 and
Ubuntu 22.04 on. The `.deb` file of a release works without the source too, but then there are no updates.

## Fedora, openSUSE and Alpine

<!-- not run: changes the system -->
```sh
sudo dnf install ./ymlio-1.0.0-1.x86_64.rpm
sudo zypper install --allow-unsigned-rpm ./ymlio-1.0.0-1.x86_64.rpm
sudo apk add --allow-untrusted ./ymlio_1.0.0_x86_64.apk
```

These files are not signed, so [check the download](check-a-download.md) first.

## npm and pip

Both packages hold the same program as the release and load nothing during the installation. With npm every start goes through
Node.js, which costs about 40 milliseconds.

## Cargo

`cargo binstall ymlio` takes the finished program. `cargo install ymlio` compiles it, with Rust 1.95 or newer.

## The tab key

The `.deb`, `.rpm`, `.apk` and Homebrew packages bring the completion and the manual pages along. For the other ways, add one
line to the settings of your shell:

| Shell | Line |
|---|---|
| bash, in `~/.bashrc` | `source <(ymlio completion bash)` |
| zsh, in `~/.zshrc`, below `compinit` | `source <(ymlio completion zsh)` |
| fish, in `~/.config/fish/config.fish` | `ymlio completion fish \| source` |
| PowerShell, in `$PROFILE` | `ymlio completion powershell \| Out-String \| Invoke-Expression` |

It completes commands, flags, files, and the keys of the file: `ymlio get compose.yml services.` and the tab key show the services.
