# Security

## Report a hole

Please do not open an issue for it. Use
[Report a vulnerability](https://github.com/mekkyz/ymlio/security/advisories/new), which only the maintainer can read. Say what
somebody could do with it, and add the smallest file or command that shows it. You get an answer within a week.

## What counts

ymlio reads files that may come from strangers. These are holes:

- A file makes ymlio write, overwrite or read something outside of the folder that was named.
- A file makes it run a program, or sends something to the terminal that the terminal obeys.
- A small file uses up the memory or runs for minutes.
- Texts of a file are left behind in a temporary folder, or can be read by other users.
- A changed download is installed without a message.

A wrong result without harm to others is a normal [issue](https://github.com/mekkyz/ymlio/issues).

## Versions

Only the newest version gets repairs. [How to check a download](docs/check-a-download.md).
