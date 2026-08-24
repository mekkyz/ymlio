# ymlio for scripts and AI agents

Each command changes only the lines that it has to, and comments stay. `ymlio paths` shows where a value is, so nobody has to read the
whole file first.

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

| To | Command |
|---|---|
| list every value with its path | `ymlio paths compose.yml`, and `--depth 2` for an outline |
| read a value | `ymlio get compose.yml services.web.image` |
| change or add values, all of them or none | `ymlio set compose.yml services.web.image nginx:1.29 services.web.tty true` |
| add a key and the map around it, which is missing too | `ymlio set compose.yml services.cache.image redis:7 --create` |
| add an item at the end of a list | `ymlio set compose.yml 'services.web.ports[+]' 8443:443` |
| put an item in front of another one | `echo '[{op: add, path: /services/web/ports/0, value: "81:81"}]' \| ymlio patch compose.yml -` |
| change an item such as `- PORT=80` | `ymlio set compose.yml 'services.web.environment[PORT=]' PORT=8000` |
| remove an entry with its comments | `ymlio delete compose.yml services.db`, a note says where its name still is, such as in `depends_on` |
| rename a key | `ymlio rename compose.yml services.db data`, with the same note |
| move an entry | `ymlio move compose.yml services.web.environment x-environment` |
| set one password without showing it | `ymlio set .env DB_PASSWORD --stdin < password.txt`, a line break at the end is left out |
| see what is really different | `ymlio diff old.yml new.yml` |
| find out who changed a value, when and why | `ymlio log compose.yml services.web.image` |
| find out why a file does not load | `ymlio lint compose.yml`, `--repair` writes the repair that it shows, and `--repair=2` the second one, which gives other data |
| find keys that Compose, Kubernetes, GitHub or GitLab does not know | `ymlio validate compose.yml` |

A new key in a map that is there needs no `--create`, but a new key in a folder or with a star does. A text stays a text. In place of
anything else, and for a new key, `8080` is a number, `true` a switch and `'[a, b]'` a list, and `--text` makes a text of it.

`FILE` can also be a folder, which means its `.yml` and `.yaml` files, or a pattern such as `'packages/**/package.json'`:

| To change | Command |
|---|---|
| one kind of object | `ymlio set k8s spec.replicas 3 --where kind=Deployment` |
| all but one | `ymlio set k8s spec.replicas 3 --where kind=Deployment --without metadata.name=worker` |
| one object of a file | `ymlio set k8s/shop.yml spec.replicas 3 --document Deployment/web`, and `ymlio delete k8s/shop.yml --document Service/web --whole` removes one |
| only what is still the old value | `ymlio set ci.yml '[**].uses' actions/checkout@v5 --where '[**].uses=actions/checkout@v4'` |
| only where a key is missing | `ymlio set k8s '[**].containers[*].tty' true --without '[**].containers[*].tty' --create` |
| the tag of images | `ymlio set k8s '[**].image' 'ghcr.io/shop/*:2.0' --tag` |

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
$ ymlio set compose.yml services.db.image postgres:18 --dry-run
--- compose.yml
+++ compose.yml (changed)
@@ -6,4 +6,4 @@
       - PORT=80
     depends_on: [db]
   db:
-    image: postgres:17
+    image: postgres:18
dry run, nothing was written (1 line changed, 8 stay exactly as they are)
$ ymlio set compose.yml services.db.image postgres:18
changed compose.yml (1 line changed, 8 stay exactly as they are)
```

The exit code is 0 if all is right, also if it was right before, 1 for a finding or a difference, and 2 for an error. After an error nothing
was written, also in a folder. `lint` gives 1 as long as it finds something, also after a repair.

Values are on standard output, messages on standard error, and only `ymlio edit` asks something. `--format json` gives each change with its
line, and for an error or a finding often the command that corrects it. All of this [stays the same](stability.md) in every version 1.x. There is more about
[each field](programs.md#json) and [a second run](programs.md#exit-codes).

There is no backup file: `git diff` shows a change, and `git restore` takes back all that is not committed.

## Tell an agent about it

[SKILL.md](../skills/ymlio/SKILL.md) has the usual commands in the open form that many AI agents find by themselves. To use it, copy the
folder `skills/ymlio` to the place where your agent looks for skills. Without it, two lines in AGENTS.md are enough:

```text
Change YAML, JSON, TOML, HCL, .env and INI files with ymlio, not with sed or by writing the file again. Comments and all other lines stay.
`ymlio --help` shows the usual commands. It says what it changed, so there is no need to read the file again.
```
