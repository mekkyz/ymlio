# See mistakes in your editor while you type

With `confq lsp`, your editor marks a key such as `prots`, a value such as `no` and a missing quote while you type, and offers the repair. It
also completes the keys of Kubernetes, Kustomize, Compose, GitHub, GitLab and Helm. Your files stay on your computer, and confq never goes online.

There are settings for [Neovim](#neovim), [Helix](#helix), [Zed](#zed), [Emacs](#emacs), [Sublime Text](#sublime-text) and [Kate](#kate).
[Other editors](#other-editors) work too if you can name a language server for them. VS Code and the editors of JetBrains need an extension
for that, and there is none yet.

## In two minutes

1. [Install confq](installation.md). In a new terminal, `confq version` shows if it worked.
2. Go to your editor below, and copy the settings into the file that is named there.
3. Save this as `compose.yml` and open it:

   ```yaml
   services:
     web:
       image: nginx:1.27
       prots: ["80:80"]
       restart: no
   ```

Two words are marked now. Compose does not know `prots`, and some programs read `no` as false. Go to `prots` and let your editor show what you
can choose: "Write ports instead of prots" is the first offer.

| To | Neovim | Helix | Zed | Emacs |
|---|---|---|---|---|
| go to the next finding | `]d` | `]d` | `F8` | `M-x flymake-goto-next-error` |
| read it | `Ctrl-w` `d` | `space` `d` | `F8` | `C-h .` |
| see what you can choose | `gra` | `space` `a` | `Ctrl-.` | `M-x eglot-code-actions` |
| complete a key or a value | `Ctrl-x` `Ctrl-o` | while you type | while you type | `M-x completion-at-point` |
| read what a key is for | `K` | `space` `k` | mouse on it | `C-h .` |
| rename a key | `grn` | `space` `r` | `F2` | `M-x eglot-rename` |

If no word is marked, see [Nothing is marked](#nothing-is-marked).

## Neovim

From Neovim 0.12 on, write these two lines into `~/.config/nvim/init.lua`:

```lua
vim.pack.add({ 'https://github.com/mekkyz/confq' })
vim.lsp.enable('confq')
```

At its next start, Neovim asks if it may install confq. That downloads the repository with Git, but Neovim only uses
[the settings](https://github.com/mekkyz/confq/blob/main/lsp/confq.lua) in it. The program has to be on your computer too.

Neovim 0.11 needs only the second line there. Write the settings into `~/.config/nvim/lsp/confq.lua` yourself:

```lua
return {
  cmd = { 'confq', 'lsp' },
  filetypes = { 'yaml', 'yaml.docker-compose', 'yaml.gitlab', 'yaml.helm-values', 'helm' },
  -- your project is the folder with .git, and a schema in it can be read
  root_markers = { '.git' },
  -- Neovim can do this, but does not say so
  capabilities = { workspace = { workspaceEdit = { documentChanges = true } } },
}
```

A finding is underlined as soon as you leave the insert mode. With these lines in `init.lua` too, its text stands at the end of the line, and
the allowed values are shown as soon as you write the blank behind a key:

```lua
vim.diagnostic.config({ virtual_text = true })
vim.api.nvim_create_autocmd('LspAttach', {
  callback = function(event)
    vim.lsp.completion.enable(true, event.data.client_id, event.buf, { autotrigger = true })
  end,
})
vim.o.completeopt = 'menuone,noselect,popup'
```

## Helix

Write this into `~/.config/helix/languages.toml`:

```toml
[language-server.confq]
command = "confq"
args = ["lsp"]

[[language]]
name = "yaml"
language-servers = ["confq", "yaml-language-server", "ansible-language-server"]

[[language]]
name = "docker-compose"
language-servers = ["confq", "docker-compose-langserver", "yaml-language-server"]

[[language]]
name = "helm"
language-servers = ["confq", "helm_ls"]
```

There are three parts because Helix has a name of its own for files such as `compose.yml`. The other servers are the ones that Helix uses
anyway. It leaves out those that you do not have. confq stands first because Helix asks only the first server for a new name of a key.

A dot beside the line shows a finding. With this in `~/.config/helix/config.toml`, its text stands below the line with the cursor:

```toml
[editor.inline-diagnostics]
cursor-line = "warning"
```

## Zed

Zed only starts a new language server with an extension, and there is none for confq yet. Until then, confq can take the place of the server
for YAML that Zed has. You lose what that one does, such as the schemas from the internet. Write this into `~/.config/zed/settings.json`:

```json
{
  "lsp": {
    "yaml-language-server": {
      "binary": { "path": "confq", "arguments": ["lsp"] }
    }
  }
}
```

If the file has settings already, add only the part with `"lsp"`. Zed asks if you trust a new folder, and starts confq after you have chosen
`Trust and Continue`.

## Emacs

This needs Emacs 29.1 or newer. Install the mode for YAML once with `M-x package-install RET yaml-mode RET`, and write this into
`~/.emacs.d/init.el`:

```elisp
;;; -*- lexical-binding: t -*-
(with-eval-after-load 'eglot
  (add-to-list 'eglot-server-programs '((yaml-mode yaml-ts-mode) . ("confq" "lsp"))))
(add-hook 'yaml-mode-hook 'eglot-ensure)
(add-hook 'yaml-ts-mode-hook 'eglot-ensure)
```

The line with `lexical-binding` has to be the first one of the file. confq runs in place of `yaml-language-server` then. With the cursor on a
marked word, its text is at the bottom. If there is only one offer, Emacs 31.1 makes the change at once, and `C-/` takes it back.

## Sublime Text

Install the package `LSP` with Package Control. `Preferences: LSP Server Configurations` in the command palette opens two files side by side.
Replace what is in the right one with this, and save it:

```json
{
  "confq": {
    "enabled": true,
    "command": ["confq", "lsp"],
    "selector": "source.yaml"
  }
}
```

Rest the mouse on a marked word to read the finding. `LSP: Code Action` in the command palette shows what you can choose. Keys are completed
while you type.

## Kate

Open `Settings`, `Configure Kate...`, `LSP Client`, `User Server Settings`, and write this there:

```json
{
  "servers": {
    "yaml": {
      "command": ["confq", "lsp"],
      "servers": {
        "yaml-language-server": { "disabled": true },
        "confq": {
          "command": ["confq", "lsp"]
        }
      }
    }
  }
}
```

The first `command` is for older versions such as 23.08, the second one for newer ones such as 26.12. confq runs in place of
`yaml-language-server` then, and Kate asks once if it may start the program. Rest the mouse on a marked word to read the finding, or open
`Diagnostics` at the bottom. Kate does not say that it can apply offers, so there are none.

## Other editors

An editor needs the command `confq lsp`, which talks over standard input and output, and the language `yaml`. For `package.json` and similar
files, add `json` and `jsonc`. `confq lsp` needs no settings.

## Nothing is marked

- **Your editor does not find confq.** A program from the dock or the menu often knows fewer folders than your terminal, above all on macOS.
  `which confq`, or `where confq` on Windows, prints the whole path. Write it in place of `confq` in the settings.
- **The file has another type in your editor.** `:set filetype?` in Neovim and `:set-language` in Helix show it. Add it to the settings.
- **You want to see what is wrong.** `:checkhealth vim.lsp` in Neovim and `hx --health yaml` in a terminal say if they find the program. In
  Emacs, the message is in the buffer `*Messages*`. Zed has it behind `dev: open language server logs` in the command palette.

## What was tried

The settings and the keys on this page were tried on Linux: Neovim 0.11.0 and 0.13.0, Helix 25.07.1, Zed 1.33.0, Emacs 29.1, 29.3 and 31.1,
Sublime Text 4215, and Kate 23.08 and 26.12.

**Not tried yet:**

- macOS and Windows. On Windows, the files should be in `~/AppData/Local/nvim` for Neovim, `%AppData%\helix` for Helix, `%AppData%\Zed` for
  Zed and `%AppData%\.emacs.d` for Emacs. On macOS, Zed uses `Cmd` in place of `Ctrl`.
- To rename a key in Sublime Text, and to complete one in Kate.

## What you see

| In the editor | What it is |
|---|---|
| Error | no program can read the file, a key or a value does not [fit its schema](#schemas), or a comment names a rule that does not exist |
| Warning | programs read a value differently than people, a character is not allowed, or a key is there twice in a TOML or Terraform file, as in [the rules of lint](lint.md) |
| Information | a note, such as a list without spaces after its dashes, or what is probably wrong in [a template](lint.md#templates), or a schema that cannot be read |
| Hint | the file is a template of Helm or Jinja, so not everything is checked, or it cannot be read from this line on |

A finding of lint has the name of its rule, with a link to [its part of the page about lint](lint.md) in editors that show one.

A comment such as `# confq: ignore boolean-word` [allows a value](lint.md#exceptions) here too.
With a wrong name in it, `confq lint` stops, but your editor still shows all other findings.

If your editor also sends JSON files to `confq lsp`, it reads them as [the page about JSON](json.md) says. Comments and a comma behind the
last entry are right in files such as `tsconfig.json`, and a finding in `package.json`.

If you add `toml` to the languages in your settings, [TOML files](toml.md) such as `Cargo.toml` get the findings of `confq lint`, and you can
rename a key or a table there. confq offers no repairs, keys or values in them.

In a file with more than 1,000 findings, you get the errors of lint and the first of the others, and a note on line 1 says how many there
are. `confq lint` and `confq validate` list all of them.

If you ask your editor about a value, you see what [`confq why`](commands/confq-why.md) says: how programs read it, and which anchor or
merge key brings it there. If confq knows the key from [a schema that is in it](#keys-and-values-while-you-type), you see first what the key
is for.

## Schemas

confq compares objects of Kubernetes, the files of Compose and GitHub, pipelines of GitLab, a `Chart.yaml` of Helm and a
`kustomization.yaml` with [the schemas that are in it](commands/confq-validate.md). It finds a key such as `replcias`, a key that is missing, and a text in the
place of a number. It never goes online for that.

A file can name another schema in a comment at its top:

```yaml
# yaml-language-server: $schema=schema.json
port: 80
```

confq only reads it from the folder that your editor has open, because a file from somebody else could name any place on your computer.
Otherwise a note at the comment says why it is not used. A `values.schema.json` next to a `values.yaml` needs no comment, but it has to be
in the open folder too.

There is no note for a file or an object without a schema. `confq validate` names them. If `yaml-language-server` runs too, you can see the
same mistake twice, and [you can leave out](#leave-out-rules) `unknown-key` and the other rules here.

## Keys and values while you type

In all these files, such as an object of Kubernetes, a `compose.yml` or a `.gitlab-ci.yml`, your editor offers the keys that fit at the
cursor. The ones that have to be there come first, and the ones that are there already are left out. Behind a key such as
`imagePullPolicy`, `restart` or `runs-on`, it offers the values that are allowed or usual. Beside each key you see its type and what it is
for, in the words of the project that made it.

Names from the file itself are offered too: the other jobs behind `needs`, what is below `services`, `networks`, `volumes` and `secrets` in a
Compose file, the stages and jobs of a pipeline, the volumes of a pod in `volumeMounts`, and its labels in a `selector`.

An `action.yml` gets offers as soon as it has the key `runs`, because other programs have files with this name too.

This also works while a line is only half written, and with a mistake in another line. If a mistake or a template makes it unsure what
belongs at the cursor, you get no offers. There are none for a file that names a schema of its own either.

## What you can choose

| At | Your editor offers |
|---|---|
| a mistake | up to three possible repairs. Each one names its line, because the cause is often above the line with the finding |
| a word such as `no`, `3.10` or `22:22` | the same value in quotes |
| `yes`, `no`, `on` or `off` | `true` or `false` too, for a switch |
| a colour such as `#fff`, or a star as in `*.example.com` | the same in quotes |
| an invisible character | to delete it, or a normal space in its place |
| a key, a value or a name with a typing mistake, such as `replcias` | the right one, if the finding asks "Did you mean ...?" |
| a map that needs a key, such as `runs-on` | to add it. If the schema allows only one value or names a default, that is there too, otherwise the place stays empty for you |
| a key with too many or too few spaces in front | the right number, together with the lines that belong to it |
| a warning, or a finding of a schema | a comment such as `# confq: ignore boolean-word`, which allows it on this line or in this text |

A repair is a guess, so nothing changes before you ask for it. If it changes more than one line, it says how many. Only your editor writes
the file, and its key for undo works as always. The first repair is the one that `confq lint FILE --repair` writes. In a merge conflict, that
command changes nothing, and here you choose which side stays.

In a file with a `syntax` mistake, only the mistake has offers, and an invisible character. The others come after the repair. On a line with
several findings, the offers for the one at the cursor come first, and only the ten closest ones have offers.

There are no quotes for a key such as `on`, for a value over several lines and for one that an alias uses in another place. A JSON file
only gets a comment if comments are usual there, as in `tsconfig.json`, and no repair if a `//` could be a comment or a part of a text. A
file over 2 MB gets only repairs, and so does one with a character such as U+2028, which ends a line for some programs.

A note about a template has no offers, and a value in a template has no explanation. A file with the old line ends of Mac OS 9 gets no
offers at all, and neither does an editor that does not say that it can apply such changes, such as Kate.

## Rename a key

With the cursor on a key, your editor can give it another name. This does the same as [`confq rename`](commands/confq-rename.md). Only the
key changes, and a name that the map has already is refused. If the old name is also in other places, such as in `depends_on`, a message
says where. Nothing changes there.

## Leave out rules

Write `--ignore` behind `lsp`, with [the names of the rules](lint.md). The ones for schemas are `unknown-key`, `missing-key`, `wrong-type`,
`wrong-value`, `wrong-number`, `wrong-length`, `wrong-form`, `same-item`, `forbidden` and `unknown-name`. In Neovim, it looks like this:

```lua
cmd = { 'confq', 'lsp', '--ignore', 'boolean-word,lost-zero' },
```

---

Next: [the same check for all files, before a commit](github-actions.md)
