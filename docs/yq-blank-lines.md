# How to keep blank lines and formatting with yq

yq keeps comments but removes most blank lines, because it writes the whole file again. There are four ways around that.

This is about [yq by Mike Farah](https://github.com/mikefarah/yq), tried with version 4.55.1. [The wish to keep blank
lines](https://github.com/mikefarah/yq/issues/515) is open since 2020, so look there if a newer version can do it.

<!-- file: compose.yml -->
```yaml
# The shop
services:
  web:
    image: nginx:1.27   # the page
    ports:
    - "80:80"

  # the nightly backup needs this name
  db:
    image: postgres:17
```

`yq -i '.services.db.image = "postgres:18"' compose.yml` should change the last line. It changes more:

```diff
 # The shop
 services:
   web:
-    image: nginx:1.27   # the page
+    image: nginx:1.27 # the page
     ports:
-    - "80:80"
-
+      - "80:80"
   # the nightly backup needs this name
   db:
-    image: postgres:17
+    image: postgres:18
```

The blank line is gone, the spaces before the comment are gone, and the list moved to the right. A long text behind `>` also gets other
line breaks. The data is the same, so this only hurts if people read the file or its changes.

## Let yq find the line and sed change it

`line` gives you the number of the line, and `sed` replaces the text only there:

<!-- not run: needs yq -->
```sh
line=$(yq '.services.db.image | line' compose.yml) &&
  sed -i "${line:-0}s|postgres:17|postgres:18|" compose.yml
```

- If the path is wrong, yq gives 0 or nothing, and `:-0` turns nothing into 0. Then `sed` stops with an error, and the file stays as it is.
- yq before version 4.54.2 gives a wrong number if the file starts with a comment or with `---`.
- `sed` changes the first match in the line. If the key has the same text as the value, it changes the key.
- On macOS, write `sed -i ''`.
- This does not work for a text over several lines.

## Take over the difference with diff and patch

This also works for a new key or several changes at once. yq writes two copies, one without and one with your change. Both have the layout
of yq, so `diff` only finds your change, and `patch` makes it in your file:

<!-- not run: needs yq -->
```sh
yq . compose.yml > before.yml &&
  yq '.services.db.image = "postgres:18"' compose.yml > after.yml &&
  diff -u before.yml after.yml | patch compose.yml
```

`patch` looks for the same lines around the change. If your file has a blank line or other spaces there, it can say `Hunk #1 FAILED` and
leave out the change. In the file above, that happens for the image of `web`. If it has to search for the place, it keeps the old file as
`compose.yml.orig`. With `--no-backup-if-mismatch` it does not.

Keep the `-u`. Without it, `patch` does not see the lines around the change and can change another line with the same text. With `-u` that
can still happen if a file repeats a whole block, so look at `git diff` afterwards.

[yq-keep](https://github.com/Jwrede/yq-keep), a small Python program, goes a similar way in one command: `yq-keep EXPRESSION FILE`. Its page
says that it reads the result again, and writes nothing if the data is not that of yq. In [our comparison](comparison.md#change-one-value),
it changed the value and nothing else in 247 of 249 files.

People often use a short form, `yq … compose.yml | diff -Bw compose.yml - | patch compose.yml`. Be careful with it:

- `-w` ignores the spaces at the start of a line. If a list such as the one above has several items, a changed one gets the indentation of
  yq, and the others keep theirs. Then the file can no longer be read, or two items become one without an error.
- If yq stops because of a typo, `patch` gets the difference to nothing and empties the file.

## Accept the layout of yq once

If everybody who changes the file uses yq, run `yq -i . compose.yml` once and commit that alone. After it, yq only touches the lines that
you change. `-c` is for lists that are not indented, as above, and `-I4` for files with four spaces. Use the same flags each time. The blank
lines are gone for good, but with [`git blame --ignore-rev`](log.md#after-a-commit-that-only-formatted) git still shows who wrote a line.

## Use a tool that does not write the file again

confq replaces only the characters of the value:

```console
$ confq set compose.yml services.db.image postgres:18
changed compose.yml (1 line changed, 9 stay exactly as they are)
$ cat compose.yml
# The shop
services:
  web:
    image: nginx:1.27   # the page
    ports:
    - "80:80"

  # the nightly backup needs this name
  db:
    image: postgres:18
```

It has no language for queries or for calculating, so [yq is still the better tool](changing-values.md#if-another-tool-fits-better) for
that. [edikt](https://github.com/jhheider/edikt), [fig](https://github.com/diaryx-org/fig), [stury](https://github.com/filip-41/stury),
[yaml-rt](https://github.com/hdevalke/yaml-rt), [yerba](https://github.com/marcoroth/yerba) and [yqr](https://github.com/zoosky/yqr) also
leave the other lines alone, and edikt, stury and yqr take expressions like those of yq:
`edikt -i '.services.db.image = "postgres:18"' compose.yml`.

[The comparison](comparison.md) shows what these tools do with 278 real files.

In Python, [ruamel.yaml](https://pypi.org/project/ruamel.yaml/) keeps comments and blank lines. Set `preserve_quotes`, the indentation of
your file and a large `width`, or it changes quotes, indentation and long lines.

---

Next: [edit YAML from the command line](changing-values.md)
