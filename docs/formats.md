# What works in YAML, JSON, TOML, Terraform, .env and INI

confq has the same commands for all of these files, but not every command works in every one.

The name of a file says what it is: `.json`, `.jsonc`, `.json5`, `.jsonl`, `.ndjson` and `.code-workspace` are JSON, `.toml` is TOML, and
`.tf`, `.tofu`, `.tfvars`, `.hcl` and `.nomad` are HCL, the language of [Terraform](terraform.md). `.env.local` is a `.env` file and
`setup.cfg` an [INI file](ini.md). All others are YAML, or JSON [if they look like it](json.md#which-files-are-json).

| Command | YAML | JSON | TOML | HCL | `.env` | INI |
|---|---|---|---|---|---|---|
| `get`, `paths`, `set`, `delete` | yes | yes | yes | yes | yes | yes |
| `set` with a whole map as JSON | yes | yes | yes | yes | no | no |
| `diff`, `log`, `lint` | yes | yes | yes | yes | yes | yes |
| `rename` | yes | yes | yes | no | yes | yes |
| `sort` | yes | yes | yes | no | no | no |
| `move`, `patch`, `edit`, `why` | yes | yes | no | no | no | no |
| `validate`, `split`, `check` | yes | yes | no | no | no | no |
| `merge` with a conflict in one file | yes | yes | no | no | no | no |
| `merge` with three files | yes | yes | only lines | only lines | only lines | only lines |
| `combine` | yes | yes | yes | yes | yes | yes |
| `combine --into` | yes | yes | no | no | no | no |

A command that cannot work in a file says so and changes nothing. The exit code is 2 then.

- `merge` with three files joins the lines of the other formats as git does, and does not look at their values.
- `combine` always writes YAML. A file in another format becomes a text in it, with all its lines, also the ones with passwords.
- In Terraform, other files use the name of a block or a variable. `rename` would not change it there, so it stops.
- In a `.env` file, a line can use the ones above it, as in `URL=http://$HOST`. So `sort` stops.
- In [`.env`](env.md) and INI files, every value is a text. So a map stays a text or stops, and `set` has no `--yaml` and no `--tag` there.
- In TOML and Terraform, what stays the same in a map [keeps its lines and comments](toml.md#give-a-table-new-contents).
- A folder as `FILE` means its YAML files. The others are found with a pattern in quotes, such as `'**/*.toml'`.

In [Markdown files](markdown.md), the YAML at the top is read. The modules for [Python](python.md) and [JavaScript](javascript.md) read and
change all of these formats.

## Standard input

With `-` as `FILE`, confq reads what comes through a pipe. It knows YAML and JSON by itself, and `--language` names the others:

<!-- file: Cargo.toml -->
```toml
[package]
name = "shop"
version = "1.4.0"   # the same as in the image
```

```console
$ confq get - package.version --language toml < Cargo.toml
1.4.0
$ confq set - package.version 1.5.0 --language toml < Cargo.toml
[package]
name = "shop"
version = "1.5.0"   # the same as in the image
```

The name is `yaml`, `json`, `jsonc`, `json5`, `jsonl`, `toml`, `hcl`, `tf`, `tfvars`, `env`, `ini`, `gitconfig` or `markdown`. With `env`,
`paths` and `diff` show no value either, but `set`, `delete` and `rename` print the whole changed file. Use `npmrc` for an `.npmrc` file,
because there can be a token in it.

In bash and zsh, it also works for two commands:

<!-- not run: needs a repository with two versions -->
```sh
confq diff <(git show v1.4.0:Cargo.toml) <(git show main:Cargo.toml) --language toml
```

For a file, the option is wrong use, because its name says what it is. If you leave the option out for `diff`, a pipe is read like the
other file.
