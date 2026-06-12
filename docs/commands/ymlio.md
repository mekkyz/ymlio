# ymlio

Takes YAML files apart and puts them together again. What you do not touch stays as it is.

```text
ymlio FILE [--plain] [--theme dark|light|terminal] [--no-mouse]
ymlio COMMAND
```

`ymlio FILE` opens the [interactive view](../view.md), to look around in a file and change it. `--plain` does the same in questions and
answers, line by line. `--theme` chooses the colours, and `--no-mouse` leaves the mouse to the terminal. In a pipe, `ymlio FILE` prints
every path with its value.

`ymlio COMMAND --help` prints the page of a command in the terminal. [How to write a path](../path-syntax.md) and what the
[exit codes](../programs.md#exit-codes) mean is the same for all commands.

## Commands

### Take apart and put together

- [split](ymlio-split.md): one file for each key or document
- [combine](ymlio-combine.md): the parts back into one file
- [check](ymlio-check.md): do a file and its parts still match?
- [merge](ymlio-merge.md): two changed versions of a file into one, also for git

### Look and change

- [get](ymlio-get.md): print values
- [set](ymlio-set.md): change or add values
- [delete](ymlio-delete.md): remove entries
- [rename](ymlio-rename.md): give a key another name
- [move](ymlio-move.md): move an entry to another map
- [sort](ymlio-sort.md): put keys or items in order
- [edit](ymlio-edit.md): open one part in your editor
- [patch](ymlio-patch.md): apply a JSON Patch

### Find

- [paths](ymlio-paths.md): every value with its path, made for grep and fzf
- [why](ymlio-why.md): how programs read a value, and where it comes from
- [log](ymlio-log.md): who changed a value, when and why, from git
- [diff](ymlio-diff.md): what is different in meaning
- [lint](ymlio-lint.md): mistakes, and values that programs read differently than people
- [validate](ymlio-validate.md): do files fit Kubernetes, Compose, GitHub, GitLab, Helm or your schema?
- [lsp](ymlio-lsp.md): the findings of lint and validate in your editor, while you type

### More

- [completion](ymlio-completion.md): tab completion for your shell, also for the keys in a file
- [version](ymlio-version.md): the version of this program
