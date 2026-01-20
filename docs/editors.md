# See mistakes in your editor while you type

`ymlio lsp` shows the findings of [`ymlio lint`](lint.md) and [`ymlio validate`](commands/ymlio-validate.md) in your editor, at the place
where they are. Your editor starts it by itself and stops it again, so you only write a few lines of settings once. You need
[ymlio on your computer](installation.md).

It works in editors that speak the Language Server Protocol and let you name a program for it. The settings below are for
[Neovim](#neovim), [Helix](#helix), [Emacs](#emacs), [Sublime Text](#sublime-text), [Kate](#kate) and [Zed](#zed).
VS Code and the editors of JetBrains need an extension for that, and there is none for `ymlio lsp` yet.

The folders are the ones of Linux and macOS. On Windows, they are `~/AppData/Local/nvim` for Neovim, `%AppData%\helix` for Helix,
`%AppData%\.emacs.d` for Emacs and `%AppData%\Zed` for Zed.

## Neovim

This needs Neovim 0.11 or newer. Write this into `~/.config/nvim/lsp/ymlio.lua`:

```lua
return {
  cmd = { 'ymlio', 'lsp' },
  filetypes = { 'yaml', 'yaml.docker-compose', 'yaml.gitlab', 'yaml.helm-values', 'helm' },
  -- your project is the folder with .git, and a schema in it can be read
  root_markers = { '.git' },
  -- Neovim 0.11 and 0.12 can do this, but do not say so
  capabilities = { workspace = { workspaceEdit = { documentChanges = true } } },
}
```

And this line into `~/.config/nvim/init.lua`:

```lua
vim.lsp.enable('ymlio')
```

Neovim underlines the place of a finding as soon as you leave the insert mode. `Ctrl-w` and then `d` show its text, and `gra` shows what you
can choose. With this line in `init.lua` too, the text is always there, at the end of the line:

```lua
vim.diagnostic.config({ virtual_text = true })
```

## Helix

Write this into `~/.config/helix/languages.toml`:

```toml
[language-server.ymlio]
command = "ymlio"
args = ["lsp"]

[[language]]
name = "yaml"
language-servers = ["yaml-language-server", "ansible-language-server", "ymlio"]

[[language]]
name = "docker-compose"
language-servers = ["docker-compose-langserver", "yaml-language-server", "ymlio"]

[[language]]
name = "helm"
language-servers = ["helm_ls", "ymlio"]
```

Helix has a name of its own for files such as `compose.yml`, so there are three parts. If a file shows no findings, look for its name in the
[list of Helix](https://docs.helix-editor.com/lang-support.html) and add a part for it. The other servers are the ones that Helix uses
anyway, and a server that you do not have is left out.

Helix puts a dot beside the line of a finding. `space` and then `d` list all of them with their text, and `space` and then `a` show what you
can choose. With this in `~/.config/helix/config.toml`, you see the text below the line with the cursor:

```toml
[editor.inline-diagnostics]
cursor-line = "warning"
```

## Emacs

This needs Emacs 29.1 or newer. Install the mode for YAML once with `M-x package-install RET yaml-mode RET`, and write this into
`~/.emacs.d/init.el`:

```elisp
;;; -*- lexical-binding: t -*-
(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs '((yaml-mode yaml-ts-mode) . ("ymlio" "lsp"))))
(add-hook 'yaml-mode-hook 'eglot-ensure)
(add-hook 'yaml-ts-mode-hook 'eglot-ensure)
```

With the cursor on a marked word, its text is at the bottom, and `C-h .` shows all of it. `M-x eglot-code-actions` shows what you can
choose. If there is only one offer, newer versions such as Emacs 31.1 make the change at once, and `C-/` takes it back. ymlio runs in place
of `yaml-language-server` there.

## Sublime Text

Install the package `LSP` with Package Control. `Preferences: LSP Server Configurations` in the command palette opens the file
`LanguageServers.sublime-settings`. Replace what is on its right side with this, and save it:

```json
{
  "ymlio": {
    "enabled": true,
    "command": ["ymlio", "lsp"],
    "selector": "source.yaml"
  }
}
```

Rest the mouse on a marked word to see its text. `LSP: Code Action` in the command palette shows what you can choose.

## Kate

Open `Settings`, `Configure Kate...`, `LSP Client`, `User Server Settings`, and write this there. The first `command` is for older
versions such as 23.08, the second one for newer ones such as 26.12:

```json
{
  "servers": {
    "yaml": {
      "command": ["ymlio", "lsp"],
      "servers": {
        "yaml-language-server": { "disabled": true },
        "ymlio": {
          "command": ["ymlio", "lsp"]
        }
      }
    }
  }
}
```

On Linux, this is the file `~/.config/kate/lspclient/settings.json`. ymlio runs in place of `yaml-language-server` there, and Kate asks once
if it may start the program. Rest the mouse on a marked word to see its text, or open `Diagnostics` at the bottom. Kate shows findings and
explanations, but [no offers](#what-you-can-choose).

## Zed

Zed starts a program that it does not know only with an extension, and there is none for `ymlio lsp` yet. Without one, ymlio can run in
place of the server for YAML that Zed has. You lose what that one does, such as the schemas from the internet. Write this
into `~/.config/zed/settings.json`:

```json
{
  "lsp": {
    "yaml-language-server": {
      "binary": { "path": "ymlio", "arguments": ["lsp"] }
    }
  }
}
```

Zed starts it after you have trusted the folder. `F8` leads to the next finding, and `Ctrl-.` shows what you can choose.

## What you see

| In the editor | What it is |
|---|---|
| Error | no program can read the file, a key or a value does not [fit its schema](#schemas), or a comment names a rule that does not exist |
| Warning | programs read a value differently than people, or a character is not allowed, as in [the rules of lint](lint.md) |
| Information | a note, such as a list without spaces after its dashes, or what is probably wrong in [a template](lint.md#templates), or a schema that cannot be read |
| Hint | the file is a template of Helm or Jinja, so not everything is checked, or it cannot be read from this line on |

A finding of lint has the name of its rule, with a link to [its part of the page about lint](lint.md) in editors that show one.

A comment such as `# ymlio: ignore boolean-word` [allows a value](lint.md#exceptions) here too.
With a wrong name in it, `ymlio lint` stops, but your editor still shows all other findings.

If your editor also sends JSON files to `ymlio lsp`, it reads them as [the page about JSON](json.md) says. Comments and a comma behind the
last entry are right in files such as `tsconfig.json`, and a finding in `package.json`.

If you add `toml` to the languages in your settings, [TOML files](toml.md) such as `Cargo.toml` get the findings of `ymlio lint`, and you can
rename a key or a table there. ymlio offers no repairs, keys or values in them.

In a file with more than 1,000 findings, you get the errors of lint and the first of the others, and a note on line 1 says how many there
are. `ymlio lint` and `ymlio validate` list all of them.

Rest the cursor on a value and ask for its explanation, with `K` in Neovim, `space` and then `k` in Helix, or `C-h .` in
Emacs. In Sublime Text, Kate and Zed, rest the mouse on it. You see what
[`ymlio why`](commands/ymlio-why.md) says: how programs read the value, and which anchor or merge key brings it there. If ymlio knows the
key from [a schema that is in it](#keys-and-values-while-you-type), you see first what the key is for.

## Schemas

ymlio compares objects of Kubernetes, files such as `compose.yml`, and the workflows and actions of GitHub with
[the schemas that are in it](commands/ymlio-validate.md). It finds a key such as `replcias`, a key that is missing, and a text in the
place of a number. It never goes online for that.

A file can name another schema in a comment at its top:

```yaml
# yaml-language-server: $schema=schema.json
port: 80
```

ymlio only reads it from the folder that your editor has open, because a file from somebody else could name any place on your computer.
Otherwise a note at the comment says why it is not used. A `values.schema.json` next to a `values.yaml` needs no comment, but it has to be
in the open folder too.

There is no note for a file or an object without a schema. `ymlio validate` names them. If `yaml-language-server` runs too, you can see the
same mistake twice, and [you can leave out](#leave-out-rules) `unknown-key` and the other rules here.

## Keys and values while you type

In an object of Kubernetes, a file such as `compose.yml`, and a workflow or an action of GitHub, your editor offers the keys that fit at the
cursor. The ones that have to be there come first, and the ones that are there already are left out. Behind a key such as
`imagePullPolicy`, `restart` or `runs-on`, it offers the values that are allowed or usual. Beside each key you see its type and what it is
for, in the words of the project that made it.

Names from the file itself are offered too: the other jobs behind `needs`, what is below `services`, `networks`, `volumes` and `secrets` in a
Compose file, the volumes of a pod in `volumeMounts`, and its labels in a `selector`.

This also works while a line is only half written, and with a mistake in another line. If a mistake or a template makes it unsure what
belongs at the cursor, you get no offers. There are none for a file that names a schema of its own either.

Helix shows the offers by itself. In Neovim, `Ctrl-x` and then `Ctrl-o` show them, and in Emacs `C-M-i`. With this in `init.lua`, Neovim shows
the values as soon as you have written the blank behind a key:

```lua
vim.api.nvim_create_autocmd('LspAttach', {
  callback = function(event)
    vim.lsp.completion.enable(true, event.data.client_id, event.buf, { autotrigger = true })
  end,
})
vim.o.completeopt = 'menuone,noselect,popup'
```

## What you can choose

| At | Your editor offers |
|---|---|
| a mistake | up to three possible repairs. Each one names its line, because the cause is often above the line with the finding |
| a word such as `no`, `3.10` or `22:22` | the same value in quotes |
| `yes`, `no`, `on` or `off` | `true` or `false` too, for a switch |
| a colour such as `#fff`, or a star as in `*.example.com` | the same in quotes |
| an invisible character | to delete it, or a normal space in its place |
| a warning | a comment such as `# ymlio: ignore boolean-word`, which allows it on this line |

A repair is a guess, so nothing changes before you ask for it. If it changes more than one line, it says how many. Only your editor writes
the file, and its key for undo works as always. The first repair is the one that `ymlio lint FILE --repair` writes. In a merge conflict, that
command changes nothing, and here you choose which side stays.

In a file with a `syntax` mistake, only the mistake has offers, and an invisible character. The others come after the repair. On a line with
several findings, the offers for the one at the cursor come first, and only the ten closest ones have offers.

There are no quotes for a key such as `on`, for a value over several lines and for one that an alias uses in another place. A JSON file
gets no comments, and no repair if a `//` could be a comment or a part of a text. A file over 2 MB gets only repairs, and so does one with a
character such as U+2028, which ends a line for some programs.
A finding of a schema has no offers, and neither has a note about a template. A value in a template has no explanation. A file with the old
line ends of Mac OS 9 gets no offers at all, and neither does an editor that does not say that it can apply such changes, such as Kate.

## Rename a key

With the cursor on a key, your editor can give it another name: with `grn` in Neovim, `space` and then `r` in Helix, or `M-x eglot-rename` in
Emacs. This does the same as [`ymlio rename`](commands/ymlio-rename.md). Only the key changes, and a name that the map has already is
refused. If the old name is also in other places, such as in `depends_on`, a message says where. Nothing changes there.

## Leave out rules

Write `--ignore` behind `lsp`, with [the names of the rules](lint.md). The ones for schemas are `unknown-key`, `missing-key`, `wrong-type`,
`wrong-value`, `wrong-number`, `wrong-length`, `wrong-form`, `same-item`, `forbidden` and `unknown-name`.

```lua
cmd = { 'ymlio', 'lsp', '--ignore', 'boolean-word,lost-zero' },
```

---

Next: [the same check for all files, before a commit](github-actions.md)
