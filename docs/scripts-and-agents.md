# confq for scripts and AI agents

This gives an AI agent such as Claude Code, Codex, Cursor or GitHub Copilot [the instructions for confq](../skills/confq/SKILL.md), and asks
which one you have. It needs [gh](https://cli.github.com) 2.90 or newer:

<!-- not run: loads from the internet -->
```sh
gh skill install mekkyz/confq confq
```

From then on you can say "use nginx 1.29 in compose.yml", and the agent does this:

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: ghcr.io/shop/web:1.9 # set by the release
    ports: ["8080:80"]
    environment:
      - PORT=80
    depends_on: [db]
  db:
    image: postgres:17
```

```console
$ confq set compose.yml services.web.image nginx:1.29
changed compose.yml (1 line changed, 8 stay exactly as they are)
```

Each command changes only the lines that it has to, and comments stay. `confq paths` shows where a value is, so nobody has to read the
whole file first. [Other ways to install the instructions](#tell-an-agent-about-it), and [rules so that an agent need not ask for each
call](#commands-that-only-read), are below.

| To | Command |
|---|---|
| list every value with its path | `confq paths compose.yml`, and `--depth 2` for an outline |
| read a value | `confq get compose.yml services.web.image`, and `--comments` for the comments there |
| change or add values, all of them or none | `confq set compose.yml services.web.image nginx:1.29 services.web.tty true` |
| add a key and the map around it, which is missing too | `confq set compose.yml services.cache.image redis:7 --create` |
| add an item at the end of a list | `confq set compose.yml 'services.web.ports[+]' 8443:443` |
| put an item in front of another one | `echo '[{op: add, path: /services/web/ports/0, value: "81:81"}]' \| confq patch compose.yml -` |
| write a script over several lines | `confq set ci.yml 'jobs.test.steps[0].run' --stdin < test.sh`, or the lines as VALUE with `--text` |
| change an item such as `PORT=80` | `confq set compose.yml 'services.web.environment[PORT=]' PORT=8000` |
| remove an entry with its comments | `confq delete compose.yml services.db`, a note says where its name still is, such as in `depends_on` |
| rename a key | `confq rename compose.yml services.db data`, with the same note |
| move an entry | `confq move compose.yml services.web.environment x-environment` |
| set one password without showing it | `confq set .env DB_PASSWORD --stdin < password.txt`, a line break at the end is left out |
| see what is really different | `confq diff old.yml new.yml` |
| find out who changed a value, when and why | `confq log compose.yml services.web.image` |
| find out why a file does not load | `confq lint compose.yml`, `--repair` writes the repair that it shows, and `--repair=2` the second one, which gives other data |
| find keys that the program behind the file does not know | `confq validate compose.yml` |

A new key in a map that is there needs no `--create`, but a new key in a folder does. A text stays a text. In place of
anything else, and for a new key, `8080` is a number, `true` a switch and `'[a, b]'` a list, and `--text` makes a text of it. A text over
several lines keeps all of them, but if one could be a map, such as `echo: x`, only with `--text`.

`FILE` can also be a folder, which means its `.yml` and `.yaml` files, or a pattern such as `'packages/**/package.json'`:

| To change | Command |
|---|---|
| one kind of object | `confq set k8s spec.replicas 3 --where kind=Deployment` |
| all but one | `confq set k8s spec.replicas 3 --where kind=Deployment --without metadata.name=worker` |
| one object of a file | `confq set k8s/shop.yml spec.replicas 3 --document Deployment/web`, and `confq delete k8s/shop.yml --document Service/web --whole` removes one |
| only what is still the old value | `confq set ci.yml '[**].uses' actions/checkout@v5 --where '[**].uses=actions/checkout@v4'` |
| only where a key is missing | `confq set k8s '[**].containers[*].tty' true --without '[**].containers[*].tty' --create` |
| the tag of images | `confq set k8s '[**].image' 'ghcr.io/shop/*:2.0' --tag` |

`[*]` is every entry, `[**]` any depth, and `containers[name=web]` the item with this name. You can copy each path that `paths` prints, in
single quotes if it has a bracket, a star or a quote in it. [All about paths](path-syntax.md)

## Other files

- [JSON](json.md) such as `tsconfig.json`: the same commands, and comments stay.
- [TOML](toml.md) such as `Cargo.toml`, with paths such as `dependencies.serde.version`: `get`, `paths`, `set`, `delete`, `rename`, `sort`,
  `lint`, `diff` and `log`. The version of a dependency becomes a text, also if it is `1`.
- [`.env`](env.md) and [INI](ini.md) such as `app.ini`, `setup.cfg` and `.gitmodules`, with paths such as `server.port` and
  `submodule.lib/ui.url`: the same without `sort`. Of files that often have a password, such as `.env` and `.npmrc`, only `get` shows a
  value.
- [HCL](terraform.md) such as `main.tf` and `terraform.tfvars`, with paths such as `module.vpc.version`: the same as in TOML without `rename`
  and `sort`.

## Read the answer

A change shows no values, because one could be a password in a public log. `--dry-run` shows the new lines and writes nothing:

```console
$ confq set compose.yml services.db.image postgres:18 --dry-run
--- compose.yml
+++ compose.yml (changed)
@@ -6,4 +6,4 @@
       - PORT=80
     depends_on: [db]
   db:
-    image: postgres:17
+    image: postgres:18
dry run, nothing was written (1 line changed, 8 stay exactly as they are)
$ confq set compose.yml services.db.image postgres:18
changed compose.yml (1 line changed, 8 stay exactly as they are)
```

The exit code is 0 if all is right, also if it was right before, 1 for a finding or a difference, and 2 for an error. After an error nothing
was written, also in a folder. `lint` gives 1 as long as it finds something, also after a repair.

Values are on standard output, messages on standard error, and only `confq edit` asks something. `--format json` gives each change with its
line, and for an error or a finding often the command that corrects it. All of this [stays the same](stability.md) in every version 1.x. There is more about
[each field](programs.md#json) and [a second run](programs.md#exit-codes).

If `set`, `patch`, `rename` or `move` writes a key that Kubernetes or Compose does not know, or one that looks like a typing mistake of a
key of GitHub, GitLab, Helm or Kustomize, the last line on standard error says so. The exit code is still 0:

```console
$ confq set compose.yml services.db.restrat always
note: compose.yml: services.db.restrat is a new key
changed compose.yml (1 line added, 9 stay exactly as they are)
note: compose.yml: line 10: Compose does not know services.db.restrat, did you mean restart
```

With `--format json`, it is an entry of `notes` with the code `unknown-key`. This field is only there if there is such a key, so `jq` needs a
question mark:

<!-- not run: needs jq -->
```sh
confq set compose.yml services.db.restrat always --format json | jq -r '.notes[]? | "\(.path) \(.meant)"'   # services.db.restrat restart
```

There is no backup file: `git diff` shows a change, also a password in it, and `git restore` takes back all that is not committed.

## Comments at a value

Often a comment says why a value is as it is. Whoever only calls `get` and `set` does not see the file, so `--comments` shows the comments
directly above a value and the ones on its line:

<!-- file: deploy.yml -->
```yaml
spec:
  replicas: 5  # never less than 3
  # image: ghcr.io/shop/web:1.8
  image: ghcr.io/shop/web:1.9
# made by the release script, do not edit
labels:
  version: "1.9"
```

```console
$ confq get deploy.yml spec.replicas --comments
# never less than 3
5
$ confq paths deploy.yml --comments
note: deploy.yml: line 3: this comment is not shown, because it could be an old value or a password
spec.replicas	5	# never less than 3
spec.image	ghcr.io/shop/web:1.9
labels	{1 key}	# made by the release script, do not edit
labels.version	1.9
$ confq get deploy.yml spec.replicas --format json
[
  {"file": "deploy.yml", "document": null, "path": "spec.replicas", "line": 2, "type": "int", "value": "5", "comments": [{"line": 2, "text": "# never less than 3"}], "data": 5}
]
```

In `paths`, the comments are the last column, and a map or a list has a line too if it has some. In JSON, they are always there.

If you change something and a comment there looks like a warning, a note shows it, also with `--dry-run`. That is a comment with words such
as `do not`, `never`, `must`, `generated` or `in sync`. One that forbids a change, such as `do not edit`, also counts for everything in the
map below it:

```console
$ confq set deploy.yml spec.replicas 2 --dry-run
note: deploy.yml: line 2: this comment looks like a warning: # never less than 3
--- deploy.yml
+++ deploy.yml (changed)
@@ -1,5 +1,5 @@
 spec:
-  replicas: 5  # never less than 3
+  replicas: 2  # never less than 3
   # image: ghcr.io/shop/web:1.8
   image: ghcr.io/shop/web:1.9
 # made by the release script, do not edit
dry run, nothing was written (1 line changed, 6 stay exactly as they are)
$ confq set deploy.yml labels.version 2.0
note: deploy.yml: line 7: the old value is a text, so 2.0 is written as a text too, use --yaml if it is something else
note: deploy.yml: line 5: this comment looks like a warning: # made by the release script, do not edit
changed deploy.yml (1 line changed, 6 stay exactly as they are)
```

A comment can have a password in it, for example an old value that somebody switched off. So these are not shown:

- a comment that could be a line of a file, such as `# image: web`, `# PORT=80` or `# - web`, and the lines that belong to it
- a single word or number behind a value, and what follows `was` or `old`
- a comment about a password, or at a value with a name such as `password`, `apiKey` or `DB_TOKEN`
- in `.env` and INI files, all comments, as long as nobody asks with `--comments`

In all others, `...` stands for each word that could be a password, such as `hunter2`. A note names the lines of the comments that are not
shown. This is a good guess and no promise: a password that looks like an everyday word in the middle of a sentence is shown.

A comment in the first line of a file is most often about the whole file, so it gives no note. But if a comment at the top says that
the file is generated or not to be edited, a note tells that the change can be lost.

## Tell an agent about it

`gh skill install` can do it without a question too, here for all projects of one agent. Other names are `codex`, `cursor`, `gemini-cli`,
`github-copilot` and `opencode`, and `gh skill update` gets a newer version:

<!-- not run: loads from the internet -->
```sh
gh skill install --agent claude-code --scope user mekkyz/confq confq
```

Gemini CLI can do it without `gh`:

<!-- not run: loads from the internet -->
```sh
gemini skills install https://github.com/mekkyz/confq.git --path skills/confq
```

An agent in an app without a terminal, such as Claude Desktop, needs [`confq mcp`](mcp.md).

For any other agent, copy the folder `skills/confq` to the place where it looks for skills, often `.agents/skills`. Without the folder, a
few lines in AGENTS.md are enough:

```text
Change YAML, JSON, TOML, HCL, .env and INI files with confq, not with sed or by writing the file again. Comments and all other lines stay.
`confq --help` shows the usual commands. It says what it changed, so there is no need to read the file again.
`confq get FILE PATH --comments` shows the comments at a value. Follow them, or ask.
```

## Commands that only read

With these rules an agent need not ask before it looks something up or tries a change. If `--dry-run` stands directly after the command,
nothing is written, whatever follows. For Claude Code, in `.claude/settings.json`:

```json
{
  "permissions": {
    "allow": [
      "Bash(confq get *)",
      "Bash(confq paths *)",
      "Bash(confq why *)",
      "Bash(confq diff *)",
      "Bash(confq log *)",
      "Bash(confq lint *)",
      "Bash(confq validate *)",
      "Bash(confq check *)",
      "Bash(confq set --dry-run *)",
      "Bash(confq delete --dry-run *)",
      "Bash(confq rename --dry-run *)",
      "Bash(confq move --dry-run *)",
      "Bash(confq sort --dry-run *)",
      "Bash(confq patch --dry-run *)"
    ],
    "ask": ["Bash(confq lint *--repair*)", "Bash(confq get *.env*)"]
  }
}
```

The two at the end still ask: `lint --repair` writes, and `get` shows the passwords of a `.env` file.

Codex looks only at the start of a command, so `lint` needs `--dry-run` there too. In `~/.codex/rules/confq.rules`:

```text
prefix_rule(pattern = ["confq", ["get", "paths", "why", "diff", "log", "validate", "check"]])
prefix_rule(pattern = ["confq", ["set", "delete", "rename", "move", "sort", "patch", "lint"], "--dry-run"])
prefix_rule(pattern = ["confq", "get", ".env"], decision = "prompt")
```

Other agents have such a list in their own settings, and the same starts of commands fit there.
