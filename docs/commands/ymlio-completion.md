# ymlio completion

Print a script that teaches your shell the tab key.

```text
ymlio completion SHELL
```

## Description

```text
The tab key completes commands, flags, files, and the keys of the file on the
command line. SHELL is bash, zsh, fish, elvish or powershell.
```

## Examples

```sh
eval "$(ymlio completion bash)"
ymlio completion zsh > "${fpath[1]}/_ymlio"
ymlio completion fish > ~/.config/fish/completions/ymlio.fish
```

## Flags

```text
  -h, --help  Show this help
```
