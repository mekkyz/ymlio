# How to check a download

You do not have to do this with `install.sh`, Homebrew, apt, pip, npm or Cargo. They compare the file by themselves.

## Is the file complete?

Every release has a file `checksums.txt`. Load it into the same folder:

<!-- not run: needs the files of a release -->
```sh
sha256sum --check --ignore-missing checksums.txt
```

On macOS it is `shasum -a 256 --check --ignore-missing checksums.txt`, and on Windows `Get-FileHash FILE` shows the number to
compare.

## Was it made from the code on GitHub?

GitHub signs each file while it is built, without a key that could be stolen. The program
[gh](https://cli.github.com) checks this:

<!-- not run: needs a release -->
```sh
gh attestation verify ymlio-1.0.0-linux-x86_64.tar.gz --repo mekkyz/ymlio
```

It says which workflow built the file, and from which commit. If somebody has put another file there, it ends with an error.

## What is in it?

- Each archive has a list of all crates with their versions beside it, a file with the ending `.sbom.json` (SPDX).
- The program itself holds this list too, so `cargo audit bin ymlio` finds known holes in an installed program.

## Can I build the same file?

Yes. Two builds of the same commit give the same bytes, and a release only goes on if two machines built the same files. The
lists of crates are the only exception, because they hold the time when they were made.
