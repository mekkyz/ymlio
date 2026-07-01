# confq completion

Print a script for tab completion in your shell.

```text
confq completion SHELL
```

The tab key completes commands, flags, files, and the keys of the file on the command line. `SHELL` is bash, zsh, fish, elvish or powershell.

## Examples

<!-- not run: changes the settings of your shell -->
```sh
eval "$(confq completion bash)"
confq completion zsh > "${fpath[1]}/_confq"
confq completion fish > ~/.config/fish/completions/confq.fish
```

Where these lines belong for each shell, PowerShell too, is in [Install confq](../installation.md#tab-completion).
