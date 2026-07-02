# Why not yq?

Use [yq](https://github.com/mikefarah/yq) if you want to ask questions about a file, calculate, put maps together or convert: it
has a whole language for that, and confq has none. Use confq if you change files that people read, or take them apart and put them back.

When yq writes a file, most blank lines are gone and the indentation can change. confq leaves every other line as it is. It is not the
only one: [edikt](https://github.com/jhheider/edikt), [fig](https://github.com/diaryx-org/fig),
[stury](https://github.com/filip-41/stury), [yaml-rt](https://github.com/hdevalke/yaml-rt),
[yerba](https://github.com/marcoroth/yerba) and [yqr](https://github.com/zoosky/yqr) also change only the value,
[yq-keep](https://github.com/Jwrede/yq-keep) does that for every expression of yq, and yq itself can do it together with sed. For large
files, stury and yaml-rt are several times as fast as confq, and yq with sed about twice as fast.

## Change one value

Real files from Docker Compose, Kubernetes, GitHub Actions, OpenAPI, Helm, Ansible and Home Assistant, one value in each:

<!-- numbers: change, written by comparison/compare.py -->
| Tool | Data right | Only this line changed | Files that lost blank lines | Files with comments lost or moved |
| --- | --- | --- | --- | --- |
| confq | 249 of 249 | 249 of 249 | 0 of 185 | 0 of 161 |
| fig | 249 of 249 | 249 of 249 | 0 of 185 | 0 of 161 |
| stury | 249 of 249 | 249 of 249 | 0 of 185 | 0 of 161 |
| yq for the place, then sed | 249 of 249 | 249 of 249 | 0 of 185 | 0 of 161 |
| yqr | 249 of 249 | 249 of 249 | 0 of 185 | 0 of 161 |
| edikt | 248 of 249 | 248 of 249 | 0 of 185 | 0 of 161 |
| yaml-rt | 247 of 249 | 247 of 249 | 0 of 183 | 0 of 159 |
| yerba | 247 of 249 | 247 of 249 | 0 of 183 | 0 of 160 |
| yq-keep | 247 of 249 | 247 of 249 | 0 of 184 | 0 of 160 |
| yq twice, then diff and patch | 235 of 249 | 235 of 249 | 0 of 178 | 0 of 155 |
| ruamel.yaml, best layout | 249 of 249 | 193 of 249 | 2 of 185 | 2 of 161 |
| yq, then diff and patch | 249 of 249 | 171 of 249 | 49 of 185 | 1 of 161 |
| yq, best layout | 249 of 249 | 50 of 249 | 176 of 185 | 1 of 161 |
| yq | 249 of 249 | 44 of 249 | 176 of 185 | 1 of 161 |
| yq (Python) | 230 of 249 | 31 of 249 | 185 of 185 | 46 of 161 |
| ruamel.yaml | 226 of 249, 23 more for YAML 1.2 only | 11 of 249 | 2 of 185 | 2 of 161 |
| dasel | 242 of 249 | 0 of 249 | 184 of 184 | 160 of 160 |

The complete run, 2026-12-25, a GitHub machine with 4 processors: 278 files, 249 with one document in this table and 29 with several further below. 2 of the 280 files are left out, because they are templates or have no value that fits.
<!-- end of numbers -->

The last two columns count the files that have blank lines or comments and that the tool could change. A difference of one or two files
depends on the choice of the files. Tools with the same result stand in the order of their names, and the next tables keep this order.

- **confq**: a new text that itself stands in quotes loses them, so `'"hi"'` becomes hi, and a note says so. `--text` keeps them,
  and the commands here have it.
- **yq for the place, then sed**: yq gives the line and the column, and sed changes the text there. For a text over several lines, sed adds
  to the last one. You write another command for each kind of text, and nothing checks the result. With an anchor or a tag before the
  value, nothing changes and there is no message.
- **yq-keep** is a Python script by another author. It puts the change into the original lines and stops if the data is not the same as
  that of yq. For files with tens of thousands of lines it takes minutes.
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
  that one drops all comments. Where the data is wrong, there was mostly a line with only `#` before an item of a list, and it wrote an
  item such as `__yq_comment_before_0___` into the list. It also turns keys such as 200 into texts, and writes copies in place of aliases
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
| confq | 80 of 80 | 80 of 80 | 80 of 80 | 40 of 40 | 40 of 40 | 40 of 40 |
| fig | 80 of 80 | 67 of 80 | 61 of 80 | 40 of 40 | 40 of 40 | 35 of 40 |
| stury | 80 of 80 | 80 of 80 | 66 of 80 | 40 of 40 | 40 of 40 | 35 of 40 |
| yq for the place, then sed | 80 of 80 | 80 of 80 | 80 of 80 | 40 of 40 | 40 of 40 | 40 of 40 |
| yqr | 42 of 80 | 42 of 80 | 24 of 80 | 40 of 40 | 40 of 40 | 34 of 40 |
| edikt | 80 of 80 | 80 of 80 | 72 of 80 | 35 of 40 | 35 of 40 | 35 of 40 |
| yaml-rt | 80 of 80 | 79 of 80 | 79 of 80 | 40 of 40 | 40 of 40 | 35 of 40 |
| yerba | 68 of 80 | 68 of 80 | 68 of 80 | 40 of 40 | 40 of 40 | 40 of 40 |
| yq-keep | 80 of 80 | 80 of 80 | 66 of 80 | 40 of 40 | 39 of 40 | 34 of 40 |
| yq twice, then diff and patch | 60 of 80 | 60 of 80 | 60 of 80 | 34 of 40 | 34 of 40 | 34 of 40 |
| ruamel.yaml, best layout | 80 of 80 | 64 of 80 | 64 of 80 | 40 of 40 | 29 of 40 | 28 of 40 |
| yq, then diff and patch | 80 of 80 | 53 of 80 | 45 of 80 | 40 of 40 | 27 of 40 | 26 of 40 |
| yq, best layout | 80 of 80 | 10 of 80 | 9 of 80 | 40 of 40 | 4 of 40 | 3 of 40 |
| yq | 80 of 80 | 8 of 80 | 7 of 80 | 40 of 40 | 3 of 40 | 3 of 40 |
| yq (Python) | 71 of 80 | 8 of 80 | 7 of 80 | 39 of 40 | 1 of 40 | 1 of 40 |
| ruamel.yaml | 67 of 80, 13 more for YAML 1.2 only | 8 of 80 | 7 of 80 | 37 of 40, 3 more for YAML 1.2 only | 0 of 40 | 0 of 40 |
| dasel | 79 of 80 | 0 of 80 | 0 of 80 | 39 of 40 | 0 of 40 | 0 of 40 |

80 files with a block text and 40 with a long text, each with one document. 5 of the long texts stand on several lines.
<!-- end of numbers -->

yaml-rt, yerba and fig get a block text the way it stands in the file, with `|` or `>`, and yerba gets a long text so too. The other tools
only get the text and choose the way of writing themselves. confq keeps the way that is there.

yqr refuses a block text if one of its lines starts with a space. edikt cannot change a long text over several lines in its place.

## JSON with comments

Real `tsconfig.json` files and settings of VS Code, all of them with comments, one value in each, and counted as above:

<!-- numbers: json, written by comparison/compare.py -->
| Tool | Data right | Only this line changed | Files that lost blank lines | Files with comments lost or moved |
| --- | --- | --- | --- | --- |
| confq | 68 of 68 | 68 of 68 | 0 of 19 | 0 of 68 |
| edikt | 68 of 68 | 68 of 68 | 0 of 19 | 0 of 68 |
| fig | 68 of 68 | 68 of 68 | 0 of 19 | 0 of 68 |
| stury | 68 of 68 | 68 of 68 | 0 of 19 | 0 of 68 |
| dasel | 0 of 68 | 0 of 68 | - | - |
| jq | 0 of 68 | 0 of 68 | - | - |
| yq | 0 of 68 | 0 of 68 | - | - |

68 files with comments: 40 `tsconfig.json` and 28 `.vscode/settings.json`.

<details><summary>One example of every command</summary>

The file is [sindresorhus/type-fest/tsconfig.json](https://github.com/sindresorhus/type-fest/blob/3e079170b4a928a045d02d10af7a1c5c8c044f2c/tsconfig.json).

```text
# confq
confq set --text -- tsconfig.json /include/1 'source/**/*.d.ts-new'

# edikt
edikt -i '.["include"][1] = "source/**/*.d.ts-new"' tsconfig.json

# fig
fig set --lang jsonc --string -- tsconfig.json '["include"][1]' 'source/**/*.d.ts-new'

# stury
stury edit -i --from jsonc '.["include"][1] = "source/**/*.d.ts-new"' tsconfig.json

# yq
NEW='source/**/*.d.ts-new' yq -i '.["include"][1] = strenv(NEW)' tsconfig.json

# jq
jq '.["include"][1] = "source/**/*.d.ts-new"' < tsconfig.json > new.yml && mv new.yml tsconfig.json

# dasel
dasel -i json --root '$this["include"][1] = "source/**/*.d.ts-new"' < tsconfig.json > new.yml && mv new.yml tsconfig.json
```

</details>
<!-- end of numbers -->

- **yq, jq and dasel** refuse a JSON file with a comment.
- **edikt, fig and stury** change only the value too. If you use one of them already, you do not need confq for this.
- **fig and stury** read a `.json` file as JSON without comments, so they need `--lang jsonc` and `--from jsonc`. If there is a comma
  behind the last entry, fig needs `--lang json5`. edikt and confq see it themselves.

## Where the other tools are better

confq only knows YAML and JSON, and no XML, TOML, INI or CSV. It converts nothing, except that `get --format json` prints a value of a YAML
file as JSON. It has no language for expressions: `--where` can ask if a value is there or if it is a certain one, but confq cannot
calculate, compare numbers or put maps together. It has no command for comments either, so you change them in an editor. For all of that,
take one of these:

- **yq**: conditions, regular expressions, calculating, sorting, merging, and converting between YAML, JSON, XML, TOML, CSV and more. It is
  also older and much more widely used. Once yq has written a file, the next change hardly touches other lines. So if everybody in a project
  uses yq, its layout is no problem. With sed for the change, it is about twice as fast as confq for the three largest files.
- **yq-keep**: every expression of yq, and it leaves the other lines as they are.
- **edikt**: changes a value like confq, and also does it in TOML, INI, KDL and `.env` files. It converts between them,
  has conditions, calculates, and changes and adds comments. It needs less memory than confq for small files.
- **fig**: changes a value like confq, also in JSON5, TOML, INI, `.env` and plist files. It adds and changes comments, and converts between
  these kinds with the comments. For files with thousands of lines it is faster than confq, and it needs less memory. It refuses YAML files
  with several documents, and here it also refused the two very large ones with one document.
- **stury**: changes one value or many like confq. It asks with the language of jq, SQL, JSONPath and others, also in TOML, XML, HTML, CSV,
  Parquet and Excel files, and converts between them. It changes comments, merges three versions of a file like `confq merge`, and chooses
  one of several documents by its content. For files with thousands of lines it is several times as fast as confq. It needs more memory
  than confq for small files and much less for very large ones.
- **yaml-rt**: changes one value or many like confq, and finds them with JSONPath. For files with thousands of lines it is about four
  times as fast as confq. It also needs less memory.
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
| confq | 0 | 0 | 249 of 249 |
| fig | 0 | 0 | 249 of 249 |
| stury | 0 | 0 | 249 of 249 |
| yq for the place, then sed | 0 | 0 | 249 of 249 |
| yqr | 0 | 0 | 249 of 249 |
| edikt | 0 | 0 | 248 of 248 |
| yaml-rt | 0 | 0 | 247 of 247 |
| yerba | 0 | 0 | 247 of 247 |
| yq-keep | 0 | 0 | 247 of 249 |
| yq twice, then diff and patch | 0 | 0 | 235 of 249 |
| ruamel.yaml, best layout | 0 | 5 | 243 of 249 |
| yq, then diff and patch | 0 | 4 | 208 of 249 |
| yq, best layout | 4 | 20 | 246 of 249 |
| yq | 5 | 41 | 246 of 249 |
| yq (Python) | 6 | 35 | 214 of 230 |
| ruamel.yaml | 19 | 78 | 234 of 249 |
| dasel | 41 | 220 | 242 of 242 |

| Tool | In one of several documents: only this line changed | Set to the same value: same bytes | Read a value |
| --- | --- | --- | --- |
| confq | 29 of 29 | 278 of 278 | 278 of 278 |
| fig | cannot choose one | 247 of 249 | 249 of 249 |
| stury | 29 of 29 | 276 of 278 | 278 of 278 |
| yq for the place, then sed | 29 of 29 | 278 of 278 | - |
| yqr | cannot choose one | 249 of 249 | 249 of 249 |
| edikt | 29 of 29 | 275 of 278 | 278 of 278 |
| yaml-rt | 29 of 29 | 275 of 278 | 231 of 278, 44 more in quotes |
| yerba | cannot choose one | 245 of 249 | 241 of 249 |
| yq-keep | 29 of 29 | 278 of 278 | - |
| yq twice, then diff and patch | 29 of 29 | 278 of 278 | - |
| ruamel.yaml, best layout | 26 of 29 | 216 of 278 | - |
| yq, then diff and patch | 11 of 29 | 221 of 278 | - |
| yq, best layout | 9 of 29 | 59 of 278 | - |
| yq | 0 of 29 | 44 of 278 | 278 of 278 |
| yq (Python) | 4 of 29 | 35 of 278 | 278 of 278 |
| ruamel.yaml | 4 of 29 | 15 of 278 | - |
| dasel | 0 of 29 | 0 of 278 | 274 of 278 |

| Task | Tool | Right | No other line changed | Programs to start |
| --- | --- | --- | --- | --- |
| Compose file into one file for each service, and back | confq | 40 of 40 | 40 of 40 | 2 |
|  | yq | 40 of 40 | 7 of 40 | 2 |
| File with several documents into one file for each, and back | confq | 29 of 29 | 29 of 29 | 2 |
|  | csplit and cat | 29 of 29 | 29 of 29 | 2 |
|  | yq | 29 of 29 | 9 of 29 | 2 |
| One file for each Kubernetes object | confq | 13 of 13 | 13 of 13 | 1 |
|  | kubectl-slice | 13 of 13 | 13 of 13 | 1 |
|  | yq | 13 of 13 | 11 of 13 | 1 |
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
|  | yq | 40 of 40 | 7 of 40 | 1 |
|  | yq (Python) | 40 of 40 | 3 of 40 | 1 |
|  | dasel | 40 of 40 | 0 of 40 | 2 |

| Time to change one value | 55 lines | 2,780 lines | 77,392 lines | 206,202 lines | 286,102 lines |
| --- | --- | --- | --- | --- | --- |
| fig | 1.4 ms (1.4 ms to 1.5 ms) | 3.9 ms (3.9 ms to 3.9 ms) | cannot choose the document | refused | refused |
| yaml-rt | 1.7 ms (1.6 ms to 2.2 ms) | 4.1 ms (4.0 ms to 4.2 ms) | 96 ms (96 ms to 97 ms) | 251 ms (248 ms to 252 ms) | 327 ms (327 ms to 329 ms) |
| edikt | 1.9 ms (1.9 ms to 5.3 ms) | 10 ms (10 ms to 10 ms) | 310 ms (307 ms to 310 ms) | 1.0 s (1.0 s to 1.1 s) | 1.5 s (1.5 s to 1.6 s) |
| stury | 2.2 ms (2.1 ms to 5.2 ms) | 3.4 ms (3.3 ms to 3.7 ms) | 42 ms (42 ms to 42 ms) | 90 ms (90 ms to 90 ms) | 123 ms (123 ms to 124 ms) |
| yqr | 2.2 ms (2.1 ms to 2.6 ms) | 13 ms (13 ms to 14 ms) | cannot choose the document | refused | refused |
| confq | 2.8 ms (2.6 ms to 3.8 ms) | 15 ms (15 ms to 16 ms) | 399 ms (399 ms to 405 ms) | 1.0 s (1.0 s to 1.0 s) | 1.5 s (1.4 s to 1.5 s) |
| dasel | 4.1 ms (3.8 ms to 4.8 ms) | 17 ms (16 ms to 18 ms) | 431 ms (418 ms to 444 ms) | 1.4 s (1.4 s to 1.4 s), right for YAML 1.2 | 2.1 s (2.1 s to 2.2 s), right for YAML 1.2 |
| yq | 5.0 ms (4.7 ms to 5.7 ms) | 17 ms (16 ms to 18 ms) | 356 ms (345 ms to 366 ms) | 1.2 s (1.2 s to 1.2 s) | 1.7 s (1.7 s to 1.8 s) |
| yq, then diff and patch | 7.2 ms (6.5 ms to 9.2 ms) | 19 ms (19 ms to 20 ms) | 387 ms (380 ms to 428 ms) | 1.3 s (1.3 s to 1.6 s) | 1.9 s (1.9 s to 1.9 s) |
| yq for the place, then sed | 8.0 ms (7.5 ms to 11 ms) | 13 ms (13 ms to 14 ms) | 168 ms (166 ms to 168 ms) | 504 ms (489 ms to 509 ms) | 692 ms (688 ms to 699 ms) |
| yq twice, then diff and patch | 11 ms (11 ms to 15 ms) | 35 ms (34 ms to 38 ms), wrong | 715 ms (697 ms to 720 ms), wrong | refused | refused |
| yq-keep | 51 ms (50 ms to 53 ms) | 116 ms (113 ms to 117 ms) | 73 s (one run) | over 120 s | over 120 s |
| ruamel.yaml, best layout | 52 ms (52 ms to 55 ms) | 312 ms (310 ms to 315 ms) | 11 s (11 s to 11 s) | 38 s (one run) | 55 s (one run) |
| yq (Python) | 65 ms (64 ms to 69 ms) | 246 ms (242 ms to 250 ms) | 7.1 s (7.0 s to 7.2 s) | 21 s (one run), right for YAML 1.2 | 30 s (one run), right for YAML 1.2 |
| yerba | refused | 9.1 ms (9.1 ms to 9.3 ms) | cannot choose the document | refused | 1.5 s (1.5 s to 1.5 s) |

The rows with sed and patch start several programs with bash. bash alone takes 1.4 ms of that.

| Computing time and memory | 55 lines | 2,780 lines | 77,392 lines | 206,202 lines | 286,102 lines |
| --- | --- | --- | --- | --- | --- |
| fig | 1.3 ms, 3.9 MB | 3.8 ms, 5.3 MB | cannot choose the document | refused | refused |
| yaml-rt | 1.3 ms, 2.2 MB | 3.6 ms, 3.2 MB | 95 ms, 43 MB | 247 ms, 103 MB | 322 ms, 144 MB |
| edikt | 1.5 ms, 2.7 MB | 9.6 ms, 4.3 MB | 308 ms, 72 MB | 1.0 s, 205 MB | 1.5 s, 307 MB |
| stury | 1.6 ms, 16 MB | 2.8 ms, 17 MB | 41 ms, 30 MB | 87 ms, 46 MB | 118 ms, 57 MB |
| yqr | 1.8 ms, 2.8 MB | 13 ms, 4.6 MB | cannot choose the document | refused | refused |
| confq | 2.1 ms, 7.2 MB | 14 ms, 8.4 MB | 397 ms, 57 MB | 1.0 s, 162 MB | 1.4 s, 235 MB |
| dasel | 4.6 ms, 13 MB | 24 ms, 18 MB | 759 ms, 100 MB | 2.3 s, 511 MB | 3.5 s, 769 MB |
| yq | 5.5 ms, 15 MB | 25 ms, 22 MB | 566 ms, 61 MB | 2.0 s, 696 MB | 2.9 s, 1063 MB |
| yq, then diff and patch | 10 ms, 15 MB | 29 ms, 22 MB | 604 ms, 58 MB | 2.3 s, 671 MB | 3.1 s, 1129 MB |
| yq for the place, then sed | 8.4 ms, 16 MB | 16 ms, 18 MB | 226 ms, 30 MB | 721 ms, 191 MB | 958 ms, 266 MB |
| yq twice, then diff and patch | 15 ms, 15 MB | 52 ms, 22 MB | 1.1 s, 62 MB | refused | refused |
| yq-keep | 54 ms, 16 MB | 139 ms, 22 MB | 73 s, 111 MB | over 120 s | over 120 s |
| ruamel.yaml, best layout | 52 ms, 14 MB | 312 ms, 18 MB | 11 s, 78 MB | 38 s, 470 MB | 55 s, 692 MB |
| yq (Python) | 66 ms, 18 MB | 250 ms, 21 MB | 7.1 s, 67 MB | 21 s, 259 MB | 31 s, 379 MB |
| yerba | refused | 8.9 ms, 6.8 MB | cannot choose the document | refused | 1.5 s, 291 MB |

<details><summary>One example of every command</summary>

In the commands that change or read one value, f.yml is [coollabsio/coolify/templates/compose/martin.yaml](https://github.com/coollabsio/coolify/blob/c7834a0c050871e89dbb89a9b265768973da71b2/templates/compose/martin.yaml). A script writes the paths
so that they fit every key. By hand, a short path such as `.services.web.image` is enough for nearly all tools.
python-yq is yq (Python), and ruamel_set.py is in [comparison](../comparison/ruamel_set.py).

```text
# change: confq
confq set --text -- f.yml /services/postgresql/healthcheck/test/0 CMD-SHELL-new

# change: yq
NEW=CMD-SHELL-new yq -i '(.["services"]["postgresql"]["healthcheck"]["test"][0]) = strenv(NEW)' f.yml

# change: yq, best layout
NEW=CMD-SHELL-new yq -i -I2 '(.["services"]["postgresql"]["healthcheck"]["test"][0]) = strenv(NEW)' f.yml

# change: yq for the place, then sed
at=($(yq '.["services"]["postgresql"]["healthcheck"]["test"][0] | (line, column - 1)' f.yml)) && sed -i "${at[0]}"'s|^\(.\{'"${at[1]}"'\}"\)CMD-SHELL|\1CMD-SHELL-new|' f.yml

# change: yq-keep
NEW=CMD-SHELL-new yq-keep '(.["services"]["postgresql"]["healthcheck"]["test"][0]) = strenv(NEW)' f.yml

# change: yq, then diff and patch
NEW=CMD-SHELL-new yq -I2 '(.["services"]["postgresql"]["healthcheck"]["test"][0]) = strenv(NEW)' f.yml | diff -Bw f.yml - | patch -s --no-backup-if-mismatch f.yml

# change: yq twice, then diff and patch
NEW=CMD-SHELL-new yq -I2 '(.["services"]["postgresql"]["healthcheck"]["test"][0]) = strenv(NEW)' f.yml > new.yml && yq -I2 . f.yml | diff -B - new.yml | patch -s --no-backup-if-mismatch f.yml

# change: yqr
yqr -i '.["services"]["postgresql"]["healthcheck"]["test"][0] = "CMD-SHELL-new"' f.yml

# change: edikt
edikt -i '.["services"]["postgresql"]["healthcheck"]["test"][0] = "CMD-SHELL-new"' f.yml

# change: fig
fig set --string -- f.yml '["services"]["postgresql"]["healthcheck"]["test"][0]' CMD-SHELL-new

# change: stury
stury edit -i '.["services"]["postgresql"]["healthcheck"]["test"][0] = "CMD-SHELL-new"' f.yml

# change: yaml-rt
yaml-rt replace -i '--value="CMD-SHELL-new"' -- /services/postgresql/healthcheck/test/0 f.yml

# change: yerba
yerba set -- f.yml 'services.postgresql.healthcheck.test[0]' CMD-SHELL-new

# change: yq (Python)
python-yq -i -Y -w 0 --yml-out-ver 1.2 '.["services"]["postgresql"]["healthcheck"]["test"][0] = "CMD-SHELL-new"' f.yml

# change: ruamel.yaml
ruamel_set.py f.yml 0 '["services", "postgresql", "healthcheck", "test", 0]' '"CMD-SHELL-new"'

# change: ruamel.yaml, best layout
ruamel_set.py f.yml 0 '["services", "postgresql", "healthcheck", "test", 0]' '"CMD-SHELL-new"' 2 2

# change: dasel
dasel -i yaml --root '$this["services"]["postgresql"]["healthcheck"]["test"][0] = "CMD-SHELL-new"' < f.yml > new.yml && mv new.yml f.yml

# read: confq
confq get -- f.yml /services/postgresql/healthcheck/test/0

# read: yq
yq '.["services"]["postgresql"]["healthcheck"]["test"][0]' f.yml

# read: yqr
yqr -r '.["services"]["postgresql"]["healthcheck"]["test"][0]' f.yml

# read: edikt
edikt -r '.["services"]["postgresql"]["healthcheck"]["test"][0]' f.yml

# read: fig
fig get -- f.yml '["services"]["postgresql"]["healthcheck"]["test"][0]'

# read: stury
stury -r '.["services"]["postgresql"]["healthcheck"]["test"][0]' f.yml

# read: yaml-rt
yaml-rt get -- /services/postgresql/healthcheck/test/0 f.yml

# read: yerba
yerba get --raw -- f.yml 'services.postgresql.healthcheck.test[0]'

# read: yq (Python)
python-yq -r '.["services"]["postgresql"]["healthcheck"]["test"][0]' f.yml

# read: dasel
dasel -i yaml -o plain '$this["services"]["postgresql"]["healthcheck"]["test"][0]' < f.yml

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

Measured is version 1.3.0 of confq, which was called ymlio then.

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
  layout is right for all of them. It has `yq -I2`. With `-I2 -c` it would be right for the file with 206,202 lines, but not for the
  other four.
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
