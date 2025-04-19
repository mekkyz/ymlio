# See mistakes in your editor while you type

`ymlio lsp` shows the findings of [`ymlio lint`](lint.md) in your editor, at the place where they are. Your editor starts it by itself and
stops it again, so you only write a few lines of settings once. You need [ymlio on your computer](installation.md).

It works in every editor that speaks the Language Server Protocol and lets you name a program for it, such as Neovim and Helix. VS Code, Zed
and the editors of JetBrains need an extension for that, and there is none for `ymlio lsp` yet.

## Neovim

This needs Neovim 0.11 or newer. Write this into `~/.config/nvim/lsp/ymlio.lua`:

```lua
return {
  cmd = { 'ymlio', 'lsp' },
  filetypes = { 'yaml', 'yaml.docker-compose', 'yaml.gitlab', 'yaml.helm-values', 'helm' },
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

## What you see

| In the editor | What it is |
|---|---|
| Error | no program can read the file, or a comment names a rule that does not exist |
| Warning | programs read a value differently than people, the same as in [the rules of lint](lint.md) |
| Information | a note, such as a list without spaces after its dashes |
| Hint | the file is a template of Helm or Jinja, so it is not checked before it has run |

Each error and warning has the name of its rule, with a link to [its part of the page about lint](lint.md) in editors that show one.

A comment such as `# ymlio: ignore boolean-word` [allows a value](lint.md#exceptions) here too.
With a wrong name in it, `ymlio lint` stops, but your editor still shows all other findings.

In a file with more than 1,000 findings, you get the errors and the first of the others, and a note on line 1 says how many there are.
`ymlio lint` lists all of them.

Rest the cursor on a value and ask for its explanation, with `K` in Neovim or `space` and then `k` in Helix. You see what
[`ymlio why`](commands/ymlio-why.md) says: how programs read the value, and which anchor or merge key brings it there.

## What you can choose

| At | Your editor offers |
|---|---|
| a mistake | up to three possible repairs. Each one names its line, because the cause is often above the line with the finding |
| a word such as `no`, `3.10` or `22:22` | the same value in quotes |
| `yes`, `no`, `on` or `off` | `true` or `false` too, for a switch |
| a colour such as `#fff`, or a star as in `*.example.com` | the same in quotes |
| an invisible character | to delete it, or a normal space in its place |
| every warning | a comment such as `# ymlio: ignore boolean-word`, which allows it on this line |

A repair is a guess, so nothing changes before you choose one. If it changes more than one line, it says how many. Only your editor writes
the file, and its key for undo works as always.

There are no quotes for a key such as `on`, for a value over several lines and for one that an alias uses in another place. A `.json` file
gets no comments, and a file with the old line ends of Mac OS 9 no offers at all. An editor that does not say that it can apply such changes gets the findings only.

## Leave out rules

Write `--ignore` behind `lsp`, with [the names of the rules](lint.md):

```lua
cmd = { 'ymlio', 'lsp', '--ignore', 'boolean-word,lost-zero' },
```

---

Next: [the same check for all files, before a commit](github-actions.md)
