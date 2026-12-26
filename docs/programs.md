# Exit codes, JSON and JSON Patch for scripts

A script or an AI agent can read the answers of confq from its exit code and from JSON. The five commands
for most changes are on [one page](scripts-and-agents.md), whole workflows in [GitHub Actions and pre-commit](github-actions.md).

## Exit codes

| Code | Meaning |
|---|---|
| 0 | fine. For `get`, `paths`, `delete`, `rename` and `sort` also if `[*]` or `[**]` finds nothing, as long as the keys in front of it are there |
| 1 | a difference, a finding, a failed test of a patch, or a file from `confq merge` that somebody has to look at |
| 2 | wrong use or an error, nothing was written |

So `confq delete . 'services[*].container_name'` can run twice, unless a key that is left looks like the deleted one, such as `https_proxy`
for `http_proxy`, or comes from a merge key. Without a star, `delete` gives 2 the second time, and so does a patch with `remove` or `move`.
`rename` and `move` give 0 with a note if the entry has its new name or place already and the old one is gone.

`set` ends with 2 if it finds nothing to change, but not if everything is right already. So a script can ask if the old value is still
there, as in `confq set k8s spec.replicas 3 --where spec.replicas=1`. The second time this gives 2, and the error says that `spec.replicas`
has the new value already. A key that is most likely a typo, such as `iamge`, gives 2. If only a letter at its end is missing or too many,
`set` just has a note, and so does `delete` with a star. `get` and `paths` also give 0 if nothing fits `--where`.

`confq merge` with three files always gives you the merged file, also with exit code 1. Then it has the marks of a conflict, or a place that neither side
wrote, and a line on standard error says which. Use the result only if the code is 0.

`confq lsp` ends with 0 after your editor has said goodbye, and with 1 if the editor just stops. `confq mcp` ends with 0 when the app closes it.

Data goes to standard output and messages to standard error. In a pipe there are no colours. Without a terminal, only `confq edit` can ask
something: whether you want to edit again, if the text is not valid. With `< /dev/null` it does not wait for an answer.

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.27
    environment: {DEBUG: no}
  db:
    image: postgres:17
```

```console
$ confq get compose.yml services.db.image 2> /dev/null
postgres:17
$ confq compose.yml | cut -f 1
services.web.image
services.web.environment.DEBUG
services.db.image
$ confq lint compose.yml > /dev/null 2>&1 || echo "exit code $?"
exit code 1
```

## Stop if something is missing

If `[*]` finds nothing, the output is empty, a note says so and the exit code is 0. It is 2 if `services` is missing, or if the key is
most likely a typo. So a script looks at the output. This one stops if a service has no `restart`:

<!-- file: server.yml -->
```yaml
services:
  web:
    image: nginx:1.27
    restart: always
  worker:
    image: shop/worker:2.1
```

<!-- file: check-restart.sh -->
```sh
set -e
found=$(confq get --path server.yml 'services[*]' --without 'services[*].restart')
test -z "$found" || { echo "no restart: $found"; exit 1; }
```

```console
$ sh check-restart.sh || echo "exit code $?"
no restart: services.worker
exit code 1
$ confq set server.yml services.worker.restart always
note: server.yml: services.worker.restart is a new key
changed server.yml (1 line added, 6 stay exactly as they are)
$ sh check-restart.sh && echo "exit code $?"
note: server.yml: nothing found, 2 entries looked at
exit code 0
```

If `server.yml` cannot be read, confq ends with 2, and `set -e` stops the script there. Do not put a `!` in front of the call, because it
also turns an error into a success.

## Stop if a value is not right

With `--dry-run`, `set` prints the lines that would change on standard output, and nothing if everything is right. So this script fails if a
service has another `restart`, and writes nothing:

<!-- file: check-value.sh -->
```sh
set -e
found=$(confq set server.yml 'services[*].restart' unless-stopped --dry-run)
test -z "$found" || { echo "$found"; exit 1; }
```

```console
$ sh check-value.sh 2> /dev/null || echo "exit code $?"
--- server.yml
+++ server.yml (changed)
@@ -1,7 +1,7 @@
 services:
   web:
     image: nginx:1.27
-    restart: always
+    restart: unless-stopped
   worker:
     image: shop/worker:2.1
-    restart: always
+    restart: unless-stopped
exit code 1
$ confq set server.yml 'services[*].restart' unless-stopped
server.yml:4  services.web.restart     changed
server.yml:7  services.worker.restart  changed
changed server.yml (2 lines changed, 5 stay exactly as they are)
$ sh check-value.sh 2> /dev/null && echo "exit code $?"
exit code 0
```

With `--format json`, `changes` is `[]` then.

## Environment variables

| Variable | What it does |
|---|---|
| `VISUAL`, `EDITOR` | the editor for `confq edit`, `VISUAL` counts first |
| `NO_COLOR` | no colours |
| `CI` | no colours, and `confq compose.yml` prints paths |
| `TERM=dumb` | no colours, and the interactive view works line by line |
| `CONFQ_PLAIN` | the interactive view works line by line |
| `XDG_STATE_HOME` | another folder than `~/.local/state` for [the key of confq](files.md#if-a-run-is-stopped) |
| `TMPDIR` | the folder for the text that is open in your editor |

## JSON

`--format json` works for `get`, `paths`, `set`, `delete`, `rename`, `move`, `sort`, `patch`, `split --dry-run`, `check`, `diff`, `merge`,
`lint`, `validate` and `log`.

```console
$ confq get compose.yml 'services[*].image' --format json
[
  {"file": "compose.yml", "document": null, "path": "services.web.image", "line": 3, "type": "str", "value": "nginx:1.27", "data": "nginx:1.27"},
  {"file": "compose.yml", "document": null, "path": "services.db.image", "line": 6, "type": "str", "value": "postgres:17", "data": "postgres:17"}
]
```

`get` and `paths` always print a list, also for one value, and `[]` if there is none. After an error, it is an object with `errors` instead,
as below. With JSON, `get` leaves out no maps and no lists, and a text over several lines is no error.
`confq get compose.yml '' --format json` prints the whole file. For the same path, both have the same entry, so `paths` shows the value
behind an alias too. Only for `.env` files, and for others that often hold passwords, such as `.npmrc`, `paths` gives no value.

With [jq](https://jqlang.org), `.[]` is every value and `.[0]` the first one:

<!-- not run: needs jq -->
```sh
confq get compose.yml 'services[*].image' --format json | jq -r '.[].data'          # nginx:1.27 and postgres:17
confq get compose.yml services --format json | jq '.[0].data | keys'                # ["db", "web"]
confq get k8s '[**].image' --format json | jq -r '.[] | "\(.file) \(.data)"'        # each image with its file
```

| Field | What it is |
|---|---|
| `file` | the file, or `standard input` |
| `document` | the name or the number for `--document`, null if the file has only one document |
| `path`, `line` | the place of the value. An alias is where it stands, and not where its anchor is |
| `type` | `str`, `int`, `float`, `bool`, `null`, `map`, `seq`, `timestamp` for a date in TOML, `expression` in [Terraform](terraform.md), or another tag such as `!Ref`, or `binary` for `!!binary` |
| `value` | the text without its quotes, `""` for null, and null for a map or a list |
| `data` | what a program with YAML 1.2 reads. Aliases and merge keys (`<<`) are followed |
| `entries` | only with `paths --depth` and `paths --comments`, in place of `data`: the number of entries in a map or list |
| `comments` | [the comments at the value](scripts-and-agents.md#comments-at-a-value), if there are some, each with its `line` and its `text`. `text` is null if the comment is not shown. For `.env` and INI files, only with `--comments` |

| In the file | `value` | `data` |
|---|---|---|
| `1.10` | `"1.10"` | `1.10` |
| `no`, `2026-12-24` | the text | the text |
| `~` or nothing | `""` | `null` |
| `0x1F`, `0123` | the text | `31`, `123` |
| `.inf`, `.nan` | the text | the text, because JSON has no such number |
| `!Ref web` | `"web"` | `"web"` |
| `{{ name }}` | the text | the text |
| `var.name` in a `.tf` file | `"var.name"` | `"${var.name}"` |
| `backend "s3" { }` in a `.tf` file | null | `[{}]`, a list also for a single block |

For a version, take `value`, because many programs make 1.1 of the number 1.10. `confq why` shows what programs with YAML 1.1 read. If a
map or a list has tags such as `!Ref` in it, `data` is without them, and a note says so.

In a template of Helm or Jinja, `paths --format json` lists what is written in the file, with an action such as `{{ .Values.image }}` as a
text, and not what the template makes of it. `get` refuses the same values as without JSON.

The exit code is 2 if JSON cannot hold the data: if a map in `data` has a key or a `<<` twice, if a value contains itself, or if all values
from one file together would become more than 10 MB plus ten times its size, for example through aliases. For a folder, the list has the
other files then, as it does if one cannot be read. `paths` lists both values of a key that is there twice.

`set`, `delete`, `rename`, `move`, `sort` and `patch` print what they changed, here with the values, because it is a dry run:

```console
$ confq set compose.yml services.web.image nginx:1.29 services.db.restart always --dry-run --format json
{
  "written": false,
  "changes": [
    {"file": "compose.yml", "document": null, "path": "services.web.image", "change": "changed", "old": "nginx:1.27", "old_line": 3, "new": "nginx:1.29", "new_line": 3},
    {"file": "compose.yml", "document": null, "path": "services.db.restart", "change": "added", "new": "always", "new_line": 7}
  ],
  "skipped": []
}
```

| Field | What it is |
|---|---|
| `written` | true if a file was written. False after a dry run, and if everything was right already |
| `changes` | what is different in the end, each value once, with `file`, `document` and `path` as for `get` |
| `change` | `changed`, `added` or `removed` |
| `old_line`, `new_line` | the line in the old and in the new file, if the value is there |
| `object` | kind and name of the object that has the value, such as `Deployment/mail`, if it has both |
| `comments` | [the comments at this place](scripts-and-agents.md#comments-at-a-value), if there are some, with their lines in the file that has the value. Not for `.env` and INI files |
| `old`, `new` | the text that `get` prints, without its last line break. Only with `--dry-run`, because a value could be a password in a public log |
| `skipped` | files in a folder that were left out: `reason` is `template`, `link` or, for a Markdown file, `no-yaml` |

Notes stay on standard error, and the exit codes are the same as without JSON. One of them is here as data too: a new key that the program
behind the file does [not know](changing-values.md#a-new-key-with-a-typing-mistake). The field `notes` is only there if there is such a key:

```console
$ confq set compose.yml services.db.restrat always --dry-run --format json 2> /dev/null
{
  "written": false,
  "changes": [
    {"file": "compose.yml", "document": null, "path": "services.db.restrat", "change": "added", "new": "always", "new_line": 7}
  ],
  "skipped": [],
  "notes": [
    {"code": "unknown-key", "file": "compose.yml", "document": null, "path": "services.db.restrat", "line": 7, "meant": "restart", "message": "Compose does not know services.db.restrat, did you mean restart"}
  ]
}
```

`code` is always `unknown-key` so far, `line` is the one in the new file, and `meant` is null if no known key is similar. The words in
`message` can change with every version.

If `get` refuses a value, such as `{{ name }}` in a
template, `old` and `new` have it as it is in the file. With `-` as the file, `--format json` needs `--dry-run`.

An entry with a new path, from `rename` or `move`, is one `removed` and one `added`. After `sort`, the map or the list is `changed`.

For `patch`, `path` has the real position too, so a new item at `/ports/-` is `ports[2]`: for `removed` the position in the old file,
otherwise the one in the new file. A `move` is one `removed` and one `added`, and a value at the place of a removed one is
`changed`. What a later operation removes again is not listed, and there are no lines and no values.

After an error, every command prints the errors in place of the list. Nothing was written then, unless only the
list could not be printed, for example into a file on a full disk:

```console
$ confq set compose.yml 'services.*.restart' always --format json 2> /dev/null
{
  "errors": [
    {"message": "compose.yml: there is nothing at services.*: the keys are web, db", "code": null, "tips": ["every entry is [*]: confq set compose.yml 'services[*].restart' always --format json"], "command": "confq set compose.yml 'services[*].restart' always --format json"}
  ]
}
```

`code` is `other-value` if the file has the key of a `--where`, or of a `test` in a patch, but with another value. Otherwise it is null, and
other codes can come.

`command` is your own command with all its flags and a correction, such as the right key or `--create`, for you to check. It is null if confq
knows none. Any other command is only in `tips`: one that shows something, opens an editor, is an example for one of several documents, or
writes in spite of a stop, such as with `--yaml` or `--text`. The words in `message` and `tips` can change with every version, the fields and
the exit code do not.
The same error stands on standard error, for a file that cannot be read also with a possible repair. If a list is on standard output already,
such as for a folder with one broken file, the errors are only there.

For `diff`, `new.yml` is `compose.yml` with `nginx:1.29`:

<!-- run
printf 'services:\n  web:\n    image: nginx:1.29\n    environment: {DEBUG: no}\n  db:\n    image: postgres:17\n' > new.yml
-->
```console
$ confq diff compose.yml new.yml --format json
{
  "complete": true,
  "differences": [
    {"change": "changed", "path": "services.web.image", "old": "nginx:1.27", "old_line": 3, "new": "nginx:1.29", "new_line": 3}
  ]
}
```

`change` is `changed`, `added`, `removed` or `moved`, with the new position in `to`. With several documents there is also `document`. `old`
and `new` have at most 60 characters of the text. A longer one is cut around the first difference, with `…` where something is missing, so
read the whole value with `confq get`. After 1000 differences the list stops and `complete` is false.

```console
$ confq split compose.yml --at services -o services
created services/web.yml
created services/db.yml
the way back: confq combine services --into compose.yml --at services
$ confq set services/web.yml image nginx:1.29
changed services/web.yml (1 line changed, 1 stays exactly as it is)
$ confq check compose.yml services --at services --format json 2> /dev/null
{
  "fits": false,
  "parts": 2,
  "problems": [
    {
      "file": "services/web.yml",
      "problem": "different",
      "differences": [
        {"change": "changed", "path": "image", "old": "nginx:1.27", "old_line": 1, "new": "nginx:1.29", "new_line": 1}
      ]
    }
  ]
}
```

`problem` is `different`, `missing` (there is no such part), `new` (there is no entry in `compose.yml`) or `unreadable`. A part that is
plain text has `line` in place of `differences`.

```console
$ confq split compose.yml --dry-run --format json
{
  "files": [
    {
      "file": "services.yml",
      "action": "create",
      "document": 1,
      "path": "services",
      "line": 2
    }
  ]
}
```

`action` is `create`, `overwrite` or `unchanged`.

```console
$ confq lint compose.yml --format json 2> /dev/null
[
  {
    "file": "compose.yml",
    "line": 4,
    "column": 26,
    "rule": "boolean-word",
    "message": "Programs with YAML 1.1 read no as false, others read it as text.",
    "fix": "Write \"no\" in quotes if it is a text, or false if it is a switch.",
    "document": null,
    "path": "services.web.environment.DEBUG",
    "meant": null,
    "missing": [],
    "changes": [],
    "command": null
  }
]
```

`validate` has the same fields. These need an explanation:

| Field | What it is |
|---|---|
| `document`, `path` | the key or the value, as for `get`. `path` is null if the finding is about the text of the file, such as a missing quote |
| `meant` | the name that was probably meant, or null |
| `missing` | the keys that the map at `path` needs, otherwise `[]` |
| `command` | the command that repairs it, for you to check. Null if confq knows none, if two are possible as in the example, or if it would show a value that the message does not show |
| `changes` | what `command` changes, as for `set`, but without `old`. `new` is there if the text becomes another one, and `type` if only the type does. Without `new_line`, the command decides where the entry goes. For a file that cannot be read, these are its lines, and `path` is null |

If more than 10 files cannot be read, only the first 10 have a `command`.

If a file cannot be opened, the list has the findings of the others, and the exit code is 2. GitHub code
scanning wants `--format sarif`, and GitLab `--format gitlab`.

<!-- run
git init -q && git add compose.yml
export GIT_AUTHOR_NAME=Ada GIT_AUTHOR_EMAIL=ada@example.org GIT_COMMITTER_NAME=Ada GIT_COMMITTER_EMAIL=ada@example.org
export GIT_AUTHOR_DATE='2026-12-01 10:00:00 +0100' GIT_COMMITTER_DATE='2026-12-01 10:00:00 +0100'
git commit -q -m 'start the shop'
-->
```console
$ confq log compose.yml services.web.image --format json
{
  "file": "compose.yml",
  "document": null,
  "path": "services.web.image",
  "changes": [
    {
      "commit": "1a299ea81f82d281c206bd0d0f5e4a2ee2e01fe6",
      "author": "Ada",
      "email": "ada@example.org",
      "date": "2026-12-01T10:00:00+01:00",
      "committed": "2026-12-01T10:00:00+01:00",
      "subject": "start the shop",
      "change": "added",
      "file": "compose.yml",
      "document": null,
      "path": "services.web.image",
      "new": {
        "value": "nginx:1.27",
        "type": "str",
        "raw": "nginx:1.27",
        "values": 1,
        "line": 3
      }
    }
  ],
  "skipped": [],
  "ends_at": [],
  "notes": []
}
```

`change` is `added`, `changed`, `removed`, `renamed`, `moved`, `copied`, `comment` or `present`. `comment` only comes with `--comments`, and
`present` means that the value was there already where the history ends, as in a shallow clone.

`commit` is null for changes that are not committed. A `renamed`, `moved` or `copied` value has its old place in `from`, and a `removed` one
its new place in `to` if there is one. `old` and `new` are complete here, but have no value for a `.env` file. `skipped` names versions that
could not be read, and `ends_at` the oldest commits of a shallow clone.

Lines and columns start at 1. A minor version can add fields, so ignore the ones you do not know.

## Open places of a merge

In the middle of a git conflict, `confq merge FILE --format json` lists what both sides changed in different ways. The exit code is 1 while
a side is missing. `--dry-run` adds the lines of each version, because a password could be in them:

<!-- run
git init -q && git config user.name Ada && git config user.email ada@example.org
printf 'image: nginx:1.27\nreplicas: 1\n' > web.yml && git add web.yml && git commit -q -m "start"
git switch -q -c update && printf 'image: nginx:1.29\n' > web.yml && git commit -q -a -m "update"
git switch -q - && printf 'image: nginx:1.28\nreplicas: 3\n' > web.yml && git commit -q -a -m "three"
git merge update > /dev/null || true
-->
```console
$ confq merge web.yml --dry-run --format json 2> /dev/null || echo "exit code $?"
{
  "written": false,
  "open": [
    {"file": "web.yml", "path": "image", "what": "value", "base": {"line": 1, "type": "str", "text": "image: nginx:1.27"}, "ours": {"line": 1, "type": "str", "text": "image: nginx:1.28"}, "theirs": {"line": 1, "type": "str", "text": "image: nginx:1.29"}},
    {"file": "web.yml", "path": "replicas", "what": "value", "base": {"line": 2, "type": "int", "text": "replicas: 1"}, "ours": {"line": 2, "type": "int", "text": "replicas: 3"}, "theirs": null}
  ],
  "reason": null,
  "changes": []
}
exit code 1
$ confq merge web.yml --theirs image --ours replicas --format json 2> /dev/null
{
  "written": true,
  "open": [],
  "reason": null,
  "changes": [
    {"place": "image", "by": "theirs"},
    {"place": "replicas", "by": "ours"}
  ]
}
```

| Field | What it is |
|---|---|
| `written` | true if the file was written |
| `open` | the places without a side. Give each `path` to `--ours` or `--theirs`, all in one call |
| `what` | `value`, or `comment` if only the comment of this entry is open |
| `base`, `ours`, `theirs` | the entry in this version, null if it is not there. `line` is the line of its key, `type` as for `get` |
| `text` | the lines of the entry with the comment above it, only with `--dry-run` |
| `reason` | null, or why a side for each place is not enough. Then somebody has to repair the marks in the file |
| `changes` | after the merge, what comes from where: `by` is `ours`, `theirs` or `both` |

## JSON Patch

`confq patch` applies all operations of a [JSON Patch](https://www.rfc-editor.org/rfc/rfc6902) or none. The patch can be JSON or YAML:

<!-- file: patch.yml -->
```yaml
- {op: test, path: /services/db/image, value: postgres:17}
- {op: replace, path: /services/web/image, value: nginx:1.29}
- {op: remove, path: /services/web/environment}
```

```console
$ confq patch compose.yml patch.yml
changed compose.yml (1 line changed, 1 removed, 4 stay exactly as they are)
$ confq get compose.yml /services/web
image: nginx:1.29
```

Its paths work in all other commands too. If a `test` fails, nothing is written and the exit code is 1. A patch with 1000 operations can
[take 10 to 20 seconds](how-it-works.md#limits).
