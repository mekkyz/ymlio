# Why not yq?

Use [yq](https://github.com/mikefarah/yq) if you want to ask questions about a file, calculate, merge or convert: it has a whole
language for that, and ymlio has none. Use ymlio if you change files that people read, or take them apart and put them back.

yq writes the whole file again. Most blank lines are gone then, and the indentation can change. ymlio leaves every other line as it
is. So do [edikt](https://github.com/jhheider/edikt), [yaml-rt](https://github.com/hdevalke/yaml-rt),
[yerba](https://github.com/marcoroth/yerba) and [yqr](https://github.com/zoosky/yqr), and also yq if sed makes the change. For large
files, yaml-rt is about three times as fast as ymlio, and yq with sed about twice as fast.

## Change one value

Real files from Docker Compose, Kubernetes, GitHub Actions, OpenAPI, Helm, Ansible and Home Assistant, one value in each:

<!-- numbers: change, written by comparison/compare.py -->
| Tool | Data right | Only this line changed | Files that lost blank lines | Files with comments lost or moved |
| --- | --- | --- | --- | --- |
| ymlio | 249 of 249 | 249 of 249 | 0 of 185 | 0 of 161 |
| yqr | 249 of 249 | 249 of 249 | 0 of 185 | 0 of 161 |
| edikt | 248 of 249 | 248 of 249 | 0 of 185 | 0 of 161 |
| yq for the line, then sed | 248 of 249 | 248 of 249 | 0 of 185 | 0 of 161 |
| yaml-rt | 247 of 249 | 247 of 249 | 0 of 183 | 0 of 159 |
| yerba | 241 of 249 | 241 of 249 | 0 of 177 | 0 of 156 |
| yq twice, then diff and patch | 235 of 249 | 235 of 249 | 0 of 178 | 0 of 155 |
| ruamel.yaml, best layout | 249 of 249 | 188 of 249 | 2 of 185 | 2 of 161 |
| yq, then diff and patch | 249 of 249 | 171 of 249 | 49 of 185 | 1 of 161 |
| yq, best layout | 249 of 249 | 50 of 249 | 176 of 185 | 1 of 161 |
| yq | 249 of 249 | 44 of 249 | 176 of 185 | 1 of 161 |
| yq (Python) | 230 of 249 | 31 of 249 | 185 of 185 | 46 of 161 |
| ruamel.yaml | 226 of 249, 23 more for YAML 1.2 only | 11 of 249 | 2 of 185 | 2 of 161 |
| dasel | 242 of 249 | 0 of 249 | 184 of 184 | 160 of 160 |

The complete run, 2026-12-23, a GitHub machine with 4 processors. This table: 249 files with one document. 2 of the 280 files are left out, because they are templates or have no value that fits.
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
| ymlio | 80 of 80 | 80 of 80 | 58 of 80 | 40 of 40 | 40 of 40 | 35 of 40 |
| yqr | 42 of 80 | 42 of 80 | 24 of 80 | 40 of 40 | 40 of 40 | 34 of 40 |
| edikt | 80 of 80 | 80 of 80 | 72 of 80 | 35 of 40 | 35 of 40 | 35 of 40 |
| yq for the line, then sed | one line only | - | - | 35 of 40 | 35 of 40 | 35 of 40 |
| yaml-rt | 80 of 80 | 79 of 80 | 79 of 80 | 40 of 40 | 40 of 40 | 35 of 40 |
| yerba | 68 of 80 | 68 of 80 | 68 of 80 | 39 of 40 | 39 of 40 | 34 of 40 |
| yq twice, then diff and patch | 60 of 80 | 60 of 80 | 60 of 80 | 34 of 40 | 34 of 40 | 34 of 40 |
| ruamel.yaml, best layout | 80 of 80 | 62 of 80 | 62 of 80 | 40 of 40 | 29 of 40 | 28 of 40 |
| yq, then diff and patch | 80 of 80 | 53 of 80 | 45 of 80 | 40 of 40 | 27 of 40 | 26 of 40 |
| yq, best layout | 80 of 80 | 10 of 80 | 9 of 80 | 40 of 40 | 4 of 40 | 3 of 40 |
| yq | 80 of 80 | 8 of 80 | 7 of 80 | 40 of 40 | 3 of 40 | 3 of 40 |
| yq (Python) | 71 of 80 | 8 of 80 | 7 of 80 | 39 of 40 | 1 of 40 | 1 of 40 |
| ruamel.yaml | 67 of 80, 13 more for YAML 1.2 only | 8 of 80 | 7 of 80 | 37 of 40, 3 more for YAML 1.2 only | 0 of 40 | 0 of 40 |
| dasel | 79 of 80 | 0 of 80 | 0 of 80 | 39 of 40 | 0 of 40 | 0 of 40 |

80 files with a block text and 40 with a long text, each with one document. 5 of the long texts stand on several lines.
<!-- end of numbers -->

yaml-rt and yerba get a block text the way it stands in the file, with `|` or `>`. The other tools only get the text and choose the
way of writing themselves. ymlio writes a text behind `>` with `|` or on one line. It does the same with a long text over several
lines, in quotes or without any.

yqr refuses a block text if one of its lines starts with a space. edikt and yq with sed cannot change a long text over several lines.

## Where the other tools are better

- **yq**: conditions, regular expressions, calculating, sorting, merging, and JSON, XML, TOML, CSV and more. It is also older and much
  more widely used. Once yq has written a file, the next change hardly touches other lines. So if everybody in a project uses yq,
  its layout is no problem. With sed for the change, it is about twice as fast as ymlio for the three largest files.
- **edikt**: changes a value like ymlio, and also does it in TOML, INI, KDL and JSON with comments. It has conditions and can
  calculate. It keeps the `>` of a text. One command sets a key at every service, and with ymlio that takes nine programs. It needs
  less memory than ymlio for small files.
- **yaml-rt**: changes a value like ymlio, and finds many values at once with JSONPath. You decide how a new text is written,
  because you give it as YAML, and it keeps the form of block texts best. For files with thousands of lines it is about three times as
  fast as ymlio. It also needs less memory.
- **yerba**: changes a value like ymlio, has conditions, sorts lists and keys, and can enforce one kind of quotes. It only changes the
  first of several documents.
- **yqr**: changes a value like ymlio, calculates, and changes and adds comments. It needs less memory than ymlio for small files. It
  cannot choose one of several documents, and it refuses files with more than 250,000 keys, values, maps and lists.
- **ruamel.yaml**: every change that you can write in Python.
- **yq (Python)**: the language of jq, also for XML and TOML.
- **dasel**: one way of asking for YAML, JSON, TOML, XML, CSV and more, and it converts between them. It chooses one of several
  documents by its content.
- **[kubectl-slice](https://github.com/patrickdappollonio/kubectl-slice)**: made for Kubernetes. It picks objects by kind and name,
  reads whole folders, and keeps the text of the parts.
- **csplit and cat**: on nearly every Linux, and enough if you only want to cut a file at each `---` and join it again.

ymlio has one command to take a file apart and one to put it back. With yq you write the expressions for it, as in the examples below.
If a file is already there with other content, ymlio stops, and yq and kubectl-slice overwrite it. If two parts would get the same file
name, ymlio stops, kubectl-slice puts both into one file, and yq keeps only the last one.

## More numbers

<!-- numbers: more, written by comparison/compare.py -->
| Tool | Other lines changed, middle file | In 9 of 10 files at most | Next change: only this line |
| --- | --- | --- | --- |
| ymlio | 0 | 0 | 249 of 249 |
| yqr | 0 | 0 | 249 of 249 |
| edikt | 0 | 0 | 248 of 248 |
| yq for the line, then sed | 0 | 0 | 248 of 248 |
| yaml-rt | 0 | 0 | 247 of 247 |
| yerba | 0 | 0 | 241 of 241 |
| yq twice, then diff and patch | 0 | 0 | 235 of 249 |
| ruamel.yaml, best layout | 0 | 10 | 243 of 249 |
| yq, then diff and patch | 0 | 4 | 208 of 249 |
| yq, best layout | 4 | 20 | 246 of 249 |
| yq | 5 | 41 | 246 of 249 |
| yq (Python) | 6 | 35 | 214 of 230 |
| ruamel.yaml | 19 | 78 | 234 of 249 |
| dasel | 41 | 220 | 242 of 242 |

| Tool | In one of several documents: only this line changed | Set to the same value: same bytes | Read a value |
| --- | --- | --- | --- |
| ymlio | 29 of 29 | 277 of 278 | 278 of 278 |
| yqr | cannot choose one | 249 of 249 | 249 of 249 |
| edikt | 29 of 29 | 275 of 278 | 278 of 278 |
| yq for the line, then sed | 29 of 29 | 277 of 278 | - |
| yaml-rt | 29 of 29 | 275 of 278 | 231 of 278, 44 more in quotes |
| yerba | cannot choose one | 239 of 249 | 240 of 249 |
| yq twice, then diff and patch | 29 of 29 | 278 of 278 | - |
| ruamel.yaml, best layout | 26 of 29 | 211 of 278 | - |
| yq, then diff and patch | 11 of 29 | 221 of 278 | - |
| yq, best layout | 9 of 29 | 59 of 278 | - |
| yq | 0 of 29 | 44 of 278 | 278 of 278 |
| yq (Python) | 4 of 29 | 35 of 278 | 278 of 278 |
| ruamel.yaml | 4 of 29 | 15 of 278 | - |
| dasel | 0 of 29 | 0 of 278 | 245 of 249 |

| Task | Tool | Right | No other line changed | Programs to start |
| --- | --- | --- | --- | --- |
| Compose file into one file for each service, and back | ymlio | 40 of 40 | 40 of 40 | 2 |
|  | yq | 40 of 40 | 7 of 40 | 2 |
| File with several documents into one file for each, and back | csplit and cat | 29 of 29 | 29 of 29 | 2 |
|  | ymlio | 29 of 29 | 29 of 29 | 2 |
|  | yq | 29 of 29 | 9 of 29 | 2 |
| One file for each Kubernetes object | kubectl-slice | 13 of 13 | 13 of 13 | 1 |
|  | ymlio | 13 of 13 | 13 of 13 | 1 |
|  | yq | 13 of 13 | 11 of 13 | 1 |
| Which services have no `restart`? | dasel | 40 of 40 | - | 1 |
|  | edikt | 40 of 40 | - | 1 |
|  | yq | 40 of 40 | - | 1 |
|  | yq (Python) | 40 of 40 | - | 1 |
|  | yaml-rt | 40 of 40 | - | 2 |
|  | ymlio | no command for it | - | - |
| Set `restart` at every service | edikt | 40 of 40 | 40 of 40 | 1 |
|  | yaml-rt | 40 of 40 | 40 of 40 | 3 |
|  | ymlio | 40 of 40 | 40 of 40 | 9 |
|  | yq | 40 of 40 | 7 of 40 | 1 |
|  | yq (Python) | 40 of 40 | 3 of 40 | 1 |
|  | dasel | 40 of 40 | 0 of 40 | 2 |

| Time to change one value | 55 lines | 2,780 lines | 77,392 lines | 206,202 lines | 286,102 lines |
| --- | --- | --- | --- | --- | --- |
| yaml-rt | 1.1 ms (1.0 ms to 1.3 ms) | 2.8 ms (2.8 ms to 2.9 ms) | 80 ms (80 ms to 81 ms) | 191 ms (190 ms to 193 ms) | 245 ms (242 ms to 246 ms) |
| edikt | 1.3 ms (1.2 ms to 1.4 ms) | 6.6 ms (6.5 ms to 6.8 ms) | 225 ms (224 ms to 228 ms) | 746 ms (732 ms to 747 ms) | 1.1 s (1.1 s to 1.1 s) |
| yqr | 1.6 ms (1.5 ms to 1.7 ms) | 12 ms (12 ms to 12 ms) | cannot choose the document | refused | refused |
| ymlio | 1.6 ms (1.5 ms to 2.5 ms) | 8.1 ms (7.9 ms to 8.2 ms) | 260 ms (259 ms to 264 ms) | 651 ms (650 ms to 652 ms) | 899 ms (896 ms to 910 ms) |
| dasel | 3.1 ms (2.9 ms to 3.5 ms) | 11 ms (11 ms to 12 ms) | 318 ms (317 ms to 319 ms) | 1.1 s (1.1 s to 1.1 s), right for YAML 1.2 | 1.6 s (1.6 s to 1.7 s), right for YAML 1.2 |
| yq | 3.6 ms (3.3 ms to 3.9 ms) | 11 ms (11 ms to 11 ms) | 251 ms (251 ms to 255 ms) | 943 ms (932 ms to 957 ms) | 1.4 s (1.4 s to 1.4 s) |
| yq, then diff and patch | 4.7 ms (4.3 ms to 4.8 ms) | 13 ms (13 ms to 13 ms) | 275 ms (266 ms to 275 ms) | 985 ms (971 ms to 1.0 s) | 1.5 s (1.4 s to 1.5 s) |
| yq for the line, then sed | 5.3 ms (4.9 ms to 5.6 ms) | 9.3 ms (9.1 ms to 9.7 ms) | 117 ms (114 ms to 118 ms) | 336 ms (335 ms to 349 ms) | 467 ms (464 ms to 471 ms) |
| yq twice, then diff and patch | 7.6 ms (7.3 ms to 7.9 ms) | 23 ms (22 ms to 23 ms), wrong | 520 ms (507 ms to 521 ms), wrong | refused | refused |
| ruamel.yaml, best layout | 39 ms (38 ms to 40 ms) | 202 ms (202 ms to 204 ms) | 7.0 s (7.0 s to 7.0 s) | 25 s (one run) | 36 s (one run) |
| yq (Python) | 48 ms (47 ms to 49 ms) | 152 ms (151 ms to 153 ms) | 4.1 s (4.1 s to 4.1 s) | 13 s (13 s to 13 s), right for YAML 1.2 | 19 s (19 s to 19 s), right for YAML 1.2 |
| yerba | refused | 7.0 ms (6.8 ms to 7.1 ms) | cannot choose the document | refused | 1.2 s (1.2 s to 1.2 s) |

The rows with sed and patch start several programs with bash. bash alone takes 1.1 ms of that.

| Computing time and memory | 55 lines | 2,780 lines | 77,392 lines | 206,202 lines | 286,102 lines |
| --- | --- | --- | --- | --- | --- |
| yaml-rt | 0.88 ms, 2.1 MB | 2.6 ms, 3.2 MB | 79 ms, 43 MB | 189 ms, 103 MB | 244 ms, 144 MB |
| edikt | 1.0 ms, 2.7 MB | 6.3 ms, 4.3 MB | 224 ms, 72 MB | 745 ms, 205 MB | 1.1 s, 307 MB |
| yqr | 1.3 ms, 2.8 MB | 12 ms, 4.6 MB | cannot choose the document | refused | refused |
| ymlio | 1.3 ms, 5.3 MB | 7.7 ms, 6.5 MB | 258 ms, 55 MB | 649 ms, 157 MB | 898 ms, 223 MB |
| dasel | 3.4 ms, 13 MB | 15 ms, 19 MB | 583 ms, 96 MB | 1.9 s, 541 MB | 2.8 s, 813 MB |
| yq | 3.9 ms, 15 MB | 16 ms, 21 MB | 411 ms, 59 MB | 1.6 s, 776 MB | 2.4 s, 1131 MB |
| yq, then diff and patch | 6.5 ms, 16 MB | 20 ms, 22 MB | 435 ms, 60 MB | 1.6 s, 736 MB | 2.4 s, 1164 MB |
| yq for the line, then sed | 5.6 ms, 15 MB | 11 ms, 18 MB | 159 ms, 31 MB | 487 ms, 191 MB | 665 ms, 266 MB |
| yq twice, then diff and patch | 9.9 ms, 15 MB | 34 ms, 22 MB | 842 ms, 62 MB | refused | refused |
| ruamel.yaml, best layout | 38 ms, 14 MB | 202 ms, 18 MB | 7.0 s, 78 MB | 25 s, 471 MB | 36 s, 691 MB |
| yq (Python) | 49 ms, 18 MB | 155 ms, 21 MB | 4.1 s, 66 MB | 13 s, 259 MB | 19 s, 379 MB |
| yerba | refused | 6.9 ms, 6.8 MB | cannot choose the document | refused | 1.2 s, 291 MB |

<details><summary>One example of every command</summary>

In the commands that change or read one value, f.yml is [coollabsio/coolify/templates/compose/martin.yaml](https://github.com/coollabsio/coolify/blob/c7834a0c050871e89dbb89a9b265768973da71b2/templates/compose/martin.yaml).
python-yq is yq (Python), and ruamel_set.py is in [comparison](../comparison/ruamel_set.py).

```text
# change: ymlio
ymlio set -- f.yml /services/postgresql/healthcheck/test/0 CMD-SHELL-new

# change: yq
NEW=CMD-SHELL-new yq -i '(.["services"]["postgresql"]["healthcheck"]["test"][0]) = strenv(NEW)' f.yml

# change: yq, best layout
NEW=CMD-SHELL-new yq -i -I2 '(.["services"]["postgresql"]["healthcheck"]["test"][0]) = strenv(NEW)' f.yml

# change: yq for the line, then sed
line=$(yq '.["services"]["postgresql"]["healthcheck"]["test"][0] | line' f.yml) && sed -i "$line"'s|CMD-SHELL|CMD-SHELL-new|' f.yml

# change: yq, then diff and patch
NEW=CMD-SHELL-new yq -I2 '(.["services"]["postgresql"]["healthcheck"]["test"][0]) = strenv(NEW)' f.yml | diff -Bw f.yml - | patch -s --no-backup-if-mismatch f.yml

# change: yq twice, then diff and patch
NEW=CMD-SHELL-new yq -I2 '(.["services"]["postgresql"]["healthcheck"]["test"][0]) = strenv(NEW)' f.yml > new.yml && yq -I2 . f.yml | diff -B - new.yml | patch -s --no-backup-if-mismatch f.yml

# change: yqr
yqr -i '.["services"]["postgresql"]["healthcheck"]["test"][0] = "CMD-SHELL-new"' f.yml

# change: edikt
edikt -i '.["services"]["postgresql"]["healthcheck"]["test"][0] = "CMD-SHELL-new"' f.yml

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

# read: ymlio
ymlio get -- f.yml /services/postgresql/healthcheck/test/0

# read: yq
yq '.["services"]["postgresql"]["healthcheck"]["test"][0]' f.yml

# read: yqr
yqr -r '.["services"]["postgresql"]["healthcheck"]["test"][0]' f.yml

# read: edikt
edikt -r '.["services"]["postgresql"]["healthcheck"]["test"][0]' f.yml

# read: yaml-rt
yaml-rt get -- /services/postgresql/healthcheck/test/0 f.yml

# read: yerba
yerba get --raw -- f.yml 'services.postgresql.healthcheck.test[0]'

# read: yq (Python)
python-yq -r '.["services"]["postgresql"]["healthcheck"]["test"][0]' f.yml

# read: dasel
dasel -i yaml -o plain '$this["services"]["postgresql"]["healthcheck"]["test"][0]' < f.yml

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
  the start of Python. yq uses several processors, so its computing time can be longer than the time you wait. A difference of less
  than about 1.5 times means nothing.
- **Times with diff and patch**: the first way has `yq -I2 -c` and `diff -B`, because that is right for all timed files. For yq twice, no
  layout is right for all of them. It has `yq -I2`. With `-I2 -c` it would be right for the file with 206,202 lines, but not for the
  other four.
- **Memory**: that of the largest single program. Programs that run at the same time need more together, such as yq with diff and
  patch, or yq (Python) with the jq that it starts.
- **Not measured**: Windows, macOS, files with Windows line ends, deleting keys, adding keys other than `restart`, and
  [yq-keep](https://github.com/Jwrede/yq-keep), a script for the way with yq twice that also checks the result.

[All versions and checksums](../comparison/tools.json)

## Run it again

You need Linux on x86_64, Python 3.12, and the programs patch and time (`apt install patch time`). The tools and the files are
downloaded into `target/comparison`.

<!-- not run: downloads all tools and takes a while -->
```sh
python3.12 comparison/compare.py               # some of the files, a few minutes
python3.12 comparison/compare.py --complete    # all files, ten minutes or more
python3.12 comparison/compare.py --write-page target/comparison/results.json
```

The last line writes the numbers into this page. `--choose --seed TEXT` picks other files and values from the same repositories.
`target/comparison/results.json` has the command and the result for every file.

Without `python3.12`, [uv](https://docs.astral.sh/uv/) can get it: `uv run --no-project --python 3.12 comparison/compare.py`.
