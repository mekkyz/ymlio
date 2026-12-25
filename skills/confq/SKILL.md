---
name: confq
description: Reads and changes YAML, JSON, TOML, HCL, .env and INI files with the command line program confq, so that comments and all other lines stay as they are. Use it to look up, set, add, delete or rename values in compose.yml, Kubernetes files, Helm values, workflows, package.json, tsconfig.json, Cargo.toml, pyproject.toml, main.tf, terraform.tfvars, .env, setup.cfg, .gitmodules or the YAML at the top of Markdown files, in one file or in a whole folder, to find out who changed a value, and to repair a file that does not load.
---

# confq

Change YAML, JSON, TOML, HCL, `.env` and INI files with `confq`, not with sed, with a script or by writing the file again. You do not have to
read a file before or after a change: `paths` shows where a value is, and each command says what it changed. If `confq version` finds no
program, ask before you install it from <https://github.com/mekkyz/confq>.

```sh
confq paths compose.yml                              # every value with its path
confq get compose.yml services.web.image
confq set compose.yml services.web.image nginx:1.29 services.web.tty true   # change or add
confq set compose.yml services.cache.image redis:7 --create                 # with the map around it
confq set compose.yml 'services.web.ports[+]' 8443:443                      # a new item at the end
confq set compose.yml 'services.web.environment[PORT=]' PORT=8000           # the item - PORT=80
echo '[{op: add, path: /services/web/ports/0, value: "81:81"}]' | confq patch compose.yml -   # in front of item 0
confq set ci.yml 'jobs.test.steps[0].run' --stdin < test.sh                 # a script with all its lines
confq delete compose.yml services.cache              # a note names other places with this name
confq rename compose.yml services.db data            # the same, use set for them
confq move compose.yml services.web.environment x-environment
confq set .env DB_PASSWORD --stdin < password.txt    # a password that no output shows
confq diff old.yml new.yml                           # only what is different in meaning
confq log compose.yml services.web.image             # who changed it, when and why, from git
confq lint compose.yml                               # why a file does not load, --repair or --repair=2 writes a repair it shows
confq validate compose.yml                           # keys and values that Compose, Kubernetes, GitHub or GitLab does not know
confq validate compose.yml --format json             # the same as data, "command" repairs the finding, also for lint

# all .yml and .yaml files in a folder, for others a pattern such as 'packages/**/package.json', '**/Cargo.toml' or 'docs/**/*.md'
confq set k8s spec.replicas 3 --where kind=Deployment --without metadata.name=worker
confq set k8s '[**].containers[*].tty' true --without '[**].containers[*].tty' --create   # only where it is missing
confq set k8s '[**].image' ghcr.io/shop/web:2.0 --where '[**].image=ghcr.io/shop/web:1.9' # only this old value
confq set k8s '[**].image' 'ghcr.io/shop/*:2.1' --tag                                     # a new tag for many images
confq delete k8s/shop.yml --document Service/web --whole                                  # one of several objects
```

- `[*]` is every entry, `[**]` any depth, `containers[name=web]` the item with this name. Such paths need single quotes in a shell. A path
  that `paths` prints can be copied as it is. The value of a new key can be `'[a, b]'` or `'{a: 1}'`.
- For a text over several lines, use `--stdin` or `--text`. Without them it keeps its lines too, but `echo: x` in it can make it a map.
- In `.toml`, `.tf`, `.tfvars`, `.hcl`, `.env` and INI files, only `get`, `paths`, `set`, `delete`, `lint`, `diff` and `log` work, in all but HCL
  also `rename`, and in `.toml` also `sort`.
- `-` as the file is standard input. If it is not YAML or JSON, say what it is: `confq get - package.version --language toml < Cargo.toml`.
- In `.env`, `.npmrc` and others that often have a password, only `get` shows a value.
- After a change, a note such as `Compose does not know services.db.restrat, did you mean restart` is about a key that you have just written.
  Correct it.
- `--dry-run` shows the change and writes nothing.
- Exit code 0: done, or right already. 1: a finding or a difference. 2: an error, nothing was written. The tip in the message often has the
  corrected command.
- There is no backup file. `git diff` shows a change.

`confq COMMAND --help` says more about a command.
