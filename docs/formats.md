# What works in YAML, JSON, TOML, Terraform, .env and INI

The name of a file says what it is: `.json`, `.jsonc`, `.json5` and `.jsonl` are JSON, `.toml` is TOML, and `.tf`, `.tofu`, `.tfvars`,
`.hcl` and `.nomad` are HCL, the language of [Terraform](terraform.md). `.env.local` is a `.env` file and `setup.cfg` an
[INI file](ini.md). All others are YAML.

| Command | YAML | JSON | TOML | HCL | `.env` | INI |
|---|---|---|---|---|---|---|
| `get`, `paths`, `set`, `delete` | yes | yes | yes | yes | yes | yes |
| `diff`, `log`, `lint` | yes | yes | yes | yes | yes | yes |
| `rename` | yes | yes | yes | no | yes | yes |
| `sort` | yes | yes | yes | no | no | no |
| `move`, `patch`, `edit`, `why` | yes | yes | no | no | no | no |
| `validate`, `merge`, `split`, `check` | yes | yes | no | no | no | no |
| `combine` | yes | yes | yes | yes | yes | yes |
| `combine --into` | yes | yes | no | no | no | no |

A command that cannot work in a file says so and changes nothing. The exit code is 2 then.

- `combine` always writes YAML. A file in another format becomes a text in it, with all its lines.
- In Terraform, other files use the name of a block or a variable. `rename` would not change it there, so it stops.
- In a `.env` file, a line can use the ones above it, as in `URL=http://$HOST`. So `sort` stops.
- In [`.env`](env.md) and INI files, every value is a text, so `set` has no `--yaml` and no `--tag` for them.
- In TOML, a new map is written as in TOML: `ymlio set Cargo.toml dependencies.serde '{ version = "1.0" }'`.
- A folder as `FILE` means its YAML files. The others are found with a pattern in quotes, such as `'**/*.toml'`.

In [Markdown files](markdown.md), the YAML at the top is read. The modules for [Python](python.md) and [JavaScript](javascript.md) read and
change all of these formats.
