---
name: confq
license: MIT
description: Reads and changes values in YAML, JSON, TOML, HCL, .env and INI files with the command line program confq, so that comments and all other lines stay as they are. Use it to look up, set, add, delete or rename values in compose.yml, Kubernetes files, Helm values, workflows, package.json, Cargo.toml, pyproject.toml, main.tf, .env, setup.cfg or the YAML at the top of Markdown files, in one file or a whole folder, to find out who changed a value, and to repair a file that does not load. Not for new files or the text of comments.
---

# confq

Change values with `confq`, not with sed, a script or by writing the file again. You do not have to read a file before or after a change:
`paths` shows where a value is, and each command says what it changed. If `confq version` finds no program, ask before you install it, such
as with `npm install --global @confq/cli`.

Edit the file as usual, without confq, for a new file, for the text of a comment, and where confq stops because of `{{ }}` in a template.

```sh
confq paths compose.yml                              # every value with its path
confq get compose.yml services.web.image
confq get compose.yml services.web.image --comments  # with the comments above it and beside it, also for paths
confq set compose.yml services.web.image nginx:1.29 services.web.tty true   # change or add
confq set compose.yml services.cache.image redis:7 --create                 # with the map around it
confq set compose.yml 'services.web.ports[+]' 8443:443                      # a new item at the end
confq set compose.yml 'services.web.environment[PORT=]' PORT=8000           # the item - PORT=80
echo '[{op: add, path: /services/web/ports/0, value: "81:81"}]' | confq patch compose.yml -   # in front of item 0, /1 is after it
confq set ci.yml 'jobs.test.steps[0].run' --stdin < test.sh                 # a script with all its lines
confq delete compose.yml services.cache              # a note names other places to change
confq delete compose.yml 'services.web.depends_on[*]' --where 'services.web.depends_on[*]=db'   # an item by its value
confq rename compose.yml services.db data            # with the same note
confq set .env DB_PASSWORD --stdin < password.txt    # a password that no output shows
confq diff old.yml new.yml                           # only what is different in meaning
confq log compose.yml services.web.image             # who changed it, when and why, from git
confq lint compose.yml                               # why a file does not load, and possible repairs
confq validate compose.yml                           # what Compose, Kubernetes, GitHub or GitLab does not know, also after a delete

# all .yml and .yaml files in a folder, for others a pattern such as 'packages/**/package.json'
confq set k8s spec.replicas 3 --where kind=Deployment --without metadata.name=worker
confq set k8s '[**].containers[*].tty' true --without '[**].containers[*].tty' --create   # only where it is missing
confq set k8s '[**].image' 'ghcr.io/shop/*:2.1' --tag                    # a new tag for many images
confq delete k8s/shop.yml --document Service/web --whole                 # one of several objects
```

- `[*]` is every entry, as in `'services[*].image'`, `[**]` any depth, `containers[name=web]` the item with this name. Such paths need single
  quotes. You can copy what `paths` prints. The value of a new key can be `'[a, b]'` or `'{a: 1}'`.
- For a text over several lines, use `--stdin` or `--text`. Without them, `echo: x` in it can make it a map.
- `confq set --dry-run FILE PATH VALUE` only shows the change. Put `--dry-run` first, as rules for permissions often read only the start.
- `lint --repair` writes the first repair that `lint` shows, `--repair=2` the second. Look first, their data is different.
- Of `.env`, `.npmrc` and others that often have a password, only `get` shows a value. `git diff` shows them too, so do not use it there.
- Comments often say why a value is as it is. Read them with `--comments` before a change that somebody could have a reason against. If a
  change gives a note with "looks like a warning", such as `# never less than 3`, check if the change is still right, and tell the user.
- A note such as `Compose does not know services.db.restrat, did you mean restart` is about a key that you have just written. Correct it.
- A folder means hidden folders such as `.github` too, a pattern with `**` does not.
- `-` is standard input. If it is not YAML or JSON, say what it is: `confq get - package.version --language toml < Cargo.toml`.
- `patch`, `move` and `validate` are only for YAML and JSON, and `rename` is not for HCL.
- Exit code 0: done, or right already. 1: a finding or a difference. 2: an error, nothing was written. There is no backup file.

`confq COMMAND --help` says more.
