# How a release is made

A tag such as `v1.2.3` starts [release.yml](../.github/workflows/release.yml). Nothing is public before two machines have built the
same files and all six programs were started on Linux, macOS and Windows.

## Every time

1. Write the version into `Cargo.toml`, in two places, and run `cargo check`, so that `Cargo.lock` has it too.
2. Write the date into `CHANGELOG.md`.
3. Put the tag on this commit in `main` and push it.
4. Download `files` from the run of the workflow, and open a pull request with `winget/` in
   [winget-pkgs](https://github.com/microsoft/winget-pkgs), in the folder `manifests/m/mekkyz/ymlio/VERSION`.

If one job fails, "Re-run failed jobs" is enough. What is public already is skipped.

## Once, before the first release

Only the owner of the repository can do this, in this order:

1. Make accounts with a second factor on [crates.io](https://crates.io), [PyPI](https://pypi.org) and [npm](https://www.npmjs.com),
   and the organisation `ymlio` on npm.
2. GitHub, settings of this repository: an environment `release` that only accepts tags `v*`. Under "Security", switch on
   "Private vulnerability reporting", because `SECURITY.md` leads there.
3. PyPI: add a "pending publisher" with the repository `mekkyz/ymlio`, the workflow `release.yml` and the environment `release`. This
   does not reserve the name.
4. Make the repositories `mekkyz/homebrew-tap` (empty, with a README) and `mekkyz/apt` (with the files of [apt](apt)). Each one gets
   a deploy key of its own with write access. The private halves are the secrets `TAP_DEPLOY_KEY` and `APT_DEPLOY_KEY` in
   the environment `release` of this repository.
5. Make the key that signs the apt source on your own computer, and keep a copy that is not online. If it is lost, every user has to
   load the source again. It is the secret `APT_SIGNING_KEY` in the environment `github-pages` of `mekkyz/apt`. Set the pages of
   that repository to "GitHub Actions".
6. Push the tag of a first version that nobody has to use, such as `v0.9.0`. The jobs `crates` and `npm` fail, because both places want
   the first version by hand:
   - `cargo publish --package ymlio-core`, then `cargo publish --package ymlio`
   - `npm publish` in each folder of `registries/npm` from the file `registries.tar` of the run, the folder `ymlio` last

   Then set up "trusted publishing" for both crates and all seven npm packages, with `release.yml` and the environment `release`, and
   press "Re-run failed jobs".
7. Make the container image public, under "Packages". This cannot be undone.
8. Take the sentence "Version 1.0 is not released yet" out of `README.md` and `docs/installation.md`.

## The files here

| File | What it does |
|---|---|
| `cargo.sh` | cargo for a release: the same bytes each time, no folder names of the computer, a list of the crates in the program |
| `shell-files.py` | manual pages and completion scripts, from the program itself |
| `registries.py` | packages for npm and PyPI from the finished programs |
| `store-files.py` | the files for Homebrew, Scoop and winget from the checksums |
| `start-test.sh` | starts the program of a system from the archive, the wheel and the npm package |
| `other-repository.sh` | tells `homebrew-tap` and `apt` about a new version |
| `apt/` | everything for the repository `mekkyz/apt`, with a test of its own |
| `test-install.sh` | tries `install.sh`, also with wrong and broken downloads |

## Build all files here

Needs [goreleaser](https://goreleaser.com), [zig](https://ziglang.org), `cargo-zigbuild`, `cargo-auditable` and
[syft](https://github.com/anchore/syft). The files are in `dist` then, and nothing is published:

<!-- not run: needs these programs and takes minutes -->
```sh
goreleaser release --snapshot --clean
```
