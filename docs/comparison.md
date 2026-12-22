# Why not yq?

Use [yq](https://github.com/mikefarah/yq) if you want to ask questions about a file, calculate, merge or convert: it has a whole
language for that, and ymlio has none. Use ymlio if you change files that people read, or take them apart and put them back.

yq removes blank lines when it writes a file, and the indentation can change, because it writes the whole file again. ymlio leaves
every other line as it is. So do [edikt](https://github.com/jhheider/edikt), [yaml-rt](https://github.com/hdevalke/yaml-rt),
[yerba](https://github.com/marcoroth/yerba) and [yqr](https://github.com/zoosky/yqr). There are also ways to keep the blank lines
with yq and a second program. Three of them are in the table.

## Change one value

Real files from Docker Compose, Kubernetes, GitHub Actions, OpenAPI, Helm, Ansible and Home Assistant, one value in each:

<!-- numbers: change, written by comparison/compare.py -->
| Tool | Data right | Only this line changed | Files that lost blank lines | Files with comments lost or moved |
| --- | --- | --- | --- | --- |
| edikt | 32 of 32 | 32 of 32 | 0 of 26 | 0 of 22 |
| yaml-rt | 32 of 32 | 32 of 32 | 0 of 26 | 0 of 22 |
| ymlio | 32 of 32 | 32 of 32 | 0 of 26 | 0 of 22 |
| yq for the line, then sed | 32 of 32 | 32 of 32 | 0 of 26 | 0 of 22 |
| yqr | 32 of 32 | 32 of 32 | 0 of 26 | 0 of 22 |
| yq twice, then diff and patch | 31 of 32 | 31 of 32 | 0 of 25 | 0 of 21 |
| ruamel.yaml, best layout | 32 of 32 | 29 of 32 | 0 of 26 | 0 of 22 |
| yerba | 29 of 32 | 29 of 32 | 0 of 23 | 0 of 20 |
| yq, then diff and patch | 32 of 32 | 25 of 32 | 6 of 26 | 0 of 22 |
| yq, best layout | 32 of 32 | 8 of 32 | 23 of 26 | 0 of 22 |
| yq | 32 of 32 | 7 of 32 | 23 of 26 | 0 of 22 |
| yq (Python) | 31 of 32 | 4 of 32 | 26 of 26 | 3 of 22 |
| ruamel.yaml | 30 of 32, 2 more for YAML 1.2 only | 2 of 32 | 0 of 26 | 0 of 22 |
| dasel | 31 of 32 | 0 of 32 | 26 of 26 | 22 of 22 |

A quick run with 35 of the 280 files, 2026-12-22, a computer with 20 processors. This table: 32 files with one document. 2 of the 280 files are left out, because they are templates or have no value that fits.
<!-- end of numbers -->

- **yq, best layout**: with `-I2` or `-I4`, with and without `-c`. The best result for each file counts, here and in the two ways
  with diff and patch.
- **yq, then diff and patch**, and **yq twice, then diff and patch**: the answers from
  [issue 515](https://github.com/mikefarah/yq/issues/515) of yq. The first way was tried with `diff -B` and with `diff -Bw`, because
  `-Bw` keeps more lines but sometimes breaks the data. The second way changes fewer other lines, but patch sometimes finds no place
  for the change, or a wrong one.
- **yq for the line, then sed**: yq finds the line, and sed changes the first match on it. That can also be the key. It does not
  work for a text over several lines.
- **ruamel.yaml, best layout**: with the indentation of the file, and it keeps quotes and long lines.
- **yq (Python)** is [another program](https://github.com/kislyuk/yq) with the same name. Measured is 4.4.5, with and without
  `--indentless`, and the better result counts. `apt install yq` gives an older version on Debian 13 and Ubuntu 26.04 (3.4.3), and
  that one drops all comments. Where the data is wrong, it mostly wrote an item such as `__yq_comment_before_0___` into a list. It
  also turns keys such as 200 into texts.
- **yerba** has no way to write a key with a dot, such as `ansible.builtin.file`.
- **[dasel](https://github.com/TomWright/dasel)** drops comments and tags such as `!secret`, and does not read files with numbers as
  keys.
- **For YAML 1.2 only**: a text such as `'no'` has lost its quotes. Programs with YAML 1.1 now read it as false.

## Change a long text

A block text is a text behind `|` or `>`. A long text has more than 100 characters or a line break, and stands in quotes or without
any. Each gets `-new` at its end, so only its last line has to change.

<!-- numbers: texts, written by comparison/compare.py -->
| Tool | Block text: data right | Rest of the file the same | In the text only its last line changed | Long text: data right | Rest of the file the same | In the text only its last line changed |
| --- | --- | --- | --- | --- | --- | --- |
| edikt | 14 of 14 | 14 of 14 | 14 of 14 | 12 of 14 | 12 of 14 | 12 of 14 |
| yaml-rt | 14 of 14 | 14 of 14 | 14 of 14 | 14 of 14 | 14 of 14 | 12 of 14 |
| ymlio | 14 of 14 | 14 of 14 | 10 of 14 | 14 of 14 | 14 of 14 | 12 of 14 |
| yq for the line, then sed | one line only | - | - | 11 of 14 | 11 of 14 | 11 of 14 |
| yqr | 10 of 14 | 10 of 14 | 6 of 14 | 14 of 14 | 13 of 14 | 11 of 14 |
| yq twice, then diff and patch | 12 of 14 | 12 of 14 | 12 of 14 | 12 of 14 | 12 of 14 | 12 of 14 |
| ruamel.yaml, best layout | 14 of 14 | 12 of 14 | 12 of 14 | 14 of 14 | 12 of 14 | 12 of 14 |
| yerba | 12 of 14 | 12 of 14 | 12 of 14 | 14 of 14 | 14 of 14 | 12 of 14 |
| yq, then diff and patch | 14 of 14 | 10 of 14 | 10 of 14 | 14 of 14 | 7 of 14 | 7 of 14 |
| yq, best layout | 14 of 14 | 3 of 14 | 3 of 14 | 14 of 14 | 1 of 14 | 1 of 14 |
| yq | 14 of 14 | 2 of 14 | 2 of 14 | 14 of 14 | 1 of 14 | 1 of 14 |
| yq (Python) | 11 of 14 | 1 of 14 | 1 of 14 | 14 of 14 | 1 of 14 | 1 of 14 |
| ruamel.yaml | 12 of 14, 2 more for YAML 1.2 only | 2 of 14 | 1 of 14 | 13 of 14, 1 more for YAML 1.2 only | 0 of 14 | 0 of 14 |
| dasel | 13 of 14 | 0 of 14 | 0 of 14 | 14 of 14 | 0 of 14 | 0 of 14 |

14 files with a block text and 14 with a long text, each with one document. 2 of the long texts stand on several lines.
<!-- end of numbers -->

yaml-rt and yerba get a block text the way it stands in the file, with `|` or `>`. The other tools only get the text and choose the
way of writing themselves. ymlio writes a text behind `>` with `|` or on one line. It does the same with a long text over several
lines, in quotes or without any.

## Where the other tools are better

- **yq**: conditions, regular expressions, calculating, sorting, merging, and JSON, XML, TOML, CSV and more. It is also older and much
  more widely used. Once yq has written a file, the next change hardly touches other lines. So if everybody in a project uses yq,
  its layout is no problem.
- **edikt**: changes a value like ymlio, and also does it in TOML, INI, KDL and JSON with comments. It has conditions and can
  calculate. It keeps the `>` of a text. It needs less memory than ymlio for files up to a few thousand lines, and more for larger
  ones.
- **yaml-rt**: changes a value like ymlio, and finds many values at once with JSONPath. You decide how a new text is written,
  because you give it as YAML. It needs less memory than ymlio.
- **yerba**: changes a value like ymlio, has conditions, sorts lists and keys, and can enforce one kind of quotes. It only changes the
  first of several documents.
- **yqr**: changes a value like ymlio, calculates, and changes and adds comments. It needs less memory than ymlio for files up to
  a few thousand lines, and more for larger ones. It cannot choose one of several documents.
- **ruamel.yaml**: every change that you can write in Python.
- **yq (Python)**: the language of jq, also for XML and TOML.
- **dasel**: one way of asking for YAML, JSON, TOML, XML, CSV and more, and it converts between them. It chooses one of several
  documents by its content.
- **[kubectl-slice](https://github.com/patrickdappollonio/kubectl-slice)**: made for Kubernetes. It picks objects by kind and name,
  reads whole folders, and keeps the text of the parts.
- **csplit and cat**: on nearly every Linux, and enough if you only want to cut a file at each `---` and join it again.

ymlio has one command to take a file apart and one to put it back, and it finds the place of each part itself. With yq you write the
expression for it, as in the examples below. If a file is already there with other content, ymlio stops, and yq and kubectl-slice
overwrite it. If two parts would get the same file name, ymlio stops, kubectl-slice puts both into one file, and yq keeps only the
last one.

## More numbers

<!-- numbers: more, written by comparison/compare.py -->
| Tool | Other lines changed, middle file | In 9 of 10 files at most | Next change: only this line |
| --- | --- | --- | --- |
| edikt | 0 | 0 | 32 of 32 |
| yaml-rt | 0 | 0 | 32 of 32 |
| ymlio | 0 | 0 | 32 of 32 |
| yq for the line, then sed | 0 | 0 | 32 of 32 |
| yqr | 0 | 0 | 32 of 32 |
| yq twice, then diff and patch | 0 | 0 | 31 of 32 |
| ruamel.yaml, best layout | 0 | 0 | 32 of 32 |
| yerba | 0 | 0 | 29 of 29 |
| yq, then diff and patch | 0 | 1 | 27 of 32 |
| yq, best layout | 3 | 12 | 32 of 32 |
| yq | 3 | 26 | 32 of 32 |
| yq (Python) | 4 | 12 | 30 of 31 |
| ruamel.yaml | 11 | 92 | 31 of 32 |
| dasel | 36 | 111 | 31 of 31 |

| Tool | In one of several documents: only this line changed | Set to the same value: same bytes | Read a value |
| --- | --- | --- | --- |
| edikt | 3 of 3 | 34 of 35 | 35 of 35 |
| yaml-rt | 3 of 3 | 35 of 35 | 28 of 35, 7 more in quotes |
| ymlio | 3 of 3 | 35 of 35 | 35 of 35 |
| yq for the line, then sed | 3 of 3 | 35 of 35 | - |
| yqr | cannot choose one | 32 of 32 | 32 of 32 |
| yq twice, then diff and patch | 3 of 3 | 35 of 35 | - |
| ruamel.yaml, best layout | 2 of 3 | 31 of 35 | - |
| yerba | cannot choose one | 29 of 32 | 29 of 32 |
| yq, then diff and patch | 0 of 3 | 30 of 35 | - |
| yq, best layout | 0 of 3 | 8 of 35 | - |
| yq | 0 of 3 | 7 of 35 | 35 of 35 |
| yq (Python) | 0 of 3 | 4 of 35 | 35 of 35 |
| ruamel.yaml | 0 of 3 | 2 of 35 | - |
| dasel | 0 of 3 | 0 of 35 | 32 of 32 |

| Task | Tool | Right | No other line changed | Programs to start |
| --- | --- | --- | --- | --- |
| Compose file into one file for each service, and back | ymlio | 5 of 5 | 5 of 5 | 2 |
|  | yq | 5 of 5 | 1 of 5 | 2 |
| File with several documents into one file for each, and back | csplit and cat | 3 of 3 | 3 of 3 | 2 |
|  | ymlio | 3 of 3 | 3 of 3 | 2 |
|  | yq | 3 of 3 | 0 of 3 | 2 |
| One file for each Kubernetes object | kubectl-slice | 1 of 1 | 1 of 1 | 1 |
|  | ymlio | 1 of 1 | 1 of 1 | 1 |
|  | yq | 1 of 1 | 1 of 1 | 1 |
| Which services have no `restart`? | dasel | 5 of 5 | - | 1 |
|  | edikt | 5 of 5 | - | 1 |
|  | yq | 5 of 5 | - | 1 |
|  | yq (Python) | 5 of 5 | - | 1 |
|  | yaml-rt | 5 of 5 | - | 2 |
|  | ymlio | no command for it | - | - |
| Set `restart` at every service | edikt | 5 of 5 | 5 of 5 | 1 |
|  | yaml-rt | 5 of 5 | 5 of 5 | 3 |
|  | ymlio | 5 of 5 | 5 of 5 | 9 |
|  | yq | 5 of 5 | 1 of 5 | 1 |
|  | yq (Python) | 5 of 5 | 0 of 5 | 1 |
|  | dasel | 5 of 5 | 0 of 5 | 2 |

There are no times here, because the computer was busy with other work. The complete run has them.

| Memory to change one value | 55 lines | 2,780 lines |
| --- | --- | --- |
| yaml-rt | 2.0 MB | 3.1 MB |
| edikt | 2.5 MB | 4.3 MB |
| yqr | 2.7 MB | 4.4 MB |
| ymlio | 5.5 MB | 6.5 MB |
| dasel | 10 MB | 16 MB |
| yq for the line, then sed | 11 MB | 14 MB |
| yq | 11 MB | 18 MB |
| yq, then diff and patch | 11 MB | 18 MB |
| yq twice, then diff and patch | 11 MB | 18 MB |
| ruamel.yaml, best layout | 15 MB | 19 MB |
| yq (Python) | 18 MB | 20 MB |
| yerba | refused | 6.6 MB |

<details><summary>One example of every command</summary>

In the commands that change or read one value, f.yml is [coollabsio/coolify/templates/compose/openwa-with-postgresql-and-redis.yaml](https://github.com/coollabsio/coolify/blob/c7834a0c050871e89dbb89a9b265768973da71b2/templates/compose/openwa-with-postgresql-and-redis.yaml).
python-yq is yq (Python), and ruamel_set.py is in [comparison](../comparison/ruamel_set.py).

```text
# change: ymlio
ymlio set -- f.yml /services/openwa/tmpfs/0 /tmp-new

# change: yq
NEW=/tmp-new yq -i '(.["services"]["openwa"]["tmpfs"][0]) = strenv(NEW)' f.yml

# change: yq, best layout
NEW=/tmp-new yq -i -I2 '(.["services"]["openwa"]["tmpfs"][0]) = strenv(NEW)' f.yml

# change: yq for the line, then sed
line=$(yq '.["services"]["openwa"]["tmpfs"][0] | line' f.yml) && sed -i "$line"'s|/tmp|/tmp-new|' f.yml

# change: yq, then diff and patch
NEW=/tmp-new yq -I2 '(.["services"]["openwa"]["tmpfs"][0]) = strenv(NEW)' f.yml | diff -Bw f.yml - | patch -s --no-backup-if-mismatch f.yml

# change: yq twice, then diff and patch
NEW=/tmp-new yq -I2 '(.["services"]["openwa"]["tmpfs"][0]) = strenv(NEW)' f.yml > new.yml && yq -I2 . f.yml | diff -B - new.yml | patch -s --no-backup-if-mismatch f.yml

# change: yqr
yqr -i '.["services"]["openwa"]["tmpfs"][0] = "/tmp-new"' f.yml

# change: edikt
edikt -i '.["services"]["openwa"]["tmpfs"][0] = "/tmp-new"' f.yml

# change: yaml-rt
yaml-rt replace -i --value=/tmp-new -- /services/openwa/tmpfs/0 f.yml

# change: yerba
yerba set -- f.yml 'services.openwa.tmpfs[0]' /tmp-new

# change: yq (Python)
python-yq -i -Y -w 0 --yml-out-ver 1.2 '.["services"]["openwa"]["tmpfs"][0] = "/tmp-new"' f.yml

# change: ruamel.yaml
ruamel_set.py f.yml 0 '["services", "openwa", "tmpfs", 0]' '"/tmp-new"'

# change: ruamel.yaml, best layout
ruamel_set.py f.yml 0 '["services", "openwa", "tmpfs", 0]' '"/tmp-new"' 2 2

# change: dasel
dasel -i yaml --root '$this["services"]["openwa"]["tmpfs"][0] = "/tmp-new"' < f.yml > new.yml && mv new.yml f.yml

# read: ymlio
ymlio get -- f.yml /services/openwa/tmpfs/0

# read: yq
yq '.["services"]["openwa"]["tmpfs"][0]' f.yml

# read: yqr
yqr -r '.["services"]["openwa"]["tmpfs"][0]' f.yml

# read: edikt
edikt -r '.["services"]["openwa"]["tmpfs"][0]' f.yml

# read: yaml-rt
yaml-rt get -- /services/openwa/tmpfs/0 f.yml

# read: yerba
yerba get --raw -- f.yml 'services.openwa.tmpfs[0]'

# read: yq (Python)
python-yq -r '.["services"]["openwa"]["tmpfs"][0]' f.yml

# read: dasel
dasel -i yaml -o plain '$this["services"]["openwa"]["tmpfs"][0]' < f.yml

# Compose file into one file for each service, and back: ymlio
ymlio split f.yml --at services -o parts && ymlio combine parts --into f.yml --at services

# Compose file into one file for each service, and back: yq
yq -s '"parts/" + (.services | keys | .[0]) + ".yml"' 'explode(.) | .services | to_entries | .[] | {"services": {.key: .value}}' f.yml && yq ea -i -I2 '. as $part ireduce ({}; . * $part)' f.yml parts/*.yml

# Which services have no `restart`?: yq
yq '.services | to_entries | .[] | select(.value.restart == null) | .key' f.yml

# Which services have no `restart`?: yq (Python)
python-yq -r '.services | to_entries | .[] | select(.value.restart == null) | .key' f.yml

# Which services have no `restart`?: edikt
edikt '.services | to_entries | .[] | select(.value | has("restart") | not) | .key' f.yml

# Which services have no `restart`?: yaml-rt
yaml-rt query '$.services[?!@.restart]' f.yml | grep -oP '^"/services/\K[^"]*'

# Which services have no `restart`?: dasel
dasel -i yaml -o plain 'services.entries().filter(value.has("restart") == false).map(key).join("\n")' < f.yml

# Set `restart` at every service: ymlio
ymlio paths f.yml services | cut -f 1 | grep -oE '^services\.("[^"]*"|[^.[]+)' | sort -u | sed 's/$/.restart/' | xargs -d '\n' printf '%s\nunless-stopped\n' | xargs -d '\n' ymlio set f.yml

# Set `restart` at every service: yq
yq -i -I2 '.services[].restart = "unless-stopped"' f.yml

# Set `restart` at every service: yq (Python)
python-yq -i -Y -w 0 '(.services[] | select(type == "object")).restart = "unless-stopped"' f.yml

# Set `restart` at every service: edikt
edikt -i '(.services | .[]).restart = "unless-stopped"' f.yml

# Set `restart` at every service: yaml-rt
yaml-rt query '$.services[*]' f.yml | sed -n 's|^"\(/services/[^"]*\)": .*|- {op: add, path: "\1/restart", value: unless-stopped}|p' > patch.yml && yaml-rt patch -i --patch-file patch.yml f.yml

# Set `restart` at every service: dasel
dasel -i yaml --root 'services = services.mapValues({$this..., "restart": "unless-stopped"})' < f.yml > new.yml && mv new.yml f.yml

# File with several documents into one file for each, and back: ymlio
ymlio split f.yml -o parts && ymlio combine parts --into f.yml

# File with several documents into one file for each, and back: yq
yq -I2 -c -s '"parts/" + ($index + 1000 | tostring) + ".yml"' f.yml && yq -I2 -c '.' parts/*.yml > f.yml

# File with several documents into one file for each, and back: csplit and cat
csplit -s -z -n 4 -f part- f.yml '/^---/' '{*}' && cat part-* > f.yml

# One file for each Kubernetes object: ymlio
ymlio split f.yml -o parts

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
- **yerba and yqr** are not in the last two tasks. They add a key in one place at a time, and give no names of services without
  `restart`.

## How it was measured

This comparison is made by the project of ymlio. If a tool is not used well here, please
[tell us](https://github.com/mekkyz/ymlio/issues), above all if you know a better way with yq.

- **Repositories**: the first 30 on GitHub for each of the topics docker-compose, kubernetes, github-actions, openapi, helm-charts,
  ansible and home-assistant-config, in the order of their stars on 2026-12-22. Left out are archived ones, those without an MIT,
  Apache, BSD or similar licence, those with fewer than 10 files of the kind, one that is too large for the list of files on GitHub,
  and those that ymlio was tested with before. This was done once and is not a part of the script.
- **Files**: 40 of each kind and at most 20 from one repository. They have at least 20 lines, and PyYAML can read them. A checksum
  picks them, not a person. [The list](../comparison/files.json) has every file with its commit. Only the three very large ones,
  which are there for the times of the complete run, are chosen by hand.
- **Values**: the checksum also picks the value. In the first table it is a whole number or a text of at most 100 characters without
  a line break. Block texts and long texts have their own table. Values that an alias repeats in another place are left out, and so
  are templates with `{{ }}` outside of quotes.
- **The change**: a text gets `-new` at its end, a number gets 1 more.
- **Data right**: PyYAML reads the file before and after, once by the rules of YAML 1.1 and once by those of YAML 1.2. The order of
  keys does not count.
- **Other lines**: the lines that are gone and the lines that are new, without those of the value. The larger of the two numbers
  counts.
- **Times**: from the start of the program to its end, with the file already in memory. For ruamel.yaml and yq (Python) this includes
  the start of Python. yq uses several processors, so its computing time can be longer than the time you wait. The way with diff and
  patch is timed with `yq -I2 -c` and `diff -B`, because that is right for all timed files. A difference of less than about 1.5 times means nothing.
- **Memory**: that of the largest single program. yq (Python) also starts jq, which is not in the number.
- **Not measured**: Windows, macOS, files with Windows line ends, adding or deleting keys, and
  [yq-keep](https://github.com/Jwrede/yq-keep), a script for the way with yq twice that also checks the result.

[All versions and checksums](../comparison/tools.json)

## Run it again

You need Linux on x86_64, Python 3.12, and the programs patch and time (`apt install patch time`). The tools and the files are
downloaded into `target/comparison`.

<!-- not run: downloads all tools and takes a while -->
```sh
python3.12 comparison/compare.py               # some of the files, a few minutes
python3.12 comparison/compare.py --complete    # all files, up to an hour
python3.12 comparison/compare.py --write-page target/comparison/results.json
```

The last line writes the numbers into this page. `--choose --seed TEXT` picks other files and values from the same repositories.
`target/comparison/results.json` has the command and the result for every file.

Without `python3.12`, [uv](https://docs.astral.sh/uv/) can get it: `uv run --no-project --python 3.12 comparison/compare.py`.
