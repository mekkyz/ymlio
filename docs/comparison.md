# Why not yq?

Use [yq](https://github.com/mikefarah/yq) if you want to ask questions about a file, calculate, merge or convert: it has a whole
language for that, and ymlio has none. Use ymlio if you change files that people read, or take them apart and put them back: every
other line stays as it is, while yq writes the whole file again.

ymlio is not the only tool that leaves the other lines alone. [edikt](https://github.com/jhheider/edikt) and
[yqr](https://github.com/zoosky/yqr) do it too, and so does yq if it only finds the line and sed changes it.

## Change one value

Real files from Docker Compose, Kubernetes, GitHub Actions, OpenAPI, Helm, Ansible and Home Assistant, one value in each:

<!-- numbers: change, written by comparison/compare.py -->
| Tool | Data right | Only this line changed | Other lines changed: middle file (at most, in 9 of 10 files) | Files with comments lost or moved | Files with blank lines lost | Next change: only this line |
| --- | --- | --- | --- | --- | --- | --- |
| edikt | 32 of 32 | 32 of 32 | 0 (0) | 0 of 22 | 0 of 26 | 32 of 32 |
| ymlio | 32 of 32 | 32 of 32 | 0 (0) | 0 of 22 | 0 of 26 | 32 of 32 |
| yq for the line, then sed | 32 of 32 | 32 of 32 | 0 (0) | 0 of 22 | 0 of 26 | 32 of 32 |
| yqr | 32 of 32 | 32 of 32 | 0 (0) | 0 of 22 | 0 of 26 | 32 of 32 |
| ruamel.yaml, best layout | 32 of 32 | 25 of 32 | 0 (17) | 0 of 22 | 0 of 26 | 32 of 32 |
| yq, best layout | 32 of 32 | 8 of 32 | 3 (12) | 0 of 22 | 23 of 26 | 32 of 32 |
| yq | 32 of 32 | 7 of 32 | 3 (26) | 0 of 22 | 23 of 26 | 32 of 32 |
| yq (Python) | 31 of 32 | 4 of 32 | 4 (12) | 3 of 22 | 26 of 26 | 30 of 31 |
| ruamel.yaml | 30 of 32, 2 more for YAML 1.2 only | 2 of 32 | 11 (92) | 0 of 22 | 0 of 26 | 31 of 32 |
| dasel | 31 of 32 | 0 of 32 | 36 (111) | 22 of 22 | 26 of 26 | 31 of 31 |

A quick run with 35 of the 278 files, 2026-12-22, a computer with 20 processors that was also busy with other work. This table: 32 files with one document.
<!-- end of numbers -->

- **yq, best layout**: with `-I2` or `-I4`, with and without `-c`. The best result for each file counts.
- **ruamel.yaml, best layout**: with the indentation of the file, and it keeps quotes and long lines.
- **yq (Python)** is [another program](https://github.com/kislyuk/yq) with the same name. It is what `apt install yq` gives on Debian
  and Ubuntu. In some files it writes an item such as `__yq_comment_before_0___` into a list, and the data is wrong.
- **For YAML 1.2 only**: a text such as `'no'` has lost its quotes. Programs with YAML 1.1 now read it as false.
- **Next change**: another change in the file that the tool wrote itself.

## Where the other tools are better

- **yq**: conditions, regular expressions, calculating, sorting, merging, and JSON, XML, TOML, CSV and more. It is also older and much
  more widely used. Once yq has written a file, the next change hardly touches other lines. So if everybody in a project uses yq,
  its layout is no problem.
- **edikt**: changes a value like ymlio, and also does it in TOML, INI, KDL and JSON with comments. It has conditions and can
  calculate.
- **yqr**: changes a value like ymlio, calculates, and changes and adds comments. It cannot choose one of several documents.
- **ruamel.yaml**: every change that you can write in Python.
- **yq (Python)**: the language of jq, also for XML and TOML.
- **[dasel](https://github.com/TomWright/dasel)**: one way of asking for YAML, JSON, TOML, XML, CSV and more, and it converts between
  them. It drops comments.
- **[kubectl-slice](https://github.com/patrickdappollonio/kubectl-slice)**: made for Kubernetes. It picks objects by kind and name,
  reads whole folders, and keeps the text of the parts.
- **csplit and cat**: on every Linux, and enough if you only want to cut a file at each `---` and join it again.

ymlio is the only one here with a command that puts changed parts back into the file. It also stops if two parts would get the same
file name, or if a file is already there with other content. yq and kubectl-slice overwrite it.

## More numbers

<!-- numbers: more, written by comparison/compare.py -->
| Tool | In one of several documents: only this line changed | Set to the same value: same bytes | Read a value |
| --- | --- | --- | --- |
| ymlio | 3 of 3 | 35 of 35 | 35 of 35 |
| yq | 0 of 3 | 7 of 35 | 35 of 35 |
| yq, best layout | 0 of 3 | 8 of 35 | - |
| yq for the line, then sed | 3 of 3 | 35 of 35 | - |
| yqr | cannot choose one | 32 of 32 | 32 of 32 |
| edikt | 3 of 3 | 34 of 35 | 35 of 35 |
| yq (Python) | 0 of 3 | 4 of 35 | 35 of 35 |
| ruamel.yaml | 0 of 3 | 2 of 35 | - |
| ruamel.yaml, best layout | 2 of 3 | 27 of 35 | - |
| dasel | cannot choose one | 0 of 32 | 24 of 32, 7 more in quotes |

| Task | Tool | Right | No other line changed | Programs to start |
| --- | --- | --- | --- | --- |
| Compose file into one file for each service, and back | ymlio | 5 of 5 | 5 of 5 | 2 |
|  | yq | 5 of 5 | 1 of 5 | 3 |
| File with several documents into one file for each, and back | ymlio | 3 of 3 | 3 of 3 | 2 |
|  | yq | 3 of 3 | 0 of 3 | 2 |
|  | csplit and cat | 3 of 3 | 3 of 3 | 2 |
| One file for each Kubernetes object | ymlio | 1 of 1 | 1 of 1 | 1 |
|  | yq | 1 of 1 | 1 of 1 | 1 |
|  | kubectl-slice | 1 of 1 | 1 of 1 | 1 |
| Which services have no `restart`? | ymlio | no command for it | - | - |
|  | yq | 5 of 5 | - | 1 |
|  | yq (Python) | 5 of 5 | - | 1 |
|  | edikt | 5 of 5 | - | 1 |
| Set `restart` at every service | ymlio | 5 of 5 | 5 of 5 | 7 |
|  | yq | 5 of 5 | 1 of 5 | 1 |
|  | yq (Python) | 5 of 5 | 0 of 5 | 1 |
|  | edikt | 5 of 5 | 5 of 5 | 1 |

| Time to change one value | 55 lines | 2,780 lines |
| --- | --- | --- |
| ymlio | 14 ms (10 ms to 24 ms) | 49 ms (39 ms to 76 ms) |
| yq | 24 ms (19 ms to 37 ms) | 65 ms (41 ms to 93 ms) |
| yq for the line, then sed | 34 ms (27 ms to 49 ms) | 62 ms (36 ms to 99 ms) |
| yqr | 11 ms (8.7 ms to 16 ms) | 91 ms (42 ms to 131 ms) |
| edikt | 9.2 ms (7.4 ms to 14 ms) | 45 ms (42 ms to 80 ms) |
| yq (Python) | 284 ms (225 ms to 399 ms) | 1.1 s (624 ms to 1.5 s) |
| ruamel.yaml, best layout | 231 ms (175 ms to 365 ms) | 1.3 s (669 ms to 1.9 s) |
| dasel | 31 ms (27 ms to 50 ms) | 71 ms (54 ms to 87 ms) |

| Computing time and memory | 55 lines | 2,780 lines |
| --- | --- | --- |
| ymlio | 11 ms, 5.6 MB | 45 ms, 6.4 MB |
| yq | 25 ms, 11 MB | 93 ms, 18 MB |
| yq for the line, then sed | 35 ms, 11 MB | 75 ms, 14 MB |
| yqr | 8.0 ms, 2.8 MB | 87 ms, 4.4 MB |
| edikt | 6.9 ms, 2.5 MB | 43 ms, 4.1 MB |
| yq (Python) | 286 ms, 17 MB | 1.1 s, 20 MB |
| ruamel.yaml, best layout | 230 ms, 15 MB | 1.3 s, 19 MB |
| dasel | 32 ms, 10 MB | 96 ms, 16 MB |

<details><summary>One example of every command</summary>

```text
# change: ymlio
ymlio set -- f.yml /services/openwa/tmpfs/0 /tmp-new

# change: yq
NEW=... yq -i '(.["services"]["openwa"]["tmpfs"][0]) = strenv(NEW)' f.yml

# change: yq, best layout
NEW=... yq -i -I2 '(.["services"]["openwa"]["tmpfs"][0]) = strenv(NEW)' f.yml

# change: yq for the line, then sed
line=$(yq '.["services"]["openwa"]["tmpfs"][0] | line' f.yml) && sed -i "$line"'s|/tmp|/tmp-new|' f.yml

# change: yqr
yqr -i '.["services"]["openwa"]["tmpfs"][0] = "/tmp-new"' f.yml

# change: edikt
edikt -i '.["services"]["openwa"]["tmpfs"][0] = "/tmp-new"' f.yml

# change: yq (Python)
python-yq -i -Y -w 0 --yml-out-ver 1.2 '.["services"]["openwa"]["tmpfs"][0] = "/tmp-new"' f.yml

# change: ruamel.yaml
ruamel_set.py f.yml 0 '["services", "openwa", "tmpfs", 0]' '"/tmp-new"'

# change: ruamel.yaml, best layout
ruamel_set.py f.yml 0 '["services", "openwa", "tmpfs", 0]' '"/tmp-new"' 2 2

# change: dasel
dasel -i yaml --root '$root["services"]["openwa"]["tmpfs"][0] = "/tmp-new"' < f.yml > new.yml && mv new.yml f.yml

# read: ymlio
ymlio get -- f.yml /services/openwa/tmpfs/0

# read: yq
yq '.["services"]["openwa"]["tmpfs"][0]' f.yml

# read: yqr
yqr -r '.["services"]["openwa"]["tmpfs"][0]' f.yml

# read: edikt
edikt -r '.["services"]["openwa"]["tmpfs"][0]' f.yml

# read: yq (Python)
python-yq -r '.["services"]["openwa"]["tmpfs"][0]' f.yml

# read: dasel
dasel -i yaml -o yaml '$root["services"]["openwa"]["tmpfs"][0]' < f.yml

# Compose file into one file for each service, and back: ymlio
ymlio split f.yml --at services -o parts && ymlio combine parts --into f.yml --at services

# Compose file into one file for each service, and back: yq
mkdir parts && yq -s '"parts/" + (keys | .[0]) + ".yml"' 'explode(.) | .services | to_entries | .[] | {.key: .value}' f.yml && yq ea '. as $part ireduce ({}; . * $part)' parts/*.yml > all.yml && yq -i -I2 '.services *= load("all.yml")' f.yml

# Which services have no `restart`?: yq
yq '.services | to_entries | .[] | select(.value.restart == null) | .key' f.yml

# Which services have no `restart`?: yq (Python)
python-yq -r '.services | to_entries | .[] | select(.value.restart == null) | .key' f.yml

# Which services have no `restart`?: edikt
edikt '.services | to_entries | .[] | select(.value | has("restart") | not) | .key' f.yml

# Set `restart` at every service: ymlio
ymlio paths f.yml services | cut -f 1 | grep -oE '^services\.("[^"]*"|[^.[]+)' | sort -u | sed 's/$/.restart/' | xargs -d '\n' printf '%s\nunless-stopped\n' | xargs -d '\n' ymlio set f.yml

# Set `restart` at every service: yq
yq -i -I2 '.services[].restart = "unless-stopped"' f.yml

# Set `restart` at every service: yq (Python)
python-yq -i -Y -w 0 '(.services[] | select(type == "object")).restart = "unless-stopped"' f.yml

# Set `restart` at every service: edikt
edikt -i '(.services | .[]).restart = "unless-stopped"' f.yml

# File with several documents into one file for each, and back: ymlio
ymlio split f.yml -o parts && ymlio combine parts --into f.yml

# File with several documents into one file for each, and back: yq
mkdir parts && yq -I2 -c -s '"parts/" + ($index + 1000 | tostring) + ".yml"' f.yml && yq -I2 -c '.' parts/*.yml > new.yml && mv new.yml f.yml

# File with several documents into one file for each, and back: csplit and cat
mkdir parts && csplit -s -z -n 4 -f parts/ f.yml '/^---/' '{*}' && cat parts/* > f.yml

# One file for each Kubernetes object: ymlio
ymlio split f.yml -o parts

# One file for each Kubernetes object: yq
mkdir parts && cd parts && yq -I2 -c --no-doc -s '.kind + "-" + .metadata.name' ../f.yml

# One file for each Kubernetes object: kubectl-slice
kubectl-slice -f f.yml -o parts
```

</details>
<!-- end of numbers -->

## How it was measured

This comparison is made by the project of ymlio. If a tool is not used well here, please
[tell us](https://github.com/mekkyz/ymlio/issues), above all if you know a better way with yq.

- **Files**: from the repositories with the most stars for each topic on GitHub, only with a free licence, and without those that
  ymlio was tested with. A checksum picks the files and the value, not a person. [The list](../comparison/files.json) has every file
  with its commit. Only the three very large ones, which are there for the times of the complete run, are chosen by hand.
- **The change**: a text gets `-new` at its end, a number gets 1 more.
- **Data right**: PyYAML reads the file before and after, once by the rules of YAML 1.1 and once by those of YAML 1.2. The order of
  keys does not count.
- **Other lines**: every line that is gone, new or different, except those of the value.
- **Times**: from the start of the program to its end, with the file already in memory. For ruamel.yaml and yq (Python) this includes
  the start of Python. yq uses several processors, so its computing time can be longer than the time you wait.
- **Not measured**: Windows, macOS, files with Windows line ends, and adding or deleting keys. [yaml-rt](https://github.com/hdevalke/yaml-rt)
  and [yerba](https://github.com/marcoroth/yerba) also change single values without touching the rest, but are not part of the tables.

[All versions and checksums](../comparison/tools.json)

## Run it again

You need Linux on x86_64 and Python 3.12. The tools and the files are downloaded into `target/comparison`.

<!-- not run: downloads all tools and takes a while -->
```sh
python3 comparison/compare.py               # some of the files, about a minute after the download
python3 comparison/compare.py --complete    # all files, about half an hour
python3 comparison/compare.py --write-page target/comparison/results.json
```

The last line writes the numbers into this page. `--choose --seed TEXT` picks other files and values from the same repositories.
