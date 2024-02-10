# ymlio

## Description

```text
Takes YAML files apart and puts them together again.
What you do not touch stays as it is.

  ymlio FILE            look around in a file and change it, with keys or the mouse
  ymlio FILE --plain    the same in questions and answers, line by line
  ymlio FILE | grep x   every path with its value, one on each line

Take apart and put together
  split       one file for each key or document
  combine     the parts back into one file
  check       do a file and its parts still say the same?
  merge       two changed versions of a file into one, also for git

Look and change
  get         print one value
  set         change or add values
  delete      remove entries
  edit        open one part in your editor
  patch       apply a JSON Patch

Find
  paths       every value with its path, made for grep and fzf
  why         how programs read a value, and where it comes from
  log         who changed a value, when and why, from git
  diff        what is different in meaning
  lint        values that programs read differently than people

More
  completion  tab completion for your shell, also for the keys in a file
  version     the version of this program
  help        this page, or the help of a command

Try
  ymlio compose.yml
  ymlio get compose.yml services.web.image
  ymlio set compose.yml services.web.image nginx:1.29
  ymlio split compose.yml --at services -o services

Good to know
  A path such as services.web.ports[0] leads to a value, and so does a line: compose.yml:14
  The file name - is standard input. Data and messages never mix.
  ymlio FILE takes --theme dark|light|terminal and --no-mouse too.
  Exit codes: 0 fine, 1 a difference or a finding, 2 wrong use or an error.
  ymlio COMMAND --help says more about a command.
```

## Examples

```sh
ymlio compose.yml
ymlio get compose.yml services.web.image
ymlio set compose.yml services.web.image nginx:1.29
ymlio split compose.yml --at services -o services
```

## Commands

- [split](ymlio-split.md): one file for each key or document
- [combine](ymlio-combine.md): the parts back into one file
- [check](ymlio-check.md): do a file and its parts still say the same?
- [merge](ymlio-merge.md): two changed versions of a file into one, also for git
- [get](ymlio-get.md): print one value
- [set](ymlio-set.md): change or add values
- [delete](ymlio-delete.md): remove entries
- [edit](ymlio-edit.md): open one part in your editor
- [patch](ymlio-patch.md): apply a JSON Patch
- [paths](ymlio-paths.md): every value with its path, made for grep and fzf
- [why](ymlio-why.md): how programs read a value, and where it comes from
- [log](ymlio-log.md): who changed a value, when and why, from git
- [diff](ymlio-diff.md): what is different in meaning
- [lint](ymlio-lint.md): values that programs read differently than people
- [completion](ymlio-completion.md): tab completion for your shell, also for the keys in a file
- [version](ymlio-version.md): the version of this program
