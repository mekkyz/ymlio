# How a release is made

A tag such as `v1.2.3` starts [release.yml](../.github/workflows/release.yml). Nothing is public before two machines have built the
same files and the programs have started on Linux, macOS and Windows.

## Every time

1. Write the version into `Cargo.toml`, in two places, and run `cargo check` to update `Cargo.lock`.
2. Write the date into `CHANGELOG.md`.
3. Tag this commit on `main` and push the tag.
4. Download `files` from the run of the workflow, and open a pull request for [winget-pkgs](https://github.com/microsoft/winget-pkgs)
   with the files of `winget/` in `manifests/m/mekkyz/ymlio/VERSION`.

If a job fails, press "Re-run failed jobs". It skips what is already public.

## Once, before the first release

Only the owner of the repository can do this, in this order:

1. Make accounts with two-factor login on [crates.io](https://crates.io), [PyPI](https://pypi.org) and
   [npm](https://www.npmjs.com), and the organisation `ymlio` on npm.
2. In the settings of this repository, make an environment `release` that only accepts tags `v*`. Under "Security", switch on
   "Private vulnerability reporting".
3. On PyPI, add a "pending publisher" with the repository `mekkyz/ymlio`, the workflow `release.yml` and the environment `release`.
   This does not reserve the name.
4. Make the repositories `mekkyz/homebrew-tap` (empty, with a README) and `mekkyz/apt` (with the files of [apt](apt)). Give each one
   its own deploy key with write access. The private keys are the secrets `TAP_DEPLOY_KEY` and `APT_DEPLOY_KEY` in the environment
   `release`.
5. Make the signing key for the apt source on your own computer and keep a copy offline. If it is lost, every user has to download
   the source again. It is the secret `APT_SIGNING_KEY` in the environment `github-pages` of `mekkyz/apt`. Set the pages of that
   repository to "GitHub Actions".
6. Push a test version such as `v0.9.0`. The jobs `crates` and `npm` fail, because the first version has to be published by hand:
   - `cargo publish --package ymlio-core`, then `cargo publish --package ymlio`
   - `npm publish` in each folder of `registries/npm` from `registries.tar` of the run, the folder `ymlio` last

   Then set up "trusted publishing" for both crates and all seven npm packages, with `release.yml` and the environment `release`, and
   press "Re-run failed jobs".
7. Make the container image public, under "Packages". This cannot be undone.
8. Remove "Version 1.0 is not released yet" from `README.md` and `docs/installation.md`.

## Build all files here

This needs [goreleaser](https://goreleaser.com), [zig](https://ziglang.org), `cargo-zigbuild`, `cargo-auditable` and
[syft](https://github.com/anchore/syft). It writes the files into `dist` and publishes nothing:

<!-- not run: needs these programs and takes minutes -->
```sh
goreleaser release --snapshot --clean
```
