# Install ymlio

Install ymlio on Linux, macOS or Windows with the script, Homebrew, Scoop, npm, pipx, uv or Cargo. Afterwards, `ymlio version` shows
whether it worked.

## Linux and macOS

<!-- not run: loads from the internet, packaging/test-install.sh tries it with a small server -->
```sh
curl -fsSL https://ymlio.com/install.sh | sh
```

If your shell says `command not found` afterwards, add the line that the script printed to `~/.bashrc` or `~/.zshrc` and open a new
terminal.

[The script](../install.sh) compares the checksum and puts the newest release into `~/.local/bin`, without `sudo`. Run it again to update,
and delete the program to remove it. You can also choose the version and the folder:

<!-- not run: loads from the internet, packaging/test-install.sh tries it with a small server -->
```sh
curl -fsSL https://ymlio.com/install.sh | YMLIO_VERSION=1.1.2 YMLIO_FOLDER=~/bin sh
```

This works on macOS 11 or newer. If you download a file with a browser instead, macOS probably blocks it, because ymlio is not notarised by
Apple. Use the script or Homebrew, or allow the file with `xattr -d com.apple.quarantine ymlio`.

## Homebrew

<!-- not run: loads from the internet -->
```sh
brew install mekkyz/tap/ymlio
```

`brew upgrade ymlio` updates it, and `brew uninstall ymlio` removes it.

## Windows

With [Scoop](https://scoop.sh), on Windows 10 or newer:

<!-- not run: loads from the internet -->
```powershell
scoop bucket add mekkyz https://github.com/mekkyz/homebrew-tap
scoop install mekkyz/ymlio
```

`scoop update ymlio` updates it, and `scoop uninstall ymlio` removes it.

[npm](#npm) works too. Without both, download the `.zip` file of the
[latest release](https://github.com/mekkyz/ymlio/releases/latest): `windows-x86_64` for almost all computers, `windows-aarch64` for those
with an ARM processor. Unpack it, open "Edit environment variables for your account" from the start menu, and add the folder with
`ymlio.exe` to `Path`.

These pages put some paths in single quotes. In `cmd.exe`, use double quotes there. The script above also works in Git Bash.

## npm

On Linux, macOS and Windows, with Node.js 18 or newer:

<!-- not run: loads from the internet -->
```sh
npm install --global @ymlio/cli
```

The command is still called `ymlio`. The same line updates it, and `npm uninstall --global @ymlio/cli` removes it. `npx` starts it without
installing it:

<!-- not run: loads from the internet -->
```sh
npx @ymlio/cli compose.yml
```

In a project, `npm install @ymlio/cli` works too, and [a script in JavaScript](javascript.md) can load it then.

## pipx and uv

On Linux, macOS and Windows, with [pipx](https://pipx.pypa.io) or with [uv](https://docs.astral.sh/uv/), one of the two lines:

<!-- not run: loads from the internet -->
```sh
pipx install ymlio
uv tool install ymlio
```

`pipx upgrade ymlio` or `uv tool upgrade ymlio` updates it, and `pipx uninstall ymlio` or `uv tool uninstall ymlio` removes it. In a
virtual environment, `pip install ymlio` works too, and [a Python script](python.md) can `import ymlio` then.

## Cargo

This compiles the program, with Rust 1.95 or newer. The same line updates it, and `cargo uninstall ymlio` removes it.

<!-- not run: loads from the internet -->
```sh
cargo install --locked ymlio
```

## Packages for Linux

The [latest release](https://github.com/mekkyz/ymlio/releases/latest) has a `.deb` for Debian 12, Ubuntu 22.04 and newer, an `.rpm` and an
`.apk`, each for x86_64 and ARM processors. [Check the download](#check-a-download) first, because your package manager cannot do it. Update
with the newer file in the same way.

<!-- not run: changes the system -->
```sh
sudo apt install ./ymlio_1.1.2_amd64.deb
sudo dnf install ./ymlio-1.1.2-1.x86_64.rpm
sudo zypper install --allow-unsigned-rpm ./ymlio-1.1.2-1.x86_64.rpm
sudo apk add --allow-untrusted ./ymlio_1.1.2_x86_64.apk
```

## mise

<!-- not run: loads from the internet -->
```sh
mise use --global github:mekkyz/ymlio
```

mise takes a new version only a day after its release. If you name the version, as in `github:mekkyz/ymlio@1.1.2`, you get it at once.
`mise upgrade` updates it, and `mise unuse` with the same name removes it.

## Tab completion

The packages for Linux set it up. Otherwise add a line to the settings of your shell. For bash, in `~/.bashrc`:

<!-- not run: belongs into the settings of a shell -->
```sh
eval "$(ymlio completion bash)"
```

For zsh, in `~/.zshrc` below `compinit`:

<!-- not run: belongs into the settings of a shell -->
```sh
source <(ymlio completion zsh)
```

For fish, in `~/.config/fish/config.fish`:

<!-- not run: belongs into the settings of a shell -->
```sh
ymlio completion fish | source
```

For elvish, in `~/.config/elvish/rc.elv`:

<!-- not run: belongs into the settings of a shell -->
```sh
eval (ymlio completion elvish | slurp)
```

For PowerShell, in the file `$PROFILE`:

<!-- not run: belongs into the settings of a shell -->
```powershell
ymlio completion powershell | Out-String | Invoke-Expression
```

It also completes the keys of a file: press tab after `ymlio get compose.yml services.` to see the services.

## Check a download

`install.sh` compares the checksum for you. For a file that you downloaded yourself, put `checksums.txt` of the release next to it:

<!-- not run: needs the files of a release -->
```sh
sha256sum --check --ignore-missing checksums.txt
```

On macOS use `shasum -a 256` with the same options. On Windows, `Get-FileHash FILE` prints the checksum.

Each file is signed on GitHub while it is built. [gh](https://cli.github.com) tells you which workflow built it and from which commit:

<!-- not run: needs a release -->
```sh
gh attestation verify ymlio-1.1.2-linux-x86_64.tar.gz --repo mekkyz/ymlio
```

You can also [build the same file yourself or look for known vulnerabilities](../SECURITY.md#check-what-is-in-a-release).

---

Next: [your first split in ten minutes](first-steps.md)
