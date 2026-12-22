# Install ymlio

ymlio is a single program without other files. It runs on x86_64 and aarch64, on Linux, macOS 11 or newer and Windows 10 or newer.
`ymlio log` and the older values in the view need `git`.

## Linux and macOS

<!-- not run: loads from the internet, packaging/test-install.sh tries it with a small server -->
```sh
curl -fsSL https://ymlio.com/install.sh | sh
```

[The script](../install.sh) downloads the newest release, compares its checksum and puts the program into `~/.local/bin`, without `sudo`.
To choose a version or another folder:

<!-- not run: loads from the internet, packaging/test-install.sh tries it with a small server -->
```sh
curl -fsSL https://ymlio.com/install.sh | YMLIO_VERSION=1.0.0 YMLIO_FOLDER=~/bin sh
```

Run it again to update. To remove ymlio, delete the program.

The programs are not notarised by Apple, so macOS probably blocks one that you downloaded with a browser. The script does not
have this problem.

## Windows

Unpack the `.zip` file of the [latest release](https://github.com/mekkyz/ymlio/releases/latest) and put `ymlio.exe` into a folder of your `PATH`.
If you have Node.js, [npm](#npm) does that for you.

## npm

On Linux, macOS and Windows, with Node.js 18 or newer:

<!-- not run: loads from the internet -->
```sh
npm install --global @ymlio/cli
```

The npm package is called `@ymlio/cli`, the command is `ymlio`. `npx` starts it without installing it:

<!-- not run: loads from the internet -->
```sh
npx @ymlio/cli compose.yml
```

## Cargo

This compiles the program, with Rust 1.95 or newer:

<!-- not run: loads from the internet -->
```sh
cargo install --locked ymlio
```

## Debian and Ubuntu

With the `.deb` file of the [latest release](https://github.com/mekkyz/ymlio/releases/latest):

<!-- not run: changes the system -->
```sh
sudo apt install ./ymlio_1.0.0_amd64.deb
```

It works from Debian 12 and Ubuntu 22.04 on, and does not update itself.

## Fedora, openSUSE and Alpine

The files of the [latest release](https://github.com/mekkyz/ymlio/releases/latest) are not signed, so [check the download](#check-a-download)
first.

<!-- not run: changes the system -->
```sh
sudo dnf install ./ymlio-1.0.0-1.x86_64.rpm
sudo zypper install --allow-unsigned-rpm ./ymlio-1.0.0-1.x86_64.rpm
sudo apk add --allow-untrusted ./ymlio_1.0.0_x86_64.apk
```

## mise

[mise](https://mise.jdx.dev) takes the program from the newest release:

<!-- not run: loads from the internet -->
```sh
mise use --global github:mekkyz/ymlio
```

## Tab completion

The `.deb`, `.rpm` and `.apk` packages set it up, together with the manual pages. Otherwise add a line to the settings of your
shell:

| Shell | Line |
|---|---|
| bash, in `~/.bashrc` | `eval "$(ymlio completion bash)"` |
| zsh, in `~/.zshrc`, below `compinit` | `source <(ymlio completion zsh)` |
| fish, in `~/.config/fish/config.fish` | `ymlio completion fish \| source` |
| PowerShell, in `$PROFILE` | `ymlio completion powershell \| Out-String \| Invoke-Expression` |

It also completes the keys of a file: press tab after `ymlio get compose.yml services.` to see the services.

## Check a download

`install.sh` compares the checksum for you. For a file that you downloaded yourself, put `checksums.txt` of the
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
