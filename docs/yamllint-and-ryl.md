# confq, yamllint and ryl

yamllint and ryl check how a YAML file is written. confq finds values that programs read differently, and changes or splits files. They
work well together.

[yamllint](https://yamllint.readthedocs.io) is a linter in Python with rules for the style of a file.
[ryl](https://github.com/owenlamont/ryl) is a linter in Rust. It has the same rules and some more, and it can format files. If you only
want one style in all files, take one of them. You do not need confq for that.

ryl checks nothing without a configuration. `ryl init` writes one. The table is about its rules, unless it names another one.

| What it does | yamllint 1.38.0 | ryl 0.30.1 | confq |
|---|---|---|---|
| Indentation, long lines, spaces | yes | yes | no |
| Repairs the style | no | yes, `ryl check --fix` and `ryl format` | no |
| A key that is there twice | yes | yes | yes |
| `country: no` | as a warning | as a warning | yes |
| `version: 3.10`, which becomes 3.1 | no | no | yes |
| `22:22`, which can become 1342 | no | yes, with the rule `schema-dependent-values` | yes |
| Templates of Helm and Jinja | cannot read them | cannot read them | checks a part of them, and changes values in them |
| Keys and values by a JSON Schema | no | [yes](https://github.com/owenlamont/ryl/blob/main/docs/rules/schema.md) | yes, with [`confq validate`](commands/confq-validate.md) |
| Shows findings in an editor | [through a plugin](https://yamllint.readthedocs.io/en/stable/text_editors.html) | [yes](https://github.com/owenlamont/ryl/blob/main/docs/editor-integration.md) | yes, with [`confq lsp`](editors.md) |
| Changes one value, splits a file | no | no | yes |

## The same file

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: python:3.12
    ports: [22:22]
    environment: {COUNTRY: no, VERSION: 3.10}
  db:
      image: postgres:17
```

```console
$ confq lint compose.yml
compose.yml:4:13: Programs with YAML 1.1 read 22:22 as a number, such as 1342. Write "22:22" in quotes. (base-60)
compose.yml:5:28: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
compose.yml:5:41: This is read as a number, so 3.10 becomes 3.1. Write "3.10" in quotes if it is a version or a name. (lost-zero)
3 findings in 1 file
```

`yamllint compose.yml` reports the `no` in line 5 too, and the six spaces in line 7, which are fine for confq.

## Together

`confq set` keeps the layout: in [the comparison](comparison.md), it changed only the line of the value in every file. So yamllint and ryl
have nothing new to say about blank lines or the indentation. Only the new text itself can cause a finding, for example if the line is too
long with it.

With [pre-commit](https://pre-commit.com), yamllint and confq both run before each commit:

```yaml
repos:
  - repo: https://github.com/adrienverge/yamllint
    rev: v1.38.0
    hooks:
      - id: yamllint
  - repo: local
    hooks:
      - id: confq-lint
        name: confq lint
        entry: confq lint --
        language: python
        additional_dependencies: [confq-cli==1.7.2]
        types: [yaml]
```

yamllint only warns about `no`, and pre-commit does not show the warnings of a hook that passed. confq stops the commit.

If you want to keep one line as it is, each program has a comment of its own. For yamllint it is `# yamllint disable-line`, for ryl
`# ryl disable-line`, and the one for confq [names the rule](lint.md#exceptions):

```console
$ echo 'country: no # confq: ignore boolean-word' | confq lint -
no findings in 1 file
```

---

Next: [what each finding of confq means](lint.md)
