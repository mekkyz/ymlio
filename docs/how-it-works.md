# How confq keeps your file as it is

confq finds the place of a value in the text of your file and replaces only these characters.

Most programs read a YAML file, keep the data and write a new file from it, and that is where comments and spaces get lost. confq changes
the text itself. This file has odd spaces, two kinds of quotes and a comment after the value:

<!-- file: compose.yml -->
```yaml
# The shop, ask Ada before you change it
services:
  web:   {image: "nginx:1.27",   ports: [ 80 ]}


  db:
      image:    'postgres:17'     # the old version stays until March
```

```console
$ confq set compose.yml services.db.image postgres:18 --dry-run
--- compose.yml
+++ compose.yml (changed)
@@ -4,4 +4,4 @@
 
 
   db:
-      image:    'postgres:17'     # the old version stays until March
+      image:    'postgres:18'     # the old version stays until March
dry run, nothing was written (1 line changed, 6 stay exactly as they are)
```

One line is different, and in this line only the 7. Windows line endings (CRLF) stay as well, and so does a file without a line break at
its end.

## What happens before a file is written

confq reads the new text again and compares it with the old one. Every value and every comment has to be the same, except for those that
you wanted to change. After that, a second YAML parser reads the new text too. It is called
[granit-parser](https://crates.io/crates/granit-parser) and was written by other people, so it does not repeat a mistake of ours. For a TOML
file, it is [toml_parser](https://crates.io/crates/toml_parser), and for Terraform [hcl-edit](https://crates.io/crates/hcl-edit). If
something else has changed, or if the two parsers do not agree, you get an error and nothing is written.

In a Helm or Jinja template only one parser checks, because the second one does not know the actions in it. The same goes for a few texts
that it cannot read. A note says so each time. For `.env` and INI files, there is no second parser, so only confq reads the new text again.

If a command changes many files, it changes all of them or none. If it is killed in the middle, the next command
[puts everything back](files.md#if-a-run-is-stopped). A changed file [keeps its owner and its permissions](files.md#permissions-and-links).

## Limits

- On a laptop, a change in a file of 1 MB takes less than half a second, and in one of 10 MB one to two seconds.
- confq reads UTF-8. A file in UTF-16 or in an old Windows encoding is refused until you save it as UTF-8.
- A possible repair is only shown for files up to 8 MB.
- `split` writes out the aliases that lead to another part. It stops if that makes more than 10 MB plus ten times the size of the file,
  because such files are usually made to fill the memory.
- `confq diff` shows the first 1000 differences and says that there are more.
- `confq set` and `confq delete` with `[*]` change 2000 values of one file in less than a second. The same goes for JSON files. If the
  values are aliases, or have an anchor that an alias uses, confq checks each one on its own. Then 1000 of them can take a few seconds, and
  2000 of them ten seconds or more.
- `confq patch` checks each operation on its own. With 1000 operations for a file of 100 KB, that took 10 to 20 seconds on a laptop.

confq never connects to the internet and has no settings file. It makes no backup either, so git is your way back. To check it on your own
file, look at `git diff` after a change, or [ask Docker Compose before and after](way-back.md#check-it-yourself).

---

Next: [split a Docker Compose file and put it back](way-back.md)
