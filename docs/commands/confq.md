# confq

Changes YAML, JSON and TOML files without touching anything else in them.

```text
confq FILE [--plain] [--theme dark|light|terminal] [--no-mouse]
confq COMMAND
```

`confq FILE` opens the [interactive view](../view.md), to look around in a file and change it. `--plain` does the same in questions and
answers, line by line. `--theme` chooses the colours, and `--no-mouse` leaves the mouse to the terminal. In a pipe, `confq FILE` prints
every path with its value.

In TOML files, [some commands do not work yet](../toml.md#what-does-not-work-yet).

`confq COMMAND --help` prints the page of a command in the terminal. [How to write a path](../path-syntax.md) and what the
[exit codes](../programs.md#exit-codes) mean is the same for all commands.

## Commands

### Take apart and put together

- [split](confq-split.md): one file for each key or document
- [combine](confq-combine.md): the parts back into one file
- [check](confq-check.md): do a file and its parts still match?
- [merge](confq-merge.md): two changed versions of a file into one, also for git

### Look and change

- [get](confq-get.md): print values
- [set](confq-set.md): change or add values
- [delete](confq-delete.md): remove entries
- [rename](confq-rename.md): give a key another name
- [move](confq-move.md): move an entry to another map
- [sort](confq-sort.md): put keys or items in order
- [edit](confq-edit.md): open one part in your editor
- [patch](confq-patch.md): apply a JSON Patch

### Find

- [paths](confq-paths.md): every value with its path, made for grep and fzf
- [why](confq-why.md): how programs read a value, and where it comes from
- [log](confq-log.md): who changed a value, when and why, from git
- [diff](confq-diff.md): what is different in meaning
- [lint](confq-lint.md): mistakes, and values that programs read differently than people
- [validate](confq-validate.md): do files fit Kubernetes, Compose, GitHub, GitLab, Helm or your schema?
- [lsp](confq-lsp.md): the findings of lint and validate in your editor, while you type

### More

- [mcp](confq-mcp.md): for apps with an agent that has no terminal
- [completion](confq-completion.md): tab completion for your shell, also for the keys in a file
- [version](confq-version.md): the version of this program
