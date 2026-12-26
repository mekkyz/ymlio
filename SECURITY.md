# Security

## Report a vulnerability

Please do not open an issue. Use [Report a vulnerability](https://github.com/mekkyz/confq/security/advisories/new), which only the
maintainer can read. Say what somebody could do with it, and add a small file or command that shows it.

## What counts

confq reads files that may come from strangers, so these are vulnerabilities:

- A file makes confq read or write something outside of the folder you named.
- A file makes it run a program, or sends control sequences to the terminal.
- A small file uses up the memory or runs for minutes.
- Other users can read texts from your files, or find them in a temporary folder.
- A changed download is installed without an error.

A wrong result that harms nobody is a normal [issue](https://github.com/mekkyz/confq/issues). So is `confq log` if it needs a minute
in a repository that was made for it.

## Check what is in a release

Two builds of one commit give the same bytes, so you can build a file of a release yourself and compare. Only the `.sbom.json` files have
the time of the build in them, and in the `.zip` files for Windows, only the files inside are the same. The list of all crates is in the
`.sbom.json` file next to each archive and in the program itself: `cargo audit bin confq` looks for known vulnerabilities.
[Check a download](docs/installation.md#check-a-download) shows how to test the checksum and the signature.

## Versions

Only the newest version gets fixes.
