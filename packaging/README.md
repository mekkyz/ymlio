# How a release is made

A tag such as `v1.2.3` starts [release.yml](../.github/workflows/release.yml). Nothing is public before two machines have built the
same files and the programs have started on Linux, macOS and Windows.

## Every time

1. Write the version into `Cargo.toml`, in two places, and run `cargo check` to update `Cargo.lock`.
2. Write the date into `CHANGELOG.md`. The part of this version becomes the text of the release.
3. Tag this commit on `main` and push the tag.

If a job fails, press "Re-run failed jobs". It skips what is already public.

## Publish everywhere, later

A release appears on GitHub only, until the repository variable `PUBLISH_EVERYWHERE` is `true`. Before that, the owner has to do this, in
this order:

1. Make accounts with two-factor login on [crates.io](https://crates.io), [PyPI](https://pypi.org) and
   [npm](https://www.npmjs.com), and the organisation `ymlio` on npm.
2. On PyPI, add a "pending publisher" with the repository `mekkyz/ymlio`, the workflow `release.yml` and the environment `release`.
   This does not reserve the name.
3. Make the repositories `mekkyz/homebrew-tap` (empty, with a README) and `mekkyz/apt` (with the files of [apt](apt)). Give each one
   its own deploy key with write access. The private keys are the secrets `TAP_DEPLOY_KEY` and `APT_DEPLOY_KEY` in the environment
   `release`.
4. Make the signing key for the apt source on your own computer and keep a copy offline. If it is lost, every user has to download
   the source again. It is the secret `APT_SIGNING_KEY` in the environment `github-pages` of `mekkyz/apt`. Set the pages of that
   repository to "GitHub Actions".
5. Set the variable and push the next version. The jobs `crates` and `npm` fail, because the first version has to be published by hand:
   - `cargo publish --package ymlio-core`, then `cargo publish --package ymlio`
   - `npm publish` in each folder of `registries/npm` from `registries.tar` of the run, the folder `ymlio` last

   Then set up "trusted publishing" for both crates and all seven npm packages, with `release.yml` and the environment `release`, and
   press "Re-run failed jobs".
6. Make the container image public, under "Packages". This cannot be undone.
7. For winget, open a pull request for [winget-pkgs](https://github.com/microsoft/winget-pkgs) with the files of `winget/` from the run, in
   `manifests/m/mekkyz/ymlio/VERSION`, for each version.
8. Add the new ways to `README.md` and `docs/installation.md`. Until then, the hook for pre-commit uses the installed program, because
   anybody could take the name `ymlio` on PyPI. Now it can install the package: `language: python` in `.pre-commit-hooks.yaml` and a
   `setup.py` that needs `ymlio` in the same version.

## Record the view again

The recording in the `README.md` is a real session. [agg](https://github.com/asciinema/agg) makes the picture from it:

<!-- not run: needs agg -->
```sh
cargo build --release
python3 packaging/record-view.py target/release/ymlio target/view.cast
agg --font-family "DejaVu Sans Mono" --font-size 28 --last-frame-duration 1.2 target/view.cast docs/pictures/view.gif
```

The start page of the website shows the same recording as a video, which is smaller and can be stopped. The still picture is the
second 14 of it:

<!-- not run: needs ffmpeg and cwebp -->
```sh
ffmpeg -i docs/pictures/view.gif -vf "pad=1382:824:color=0x1d1f21,format=yuv420p" -r 10 -c:v libx264 -preset veryslow -crf 30 \
  -tune animation -movflags +faststart -an website/public/recording.mp4
ffmpeg -ss 14 -i website/public/recording.mp4 -frames:v 1 target/recording.png
cwebp -lossless target/recording.png -o website/public/recording.webp
```

`website/public/preview.png`, which other sites show beside a link, is the dialog for saving from a recording with 68 x 14 characters
(`WIDTH` and `HEIGHT` in `record-view.py`), with a border up to 1200 x 630 pixels.

## Build all files here

This needs [goreleaser](https://goreleaser.com), [zig](https://ziglang.org), `cargo-zigbuild`, `cargo-auditable` and
[syft](https://github.com/anchore/syft). It writes the files into `dist` and publishes nothing:

<!-- not run: needs these programs and takes minutes -->
```sh
goreleaser release --snapshot --clean
```
