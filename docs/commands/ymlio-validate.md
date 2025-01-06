# ymlio validate

Compare files with a JSON Schema.

```text
ymlio validate FILE... --schema FILE [OPTIONS]
```

A JSON Schema says which keys and values a program knows. ymlio compares your files with it, names the line of each key or value that does not fit, and says what was probably meant. No message shows a value of your files, because it could be a password.

The schema is a file in JSON or YAML, in one of the drafts 4, 6, 7, 2019-09 and 2020-12. ymlio never goes online, so download it first. If it needs other files, they have to be next to it. A note names what is missing.

If you name a folder, all `.yml` and `.yaml` files in it and below it are compared. In a file with several documents, each one is compared. The exit code is 1 if something does not fit, so a build server can stop there.

ymlio does not look at `format` in a schema. Words such as yes fit a text and true or false, because programs read them in two ways. Values with a tag such as !include are left out.

In a template (Helm, Jinja), only the keys and values that stand there are compared. What an action writes is not known, so nothing is called missing.

## Examples

This schema knows three keys:

<!-- file: schema.json -->
```json
{
  "type": "object",
  "additionalProperties": false,
  "required": ["image"],
  "properties": {
    "image": {"type": "string"},
    "ports": {"type": "array", "items": {"type": "string"}},
    "restart": {"enum": ["no", "always", "on-failure"]}
  }
}
```

<!-- file: web.yml -->
```yaml
image: nginx:1.29
port: ["80:80"]
restart: allways
```

```console
$ ymlio validate web.yml --schema schema.json
web.yml:2:1: port is no key of this file. Did you mean ports? (unknown-key)
web.yml:3:10: restart has a value that is not allowed. Did you mean always? (wrong-value)
2 findings in 1 file, compared with schema.json
```

`--ignore` leaves out rules, and `--format` writes JSON, SARIF or notes for a pull request on GitHub:

```console
$ ymlio validate web.yml --schema schema.json --ignore wrong-value --format github
::error file=web.yml,line=2,col=1,title=unknown-key::port is no key of this file. Did you mean ports?
1 finding in 1 file, compared with schema.json
```

Many schemas are at [schemastore.org](https://www.schemastore.org), for example for the workflows of GitHub. Download one and name it:

<!-- not run: needs the internet -->
```sh
curl -fLO https://json.schemastore.org/github-workflow.json
ymlio validate .github/workflows --schema github-workflow.json
```

## Flags

### `--schema`

`--schema <FILE>`

The JSON Schema, a file in JSON or YAML.

### `--format`

`--format <FORMAT>`

How to show it: text, json, github or sarif.

### `--ignore`

`--ignore <RULE,...>`

Leave out the findings of these rules.

### `--exclude`

`--exclude <NAME,...>`

Leave out files and folders with these names, also patterns and paths such as `charts/*/templates`.
