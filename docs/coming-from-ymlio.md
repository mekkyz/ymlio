# Coming from ymlio

confq was called ymlio until version 1.3. It is the same program, and your scripts do not have to change: the command `ymlio` works in every
1.x, and each way to install confq brings both commands. Only a workflow for GitHub needs another line.

## One line to change in a workflow for GitHub

GitHub leads links, clones and downloads from `mekkyz/ymlio` to `mekkyz/confq`, but not an action. A workflow with
`uses: mekkyz/ymlio@v1.3.0` ends with the error `repository not found` now. Write the new name, and the old versions work there too:

```yaml
- uses: mekkyz/confq@v1.6.0
```

`git grep mekkyz/ymlio@` finds the places.

## What stays

- `ymlio` takes the same arguments and gives the same output and the same exit codes. Its messages and corrected commands say `ymlio`, and
  those of `confq` say `confq`. Only `ymlio --help` has a line about the new name.
- The comment `# ymlio: ignore RULE` counts for both commands. Write `# confq: ignore RULE` only when nobody needs a version before 1.4 for the
  file any more, because such a version does not know it.
- `merge=ymlio` in a file with attributes and the settings `merge.ymlio` of git keep working.
- The variables `YMLIO_PLAIN`, `YMLIO_VERSION` and `YMLIO_FOLDER` count if the one with `CONFQ_` is not set.
- Scripts for tab completion that `ymlio completion` has written keep working.
- The hooks `ymlio-lint` and `ymlio-check` for pre-commit are still there, and the images `ghcr.io/mekkyz/ymlio` get every new version.
- The report for SARIF still calls the program `ymlio`, so GitHub does not close your findings and open them again. Only the address of the
  project in it is the new one. The fingerprints for GitLab stay too.
- Files such as `.ymlio-unfinished` [keep their names](files.md#if-a-run-is-stopped).

## What is new

- `confq merge --install` writes `merge=confq` and `merge.confq`, and leaves what `ymlio merge --install` has written. With one of the two
  commands, `merge --uninstall` takes both away.
- The website is <https://confq.dev>, and the project is at <https://github.com/mekkyz/confq>.
- From 1.4 on, the files of a release and the folder in an archive start with `confq-`. In the archives for Linux and macOS, `ymlio`
  is only a link to `confq`, so a script that takes one file out has to take `confq` too.
- The library is now `confq-core`. `ymlio-core` gets no new versions.

## Update

Each of these brings both commands.

| Installed with | Update |
|---|---|
| the script | `curl -fsSL https://confq.dev/install.sh \| sh`, in the same folder as before |
| Homebrew | `brew update`, then `brew upgrade`. ymlio becomes confq by itself |
| Scoop | `scoop update ymlio` |
| npm | `npm install --global @ymlio/cli@latest` |
| pipx or uv | `pipx upgrade ymlio` or `uv tool upgrade ymlio` |
| Cargo | `cargo install --locked ymlio` |
| `.deb`, `.rpm` | install the [new file](installation.md#packages-for-linux). It takes the place of the package `ymlio` |
| `.apk` | install the new file, then `sudo apk del ymlio` |
| mise | `mise unuse --global github:mekkyz/ymlio`, then `mise use --global github:mekkyz/confq` |

With Scoop, npm, pipx, uv and Cargo, the package with the old name goes on too. For the one with the new name, remove the old one first and
then [install confq](installation.md), because both bring the same two commands. This also holds for `pip` in a virtual environment. On
PyPI, the new name is `confq-cli`. With pnpm, and with npm on Windows, `ymlio` from `@confq/cli` does the same as `confq` and also calls
itself confq in its messages. The one from `@ymlio/cli` calls itself ymlio.

For pre-commit, `repo: https://github.com/mekkyz/ymlio` keeps working, and `repo: https://github.com/mekkyz/confq` is the new address.
