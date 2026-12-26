# Why not yq?

Use [yq](https://github.com/mikefarah/yq) if you want to ask questions about a file, calculate, put maps together or convert: it
has a whole language for that, and confq has none. Use confq if you change files that people read, or take them apart and put them back.

When yq writes a file, most blank lines are gone and the indentation can change. confq leaves every other line as it is. It is not the
only one: [edikt](https://github.com/jhheider/edikt), [fig](https://github.com/diaryx-org/fig),
[stury](https://github.com/filip-41/stury), [yaml-rt](https://github.com/hdevalke/yaml-rt),
[yerba](https://github.com/marcoroth/yerba) and [yqr](https://github.com/zoosky/yqr) also change only the value,
[yq-keep](https://github.com/Jwrede/yq-keep) does that for every expression of yq, and yq itself can do it together with sed. For large
files, stury is about five times as fast as confq, and yaml-rt more than twice as fast.

## Change one value

Real files from Docker Compose, Kubernetes, GitHub Actions, OpenAPI, Helm, Ansible and Home Assistant, one value in each:

<!-- numbers: change, written by comparison/compare.py -->
| Tool | Data right | Only this line changed | Files that lost blank lines | Files with comments lost or moved |
| --- | --- | --- | --- | --- |
| confq | 254 of 254 | 254 of 254 | 0 of 188 | 0 of 160 |
| edikt | 254 of 254 | 254 of 254 | 0 of 188 | 0 of 160 |
| fig | 254 of 254 | 254 of 254 | 0 of 188 | 0 of 160 |
| stury | 254 of 254 | 254 of 254 | 0 of 188 | 0 of 160 |
| yq for the place, then sed | 254 of 254 | 254 of 254 | 0 of 188 | 0 of 160 |
| yq-keep | 254 of 254 | 254 of 254 | 0 of 188 | 0 of 160 |
| yqr | 254 of 254 | 254 of 254 | 0 of 188 | 0 of 160 |
| yaml-rt | 253 of 254 | 253 of 254 | 0 of 187 | 0 of 159 |
| yerba | 250 of 254 | 250 of 254 | 0 of 184 | 0 of 158 |
| yq twice, then diff and patch | 239 of 254 | 239 of 254 | 0 of 181 | 0 of 154 |
| ruamel.yaml, best layout | 253 of 254 | 200 of 254 | 4 of 187 | 1 of 160 |
| yq, then diff and patch | 254 of 254 | 190 of 254 | 36 of 188 | 0 of 160 |
| yq, best layout | 254 of 254 | 59 of 254 | 173 of 188 | 0 of 160 |
| yq | 254 of 254 | 50 of 254 | 173 of 188 | 0 of 160 |
| yq (Python) | 234 of 254 | 29 of 254 | 188 of 188 | 37 of 160 |
| ruamel.yaml | 236 of 254, 15 more for YAML 1.2 only | 9 of 254 | 4 of 187 | 2 of 160 |
| dasel | 243 of 254 | 0 of 254 | 185 of 185 | 160 of 160 |

The complete run, 2026-12-26, a GitHub machine with 4 processors: 279 files, 254 with one document in this table and 25 with several further below. 1 of the 280 files is left out, because it is a template or has no value that fits.
<!-- end of numbers -->

The last two columns count the files that have blank lines or comments and that the tool could change. A difference of one or two files
depends on the choice of the files. Tools with the same result stand in the order of their names, and the next tables keep this order.

- **confq**: a new text that itself stands in quotes loses them, so `'"hi"'` becomes hi, and a note says so. `--text` keeps them,
  and the commands here have it.
- **yq for the place, then sed**: yq gives the line and the column, and sed changes the text there. For a text over several lines, sed adds
  to the last one. You write another command for each kind of text, and nothing checks the result. With an anchor or a tag before the
  value, nothing changes and there is no message.
- **yq-keep** is a Python script by another author. It puts the change into the original lines and stops if the data is not the same as
  that of yq. For the three largest files here it takes a minute or much longer.
- **yq, best layout**: with `-I2` or `-I4`, with and without `-c`. The best result for each file counts, here and in the two ways
  with diff and patch. One command alone gives less.
- **yq, then diff and patch**, and **yq twice, then diff and patch**: the answers from
  [issue 515](https://github.com/mikefarah/yq/issues/515) of yq. The first way was tried with `diff -B` and with `diff -Bw`, because
  `-Bw` keeps more lines but sometimes breaks the data. The second way changes fewer other lines, but patch sometimes finds no place
  for the change, or a wrong one.
- **yaml-rt** refuses a file if a value at the top has a comment with a colon and a space, such as `mode: 2 # values: 0, 1`. In place of a
  text without quotes, it drops the quotes that you give: `"5"` becomes the number 5.
- **yerba** has no way to write a key with a dot, such as `ansible.builtin.file`. Here a `*` stands in its place, and yerba refuses if
  more than one key fits.
- **yq (Python)** is [another program](https://github.com/kislyuk/yq) with the same name. Measured is 4.4.5, with and without
  `--indentless`, and the better result counts. `apt install yq` gives an older version on Debian 13 and Ubuntu 26.04 (3.4.3), and
  that one drops all comments. A line with only `#` before an item of a list makes the data wrong: it writes an item such as
  `__yq_comment_before_0___` into the list. It also turns keys such as 200 into texts, and writes copies in place of aliases
  (`*name`, `<<`).
- **[dasel](https://github.com/TomWright/dasel)** drops comments and tags such as `!secret`, writes copies in place of aliases, and does not
  read files with numbers as keys.
- **[ruamel.yaml](https://pypi.org/project/ruamel.yaml/)** is a Python library, used here by [a short script](../comparison/ruamel_set.py).
  Without settings it drops quotes and wraps long lines. The best layout has the indentation of the file, and keeps quotes, long lines and
  the way null is written.
- **For YAML 1.2 only**: a text such as `'no'` has lost its quotes. Programs with YAML 1.1 now read it as false.

## Change a long text

A block text is a text behind `|` or `>`. A long text has more than 100 characters or a line break, and stands in quotes or without
any. Each gets `-new` at its end, so only its last line has to change.

<!-- numbers: texts, written by comparison/compare.py -->
| Tool | Block text: data right | Rest of the file the same | In the text only its last line changed | Long text: data right | Rest of the file the same | In the text only its last line changed |
| --- | --- | --- | --- | --- | --- | --- |
| confq | 76 of 76 | 76 of 76 | 76 of 76 | 43 of 43 | 43 of 43 | 43 of 43 |
| edikt | 76 of 76 | 76 of 76 | 70 of 76 | 36 of 43 | 36 of 43 | 36 of 43 |
| fig | 76 of 76 | 67 of 76 | 60 of 76 | 43 of 43 | 43 of 43 | 36 of 43 |
| stury | 76 of 76 | 76 of 76 | 68 of 76 | 43 of 43 | 43 of 43 | 36 of 43 |
| yq for the place, then sed | 76 of 76 | 76 of 76 | 76 of 76 | 43 of 43 | 43 of 43 | 43 of 43 |
| yq-keep | 75 of 76 | 75 of 76 | 68 of 76 | 43 of 43 | 43 of 43 | 36 of 43 |
| yqr | 41 of 76 | 41 of 76 | 25 of 76 | 43 of 43 | 43 of 43 | 36 of 43 |
| yaml-rt | 76 of 76 | 75 of 76 | 75 of 76 | 43 of 43 | 43 of 43 | 36 of 43 |
| yerba | 66 of 76 | 66 of 76 | 66 of 76 | 42 of 43 | 42 of 43 | 42 of 43 |
| yq twice, then diff and patch | 67 of 76 | 67 of 76 | 67 of 76 | 36 of 43 | 36 of 43 | 36 of 43 |
| ruamel.yaml, best layout | 76 of 76 | 62 of 76 | 62 of 76 | 43 of 43 | 34 of 43 | 32 of 43 |
| yq, then diff and patch | 76 of 76 | 51 of 76 | 46 of 76 | 43 of 43 | 27 of 43 | 25 of 43 |
| yq, best layout | 76 of 76 | 13 of 76 | 13 of 76 | 43 of 43 | 3 of 43 | 2 of 43 |
| yq | 76 of 76 | 11 of 76 | 11 of 76 | 43 of 43 | 1 of 43 | 1 of 43 |
| yq (Python) | 68 of 76 | 8 of 76 | 8 of 76 | 41 of 43 | 2 of 43 | 1 of 43 |
| ruamel.yaml | 68 of 76, 6 more for YAML 1.2 only | 6 of 76 | 5 of 76 | 40 of 43, 2 more for YAML 1.2 only | 0 of 43 | 0 of 43 |
| dasel | 73 of 76 | 0 of 76 | 0 of 76 | 42 of 43 | 0 of 43 | 0 of 43 |

76 files with a block text and 43 with a long text, each with one document. 7 of the long texts stand on several lines.
<!-- end of numbers -->

yaml-rt, yerba and fig get a block text the way it stands in the file, with `|` or `>`, and yerba gets a long text so too. The other tools
only get the text and choose the way of writing themselves. confq keeps the way that is there.

yqr refuses a block text if one of its lines starts with a space. edikt cannot change a long text over several lines in its place.

## JSON with comments

Real `tsconfig.json` files and settings of VS Code, all of them with comments, one value in each, and counted as above:

<!-- numbers: json, written by comparison/compare.py -->
| Tool | Data right | Only this line changed | Files that lost blank lines | Files with comments lost or moved |
| --- | --- | --- | --- | --- |
| confq | 68 of 68 | 68 of 68 | 0 of 17 | 0 of 68 |
| edikt | 68 of 68 | 68 of 68 | 0 of 17 | 0 of 68 |
| fig | 68 of 68 | 68 of 68 | 0 of 17 | 0 of 68 |
| stury | 68 of 68 | 68 of 68 | 0 of 17 | 0 of 68 |
| dasel | 0 of 68 | 0 of 68 | - | - |
| jq | 0 of 68 | 0 of 68 | - | - |
| yq | 0 of 68 | 0 of 68 | - | - |

68 files with comments: 40 `tsconfig.json` and 28 `.vscode/settings.json`.

<details><summary>One example of every command</summary>

The file is [sindresorhus/type-fest/tsconfig.json](https://github.com/sindresorhus/type-fest/blob/3e079170b4a928a045d02d10af7a1c5c8c044f2c/tsconfig.json).

```text
# confq
confq set --text -- tsconfig.json /include/0 index.d.ts-new

# edikt
edikt -i '.["include"][0] = "index.d.ts-new"' tsconfig.json

# fig
fig set --lang jsonc --string -- tsconfig.json '["include"][0]' index.d.ts-new

# stury
stury edit -i --from jsonc '.["include"][0] = "index.d.ts-new"' tsconfig.json

# yq
NEW=index.d.ts-new yq -i '.["include"][0] = strenv(NEW)' tsconfig.json

# jq
jq '.["include"][0] = "index.d.ts-new"' < tsconfig.json > new.yml && mv new.yml tsconfig.json

# dasel
dasel -i json --root '$this["include"][0] = "index.d.ts-new"' < tsconfig.json > new.yml && mv new.yml tsconfig.json
```

</details>
<!-- end of numbers -->

- **yq, jq and dasel** refuse a JSON file with a comment.
- **edikt, fig and stury** change only the value too. If you use one of them already, you do not need confq for this.
- **fig and stury** read a `.json` file as JSON without comments, so they need `--lang jsonc` and `--from jsonc`. If there is a comma
  behind the last entry, fig needs `--lang json5`. edikt and confq see it themselves.

## Where the other tools are better

confq knows YAML, JSON, TOML, HCL, `.env` and INI, and no XML or CSV. It converts nothing, except that `get --format json` prints a value of
a file as JSON. It has no language for expressions: `--where` can ask if a value is there or if it is a certain one, but confq cannot
calculate, compare numbers or put maps together. It has no command for comments either, so you change them in an editor. For all of that,
take one of these:

- **yq**: conditions, regular expressions, calculating, sorting, merging, and converting between YAML, JSON, XML, TOML, CSV and more. It is
  also older and much more widely used. Once yq has written a file, the next change hardly touches other lines. So if everybody in a project
  uses yq, its layout is no problem. With sed for the change, it is a little faster than confq for the three largest files.
- **yq-keep**: every expression of yq, and it leaves the other lines as they are.
- **edikt**: changes a value like confq, and also does it in KDL files. It converts between them,
  has conditions, calculates, and changes and adds comments. It needs less memory than confq for small files.
- **fig**: changes a value like confq, also in plist files. It adds and changes comments, and converts between its kinds of files with the
  comments. For files with thousands of lines it is faster than confq, and it needs less memory. It refuses YAML files with several
  documents, and here it also refused the two very large ones with one document.
- **stury**: changes one value or many like confq. It asks with the language of jq, SQL, JSONPath and others, also in XML, HTML, CSV,
  Parquet and Excel files, and converts between them. It changes comments, merges three versions of a file like `confq merge`, and chooses
  one of several documents by its content. For files with thousands of lines it is several times as fast as confq. It needs more memory
  than confq for small files and much less for very large ones.
- **yaml-rt**: changes one value or many like confq, and finds them with JSONPath. For files with thousands of lines it is two to
  three times as fast as confq. It also needs less memory.
- **yerba**: changes one value or many like confq. It has conditions, sorts lists and keys, and can enforce one kind of quotes. With
  several documents, it only finds values in the first one.
- **yqr**: changes a value like confq, calculates, and changes and adds comments. It needs less memory than confq for small files. It
  changes the value in every document that has the path and cannot choose one, and it refuses files with more than 250,000 keys, values,
  maps and lists.
- **yqr, yerba, yaml-rt and stury** also check a file against a JSON Schema. yaml-rt takes only draft 2020-12 and refuses older ones, such
  as the schema for GitHub workflows. yerba checks only the first document.
- **ruamel.yaml**: every change that you can write in Python.
- **yq (Python)**: the language of jq, also for XML and TOML.
- **dasel**: one way of asking for YAML, JSON, TOML, XML, CSV and more, and it converts between them. It chooses one of several
  documents by its content.
- **[kubectl-slice](https://github.com/patrickdappollonio/kubectl-slice)**: made for Kubernetes. It picks objects by kind and name,
  reads whole folders, and keeps the text of the parts.
- **csplit and cat**: on nearly every Linux, and enough if you only want to cut a file at each `---` and join it again.

confq has one command to take a file apart and one to put it back. With yq you write the expressions for it, as in the examples below.
If a file is already there with other content, confq stops, and yq and kubectl-slice overwrite it. If two parts would get the same file
name, confq stops, kubectl-slice puts both into one file with `---` between them, and yq keeps only the last one without a message. In all
three you can choose other names.

## More numbers

<!-- numbers: more, written by comparison/compare.py -->
| Tool | Other lines changed: half of the files have at most | 9 of 10 files have at most | Next change: only this line |
| --- | --- | --- | --- |
| confq | 0 | 0 | 254 of 254 |
| edikt | 0 | 0 | 254 of 254 |
| fig | 0 | 0 | 254 of 254 |
| stury | 0 | 0 | 254 of 254 |
| yq for the place, then sed | 0 | 0 | 254 of 254 |
| yq-keep | 0 | 0 | 254 of 254 |
| yqr | 0 | 0 | 254 of 254 |
| yaml-rt | 0 | 0 | 253 of 253 |
| yerba | 0 | 0 | 250 of 250 |
| yq twice, then diff and patch | 0 | 0 | 239 of 254 |
| ruamel.yaml, best layout | 0 | 4 | 248 of 253 |
| yq, then diff and patch | 0 | 4 | 224 of 254 |
| yq, best layout | 4 | 24 | 249 of 254 |
| yq | 5 | 41 | 249 of 254 |
| yq (Python) | 5 | 42 | 218 of 234 |
| ruamel.yaml | 17 | 77 | 233 of 251 |
| dasel | 37 | 239 | 243 of 243 |

| Tool | In one of several documents: only this line changed | Set to the same value: same bytes | Read a value |
| --- | --- | --- | --- |
| confq | 25 of 25 | 279 of 279 | 279 of 279 |
| edikt | 25 of 25 | 279 of 279 | 279 of 279 |
| fig | cannot choose one | 254 of 254 | 254 of 254 |
| stury | 25 of 25 | 279 of 279 | 279 of 279 |
| yq for the place, then sed | 25 of 25 | 279 of 279 | - |
| yq-keep | 25 of 25 | 279 of 279 | - |
| yqr | cannot choose one | 254 of 254 | 254 of 254 |
| yaml-rt | 25 of 25 | 278 of 279 | 228 of 279, 49 more in quotes |
| yerba | cannot choose one | 250 of 254 | 237 of 254 |
| yq twice, then diff and patch | 25 of 25 | 279 of 279 | - |
| ruamel.yaml, best layout | 20 of 25 | 215 of 279 | - |
| yq, then diff and patch | 11 of 25 | 229 of 279 | - |
| yq, best layout | 9 of 25 | 67 of 279 | - |
| yq | 2 of 25 | 51 of 279 | 279 of 279 |
| yq (Python) | 8 of 25 | 37 of 279 | 279 of 279 |
| ruamel.yaml | 4 of 25 | 13 of 279 | - |
| dasel | 0 of 25 | 0 of 279 | 270 of 279 |

| Task | Tool | Right | No other line changed | Programs to start |
| --- | --- | --- | --- | --- |
| Compose file into one file for each service, and back | confq | 40 of 40 | 40 of 40 | 2 |
|  | yq | 40 of 40 | 12 of 40 | 2 |
| File with several documents into one file for each, and back | confq | 25 of 25 | 25 of 25 | 2 |
|  | csplit and cat | 25 of 25 | 25 of 25 | 2 |
|  | yq | 25 of 25 | 9 of 25 | 2 |
| One file for each Kubernetes object | confq | 14 of 14 | 14 of 14 | 1 |
|  | kubectl-slice | 14 of 14 | 14 of 14 | 1 |
|  | yq | 14 of 14 | 9 of 14 | 1 |
| Which services have no `restart`? | dasel | 40 of 40 | - | 1 |
|  | edikt | 40 of 40 | - | 1 |
|  | stury | 40 of 40 | - | 1 |
|  | yq | 40 of 40 | - | 1 |
|  | yq (Python) | 40 of 40 | - | 1 |
|  | confq | 40 of 40 | - | 2 |
|  | yaml-rt | 40 of 40 | - | 2 |
|  | yerba | 40 of 40 | - | 2 |
|  | yqr | 40 of 40 | - | 4 |
| Set `restart` at every service | confq | 40 of 40 | 40 of 40 | 1 |
|  | edikt | 40 of 40 | 40 of 40 | 1 |
|  | stury | 40 of 40 | 40 of 40 | 1 |
|  | yq-keep | 40 of 40 | 40 of 40 | 1 |
|  | yq writes for sed | 40 of 40 | 40 of 40 | 2 |
|  | yaml-rt | 40 of 40 | 40 of 40 | 3 |
|  | yerba | 40 of 40 | 40 of 40 | 3 |
|  | yq | 40 of 40 | 12 of 40 | 1 |
|  | yq (Python) | 40 of 40 | 3 of 40 | 1 |
|  | dasel | 40 of 40 | 0 of 40 | 2 |

| Time to change one value | 54 lines | 2,780 lines | 77,392 lines | 206,202 lines | 286,102 lines |
| --- | --- | --- | --- | --- | --- |
| fig | 1.2 ms (1.2 ms to 1.5 ms) | 3.4 ms (3.3 ms to 3.6 ms) | cannot choose the document | refused | refused |
| yaml-rt | 1.6 ms (1.5 ms to 2.9 ms) | 3.5 ms (3.5 ms to 3.6 ms) | 94 ms (92 ms to 94 ms) | 230 ms (230 ms to 237 ms) | 301 ms (299 ms to 305 ms) |
| edikt | 1.7 ms (1.7 ms to 228 ms) | 8.5 ms (8.4 ms to 83 ms) | 281 ms (273 ms to 348 ms) | 909 ms (902 ms to 970 ms) | 1.4 s (1.3 s to 1.5 s) |
| yerba | 1.8 ms (1.8 ms to 2.9 ms) | 7.9 ms (7.8 ms to 8.2 ms) | cannot choose the document | 965 ms (951 ms to 975 ms) | 1.4 s (1.4 s to 1.4 s) |
| stury | 1.9 ms (1.9 ms to 2.0 ms) | 3.2 ms (3.1 ms to 12 ms) | 49 ms (48 ms to 49 ms) | 98 ms (98 ms to 115 ms) | 135 ms (134 ms to 135 ms) |
| yqr | 1.9 ms (1.8 ms to 154 ms) | 11 ms (11 ms to 206 ms) | cannot choose the document | refused | refused |
| confq | 2.8 ms (2.7 ms to 368 ms) | 11 ms (10 ms to 11 ms) | 234 ms (228 ms to 239 ms) | 551 ms (550 ms to 554 ms) | 828 ms (821 ms to 832 ms) |
| dasel | 3.6 ms (3.3 ms to 3.8 ms) | 13 ms (13 ms to 14 ms) | 328 ms (327 ms to 328 ms) | 1.2 s (1.1 s to 1.2 s), right for YAML 1.2 | 1.6 s (1.6 s to 1.7 s), right for YAML 1.2 |
| yq | 4.3 ms (4.0 ms to 4.6 ms) | 13 ms (13 ms to 14 ms) | 260 ms (257 ms to 262 ms) | 942 ms (938 ms to 946 ms) | 1.4 s (1.4 s to 1.4 s) |
| yq, then diff and patch | 5.8 ms (5.5 ms to 6.6 ms) | 16 ms (15 ms to 16 ms) | 309 ms (291 ms to 311 ms) | 1.0 s (1.0 s to 1.1 s) | 1.5 s (1.5 s to 1.6 s) |
| yq for the place, then sed | 6.6 ms (6.3 ms to 739 ms) | 11 ms (11 ms to 12 ms) | 131 ms (131 ms to 132 ms) | 405 ms (405 ms to 410 ms) | 558 ms (553 ms to 562 ms) |
| yq twice, then diff and patch | 9.4 ms (9.0 ms to 9.9 ms) | 28 ms (27 ms to 85 ms) | 534 ms (531 ms to 542 ms), wrong | refused | 2.9 s (2.9 s to 3.0 s) |
| ruamel.yaml, best layout | 40 ms (39 ms to 41 ms) | 213 ms (211 ms to 232 ms) | 7.6 s (7.6 s to 7.7 s) | 28 s (one run) | 39 s (one run) |
| yq-keep | 42 ms (41 ms to 44 ms) | 93 ms (92 ms to 94 ms) | 59 s (one run) | over 120 s | over 120 s |
| yq (Python) | 52 ms (51 ms to 236 ms) | 182 ms (181 ms to 183 ms) | 5.2 s (5.2 s to 5.3 s) | 16 s (16 s to 16 s), right for YAML 1.2 | 23 s (one run), right for YAML 1.2 |

The rows with sed and patch start several programs with bash. bash alone takes 1.3 ms of that.

| Computing time and memory | 54 lines | 2,780 lines | 77,392 lines | 206,202 lines | 286,102 lines |
| --- | --- | --- | --- | --- | --- |
| fig | 1.1 ms, 4.1 MB | 3.2 ms, 5.5 MB | cannot choose the document | refused | refused |
| yaml-rt | 1.1 ms, 2.2 MB | 3.0 ms, 3.2 MB | 77 ms, 43 MB | 201 ms, 103 MB | 262 ms, 144 MB |
| edikt | 1.3 ms, 2.7 MB | 8.0 ms, 4.3 MB | 257 ms, 72 MB | 880 ms, 205 MB | 1.4 s, 307 MB |
| yerba | 1.6 ms, 5.1 MB | 7.7 ms, 6.7 MB | cannot choose the document | 950 ms, 203 MB | 1.4 s, 291 MB |
| stury | 1.4 ms, 16 MB | 2.5 ms, 16 MB | 34 ms, 30 MB | 68 ms, 46 MB | 96 ms, 57 MB |
| yqr | 1.4 ms, 2.8 MB | 11 ms, 4.6 MB | cannot choose the document | refused | refused |
| confq | 2.0 ms, 9.8 MB | 11 ms, 11 MB | 261 ms, 49 MB | 660 ms, 119 MB | 982 ms, 165 MB |
| dasel | 3.9 ms, 13 MB | 17 ms, 18 MB | 559 ms, 97 MB | 1.8 s, 540 MB | 2.6 s, 812 MB |
| yq | 4.5 ms, 15 MB | 19 ms, 22 MB | 393 ms, 66 MB | 1.6 s, 683 MB | 2.2 s, 1125 MB |
| yq, then diff and patch | 7.9 ms, 16 MB | 22 ms, 21 MB | 436 ms, 58 MB | 1.7 s, 746 MB | 2.3 s, 1127 MB |
| yq for the place, then sed | 6.9 ms, 15 MB | 13 ms, 18 MB | 169 ms, 30 MB | 562 ms, 192 MB | 740 ms, 266 MB |
| yq twice, then diff and patch | 12 ms, 15 MB | 39 ms, 22 MB | 807 ms, 59 MB | refused | 4.6 s, 1216 MB |
| ruamel.yaml, best layout | 39 ms, 14 MB | 213 ms, 18 MB | 7.6 s, 78 MB | 27 s, 470 MB | 39 s, 692 MB |
| yq-keep | 44 ms, 16 MB | 110 ms, 22 MB | 59 s, 111 MB | over 120 s | over 120 s |
| yq (Python) | 53 ms, 18 MB | 185 ms, 21 MB | 5.2 s, 66 MB | 16 s, 259 MB | 23 s, 379 MB |

<details><summary>One example of every command</summary>

In the commands that change or read one value, f.yml is [coollabsio/coolify/templates/compose/chroma.yaml](https://github.com/coollabsio/coolify/blob/c7834a0c050871e89dbb89a9b265768973da71b2/templates/compose/chroma.yaml). A script writes the paths
so that they fit every key. By hand, a short path such as `.services.web.image` is enough for nearly all tools.
python-yq is yq (Python), and ruamel_set.py is in [comparison](../comparison/ruamel_set.py).

```text
# change: confq
confq set --text -- f.yml /services/chromadb/volumes/0 chroma-data:/data-new

# change: yq
NEW=chroma-data:/data-new yq -i '(.["services"]["chromadb"]["volumes"][0]) = strenv(NEW)' f.yml

# change: yq, best layout
NEW=chroma-data:/data-new yq -i -I2 '(.["services"]["chromadb"]["volumes"][0]) = strenv(NEW)' f.yml

# change: yq for the place, then sed
at=($(yq '.["services"]["chromadb"]["volumes"][0] | (line, column - 1)' f.yml)) && sed -i "${at[0]}"'s|^\(.\{'"${at[1]}"'\}\)chroma-data:/data|\1chroma-data:/data-new|' f.yml

# change: yq-keep
NEW=chroma-data:/data-new yq-keep '(.["services"]["chromadb"]["volumes"][0]) = strenv(NEW)' f.yml

# change: yq, then diff and patch
NEW=chroma-data:/data-new yq -I2 '(.["services"]["chromadb"]["volumes"][0]) = strenv(NEW)' f.yml | diff -Bw f.yml - | patch -s --no-backup-if-mismatch f.yml

# change: yq twice, then diff and patch
NEW=chroma-data:/data-new yq -I2 '(.["services"]["chromadb"]["volumes"][0]) = strenv(NEW)' f.yml > new.yml && yq -I2 . f.yml | diff -B - new.yml | patch -s --no-backup-if-mismatch f.yml

# change: yqr
yqr -i '.["services"]["chromadb"]["volumes"][0] = "chroma-data:/data-new"' f.yml

# change: edikt
edikt -i '.["services"]["chromadb"]["volumes"][0] = "chroma-data:/data-new"' f.yml

# change: fig
fig set --string -- f.yml '["services"]["chromadb"]["volumes"][0]' chroma-data:/data-new

# change: stury
stury edit -i '.["services"]["chromadb"]["volumes"][0] = "chroma-data:/data-new"' f.yml

# change: yaml-rt
yaml-rt replace -i --value=chroma-data:/data-new -- /services/chromadb/volumes/0 f.yml

# change: yerba
yerba set -- f.yml 'services.chromadb.volumes[0]' chroma-data:/data-new

# change: yq (Python)
python-yq -i -Y -w 0 --yml-out-ver 1.2 '.["services"]["chromadb"]["volumes"][0] = "chroma-data:/data-new"' f.yml

# change: ruamel.yaml
ruamel_set.py f.yml 0 '["services", "chromadb", "volumes", 0]' '"chroma-data:/data-new"'

# change: ruamel.yaml, best layout
ruamel_set.py f.yml 0 '["services", "chromadb", "volumes", 0]' '"chroma-data:/data-new"' 2 2

# change: dasel
dasel -i yaml --root '$this["services"]["chromadb"]["volumes"][0] = "chroma-data:/data-new"' < f.yml > new.yml && mv new.yml f.yml

# read: confq
confq get -- f.yml /services/chromadb/volumes/0

# read: yq
yq '.["services"]["chromadb"]["volumes"][0]' f.yml

# read: yqr
yqr -r '.["services"]["chromadb"]["volumes"][0]' f.yml

# read: edikt
edikt -r '.["services"]["chromadb"]["volumes"][0]' f.yml

# read: fig
fig get -- f.yml '["services"]["chromadb"]["volumes"][0]'

# read: stury
stury -r '.["services"]["chromadb"]["volumes"][0]' f.yml

# read: yaml-rt
yaml-rt get -- /services/chromadb/volumes/0 f.yml

# read: yerba
yerba get --raw -- f.yml 'services.chromadb.volumes[0]'

# read: yq (Python)
python-yq -r '.["services"]["chromadb"]["volumes"][0]' f.yml

# read: dasel
dasel -i yaml -o plain '$this["services"]["chromadb"]["volumes"][0]' < f.yml

# Compose file into one file for each service, and back: confq
confq split f.yml --at services -o parts && confq combine parts --into f.yml --at services

# Compose file into one file for each service, and back: yq
yq -s '"parts/" + (.services | keys | .[0]) + ".yml"' 'explode(.) | .services[] | {"services": {key: .}}' f.yml && yq ea -i -I2 '. as $part ireduce ({}; . * $part)' f.yml parts/*.yml

# Which services have no `restart`?: confq
confq get --path f.yml 'services[*]' --without 'services[*].restart' | sed 's/^services\.//'

# Which services have no `restart`?: yq
yq '.services[] | select(has("restart") | not) | key' f.yml

# Which services have no `restart`?: yq (Python)
python-yq -r '.services | to_entries | .[] | select(.value.restart == null) | .key' f.yml

# Which services have no `restart`?: stury
stury -r '.services | to_entries | .[] | select(.value | has("restart") | not) | .key' f.yml

# Which services have no `restart`?: edikt
edikt '.services | to_entries | .[] | select(.value | has("restart") | not) | .key' f.yml

# Which services have no `restart`?: yaml-rt
yaml-rt query '$.services[?!@.restart]' f.yml | grep -oP '^"/services/\K[^"]*'

# Which services have no `restart`?: yerba
yerba get f.yml 'services.*' --condition ".restart not_contains ''" --select '.*' --raw | grep -oP '"__selector":"services\.\K[^"]*'

# Which services have no `restart`?: yqr
paste <(yqr -r '.services | to_entries[] | .key' f.yml) <(yqr -r '.services[].restart' f.yml) | awk '$2 == "null" { print $1 }'

# Which services have no `restart`?: dasel
dasel -i yaml -o plain 'services.entries().filter(value.has("restart") == false).map(key).join("\n")' < f.yml

# Set `restart` at every service: confq
confq set f.yml 'services[*].restart' unless-stopped

# Set `restart` at every service: yq
yq -i -I2 '.services[].restart = "unless-stopped"' f.yml

# Set `restart` at every service: yq writes for sed
yq '.services[] | ((select(has("restart")) | .restart | (line | tostring) + "s/: .*/: unless-stopped/"), (select(has("restart") | not) | (line | tostring) + "i\\" + (" " * (column - 1)) + "restart: unless-stopped"))' f.yml | sed -i -f - f.yml

# Set `restart` at every service: yq-keep
yq-keep '.services[].restart = "unless-stopped"' f.yml

# Set `restart` at every service: yq (Python)
python-yq -i -Y -w 0 '(.services[] | select(type == "object")).restart = "unless-stopped"' f.yml

# Set `restart` at every service: stury
stury edit -i '.services[].restart = "unless-stopped"' f.yml

# Set `restart` at every service: edikt
edikt -i '(.services | .[]).restart = "unless-stopped"' f.yml

# Set `restart` at every service: yaml-rt
yaml-rt query '$.services[*]' f.yml | sed -n 's|^"\(/services/[^"]*\)": .*|- {op: add, path: "\1/restart", value: unless-stopped}|p' > patch.yml && yaml-rt patch -i --patch-file patch.yml f.yml

# Set `restart` at every service: yerba
yerba get f.yml 'services.*' --select '.*' --raw | sed "s|.*\"__selector\":\"\([^\"]*\)\".*|- insert: {selector: \1.restart, value: unless-stopped, condition: \".restart not_contains ''\"}\n- set: {selector: \1.restart, value: unless-stopped}|; 1s|^|pipeline:\n|" > Yerbafile && yerba apply f.yml

# Set `restart` at every service: dasel
dasel -i yaml --root 'services = services.mapValues({$this..., "restart": "unless-stopped"})' < f.yml > new.yml && mv new.yml f.yml

# File with several documents into one file for each, and back: confq
confq split f.yml -o parts && confq combine parts --into f.yml

# File with several documents into one file for each, and back: yq
yq -I2 -c -s '"parts/" + ($index + 1000 | tostring) + ".yml"' f.yml && yq -I2 -c '.' parts/*.yml > f.yml

# File with several documents into one file for each, and back: csplit and cat
csplit -s -z -n 4 -f part- f.yml '/^---/' '{*}' && cat part-* > f.yml

# One file for each Kubernetes object: confq
confq split f.yml -o parts

# One file for each Kubernetes object: yq
yq -I2 -c --no-doc -s '"parts/" + .kind + "-" + .metadata.name' f.yml

# One file for each Kubernetes object: kubectl-slice
kubectl-slice -f f.yml -o parts
```

</details>
<!-- end of numbers -->

- **Next change**: another change in the file that the tool wrote itself.
- **Programs to start**: all programs in the command, also mv. The run counts them. A program that a tool starts by itself does not
  count.
- **confq** prints `services.web`, and sed makes `web` of it.
- **yq writes for sed**: this is wrong for a service with an anchor or in `{ }`, and a comment behind the old value is lost.
- **yqr and fig** are not in the last task. They add a key in one place at a time, so they need one start for each service. fig is not in
  the question before it either, because it has no conditions.
- **The first three tasks** only have tools that write several files by themselves. The others were not tried there.
- **-**: not measured, or nothing to count.

## How it was measured

Measured is version 1.7.1 of confq.

This comparison is made by the project of confq. If a tool is not used well here, please
[tell us](https://github.com/mekkyz/confq/issues), above all if you know a better way with yq.

- **Repositories**: the first 30 on GitHub for each of the topics docker-compose, kubernetes, github-actions, openapi, helm-charts,
  ansible and home-assistant-config, in the order of their stars on 2026-12-22. Left out are archived ones, those without an MIT,
  Apache, BSD or similar licence, those with fewer than 10 files of the kind, one that is too large for the list of files on GitHub,
  and those that confq was tested with before. This was done once and is not a part of the script, and there is no list of those left out.
- **YAML files**: 40 of each kind and at most 20 from one repository. So they come from only 17 repositories, two or three for each kind, and
  all 40 OpenAPI files are test files of two projects. They have at least 20 lines, PyYAML can read them, and they are in no folder such as
  `testdata` or `vendor`. A checksum picks them, not a person. [The list](../comparison/files.json) has every file with its commit. Only
  the three very large ones, which are there for the times of the complete run, are chosen by hand.
- **JSON files**: the repositories of the most popular packages on npm with the keyword `typescript` on 2026-12-25, 553 on GitHub, with a
  licence as above. This list was made once too. The checksum picks at most two files of a kind from each, with at least 10 lines and at
  least one comment. After 55 repositories there were 40 `tsconfig.json`, also with names such as `tsconfig.base.json`. All 553 together
  have only 28 `.vscode/settings.json` that fit.
- **Values**: the checksum also picks the value. In the first table it is a whole number or a text of at most 100 characters without
  a line break. Block texts and long texts have their own table. Left out are values that an alias repeats in another place, values
  below a key that is no text, such as `200` or `on`, and templates with `{{ }}` outside of quotes.
- **The change**: a text gets `-new` at its end, a number gets 1 more. So no new value needs quotes that the old one did not need. Other
  new values are not measured.
- **Data right**: PyYAML reads the file before and after, once by the rules of YAML 1.1 and once by those of YAML 1.2. The order of
  keys does not count, and an alias counts as the value that it stands for. JSON with comments is read by a small reader in the script.
- **Other lines**: the lines that are gone and the lines that are new, without those of the value. The larger of the two numbers
  counts.
- **Times**: from the start of the program to its end, with the file already in memory. For ruamel.yaml and yq (Python) this includes
  the start of Python. yq uses several processors, so its computing time can be longer than the time you wait. A difference of less
  than about 1.5 times means nothing.
- **Times with diff and patch**: the first way has `yq -I2 -c` and `diff -B`, because that is right for all timed files. For yq twice, no
  layout is right for all of them. It has `yq -I2`, and the table says where that goes wrong.
- **Memory**: that of the largest single program. Programs that run at the same time need more together, such as yq with diff and
  patch, or yq (Python) with the jq that it starts.
- **Not measured**: Windows, macOS, files with Windows line ends, deleting and renaming keys, adding keys other than `restart`, and other
  tools, such as [yamlpath](https://pypi.org/project/yamlpath/), the Rust library [yamlpatch](https://crates.io/crates/yamlpatch) and, for
  JSON with comments, the JavaScript library [jsonc-parser](https://www.npmjs.com/package/jsonc-parser).

[All versions and checksums](../comparison/tools.json)

## Run it again

You need Linux on x86_64, Python 3.12, and the programs patch and time (`apt install patch time`). The tools and the files are
downloaded into `target/comparison`. Start in a copy of the project (`git clone https://github.com/mekkyz/confq`):

<!-- not run: downloads all tools and takes a while -->
```sh
python3.12 comparison/compare.py               # some of the files, a few minutes
python3.12 comparison/compare.py --complete    # all files, a quarter of an hour or more
python3.12 comparison/compare.py --write-page target/comparison/results.json
```

The last line writes the numbers into `docs/comparison.md`. `target/comparison/results.json` has the command and the result for every
file. `--choose --seed TEXT` picks other files and values from the same repositories, and the next run measures them. With
`--with confq=target/release/confq` you measure a program of your own, but its numbers never go into the page.

Without `python3.12`, [uv](https://docs.astral.sh/uv/) can get it: `uv run --no-project --python 3.12 comparison/compare.py`.
