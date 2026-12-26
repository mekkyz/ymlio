# Links, permissions and stopped runs

What confq does if a file is a link or read-only, if it is killed while it writes, or if two commands write at the same time.

## Permissions and links

A changed file keeps its owner, its permissions and its extended attributes. Its access list (ACL) is only kept on Linux. A read-only file
is refused, even with `--force`. If only you can read a file, only you can read the parts that `split` makes of it.

If you name a symbolic link, the link stays and the file it leads to is changed. If you name a folder, confq leaves out the links in it and
names them. The other names of a hard link keep the old content, and a note says so.

## If a run is stopped

A command that changes many files changes all of them or none. If it is killed in the middle, a file `.confq-unfinished` stays in the
folder, together with copies such as `.confq-….old`. Leave them there, because the next command that writes into this folder uses them to
undo the unfinished change, and says so. A command that only reads does not always mention it.

confq only trusts such a file if it wrote it itself. To recognise it, it keeps a random key in `~/.local/state/confq`, or in
`XDG_STATE_HOME` if you have set that. On macOS the key is in `~/Library/Application Support/confq` and on Windows in
`%LOCALAPPDATA%\confq`.

## Two commands at the same time

If two commands write into the same folder, one of them waits up to 30 seconds for the other, so no change gets lost. But a command for a
folder and one for a folder below it do not see each other, so run these one after the other.
