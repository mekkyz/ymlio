# ymlio completion

Print a script for tab completion in your shell.

```text
ymlio completion SHELL
```

The tab key completes commands, flags, files, and the keys of the file on the command line. `SHELL` is bash, zsh, fish, elvish or powershell.

## Examples

<!-- not run: changes the settings of your shell -->
```sh
eval "$(ymlio completion bash)"
ymlio completion zsh > "${fpath[1]}/_ymlio"
ymlio completion fish > ~/.config/fish/completions/ymlio.fish
```

Where these lines belong for each shell, PowerShell too, is in [Install ymlio](../installation.md#tab-completion).
