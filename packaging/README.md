# How a release is made

A tag such as `v1.2.3` starts [release.yml](../.github/workflows/release.yml). Nothing is public before two machines have built the
same files and the programs have started on Linux, macOS and Windows.

## Every time

1. Write the version into `Cargo.toml`, in two places, and run `cargo check` to update `Cargo.lock`. The second place keeps its `=`. Without
   it, `cargo install` of this version would later take a newer `confq-core`, whose functions can be others.
   `CONFQ_RENEW=1 cargo test --test documentation -- --test-threads=1` writes it into the pages and into
   `pyproject.toml`, from which pre-commit takes it. A test fails without it.
2. Write the date into `CHANGELOG.md`. The part of this version becomes the text of the release.
3. When the tests of this commit on `main` are green, press "Run workflow" at
   [release a version](https://github.com/mekkyz/confq/actions/workflows/new-version.yml). It takes the version from `Cargo.toml`, sets
   the tag and starts the release. Pushing a tag such as `v1.2.3` yourself does the same.
4. When the release is public, measure the [comparison](../docs/comparison.md) again. Write the new confq into
   [tools.json](../comparison/tools.json): the version, the address, the checksum and the path in `program`. Start the workflow
   [comparison](../.github/workflows/comparison.yml), and then put the numbers of its `results.json` into the page:

<!-- not run: needs the results of the workflow -->
```sh
python3.12 comparison/compare.py --write-page results.json
```

   If `confq merge` changed, write the new confq into [merges.json](../comparison/merges.json) too, and measure
   [the merges](../docs/merge.md#confq-or-mergiraf) again on a computer that does nothing else:

<!-- not run: downloads the files and builds Mergiraf -->
```sh
python3.12 comparison/merge.py
python3.12 comparison/merge.py --write-page target/comparison/merges/results.json
```

If a job of the release fails, press "Re-run failed jobs". It skips what is already public.

## The old name of the repository

Nobody may ever make a new repository with the name `mekkyz/ymlio`. It would switch off all redirects: links, clones, downloads, pre-commit and
the install script of older versions.

## Places

A release always appears on GitHub. The repository variable `PUBLISH_TO` names the other places, such as `crates npm pypi homebrew`:

| Word | Place | What it needs |
|---|---|---|
| `crates` | crates.io | "trusted publishing" for `confq-core`, `confq` and `ymlio` |
| `npm` | npm | the permission [below](#npm) |
| `pypi` | PyPI | a publisher with `mekkyz/confq`, `release.yml` and the environment `release`, for `confq-cli` and `ymlio` |
| `homebrew` | Homebrew and Scoop, both in [homebrew-tap](https://github.com/mekkyz/homebrew-tap) | the secret `TAP_DEPLOY_KEY` in the environment `release`, done |
| `apt` | `mekkyz/apt` with the files of [apt](apt), needs `homebrew` too | the secret `APT_DEPLOY_KEY`, and a signing key |
| `image` | the [container images](#container-images) on GitHub | the word has to be there before the first tag, because no release has built images so far. After it, make both `confq` and `ymlio` public once, under "Packages". This cannot be undone |

Make the signing key for apt on your own computer and keep a copy offline. If it is lost, every user has to download the source again. It is
the secret `APT_SIGNING_KEY` in the environment `github-pages` of `mekkyz/apt`. Set the pages of that repository to "GitHub Actions".

For winget, open a pull request for [winget-pkgs](https://github.com/microsoft/winget-pkgs) with the files of `winget/` from the run, in
`manifests/m/mekkyz/confq/VERSION`, for each version. `winget/ymlio` belongs into `manifests/m/mekkyz/ymlio/VERSION`.

## npm

The organisation `confq` on npm has seven packages: `@confq/cli` and one for each system. `@ymlio/cli` only needs `@confq/cli`, for people
who installed it before version 1.4.

The permission needs a package that exists, so a new one gets a small first version by hand.

npm drops the permission for `release.yml` if nothing is published within two days. So give it right before a release. This needs
npm 11.15 or newer and asks for the second factor:

<!-- not run: changes the packages on npm -->
```sh
npm login
for name in @confq/{linux-x64,linux-arm64,darwin-x64,darwin-arm64,win32-x64,win32-arm64,cli} @ymlio/cli; do
  npm trust github "$name" --repo mekkyz/confq --file release.yml --env release --allow-publish --yes
done
```

After the first release that used it, the permission stays.

## The modules for Python and JavaScript

They have no packages of their own: `import confq` is in the package on PyPI, and `require("@confq/cli")` in the one on npm. So they need no
other name and no other permission. [registries.py](registries.py) puts them into the packages with the version of the program, and
[start-test.sh](start-test.sh) changes a file with both on every system before anything is public.

The one for JavaScript is TypeScript. `registries.py` makes `index.js` and `index.d.ts` out of `npm/cli/index.ts`, so they always fit each
other, and it stops if a type is wrong. It needs Node.js 18 or newer and the compiler. This loads it, and tries the module with the program
in `target/debug`:

<!-- not run: needs Node.js and loads its packages -->
```sh
cargo build
npm ci --prefix packaging/npm --ignore-scripts
node --test packaging/npm/cli.test.js
```

The job `modules` of [test.yml](../.github/workflows/test.yml) runs all their tests on Linux, macOS and Windows, with the oldest versions of
Python and Node that the pages name and with newer ones. If the pages name other versions one day, change them there too. `ymlio` on PyPI has
no module, because it never had one.

## The packages with the name from before version 1.4

An update of `ymlio` has to bring confq, so these come out with each 1.x:

- crates.io: `ymlio` starts the crate `confq`. [crate.py](old-names/crate.py) writes it.
- PyPI: the package is `confq-cli`, because PyPI does not allow `confq`. `ymlio` has the same programs and does not need it. pip removes the
  old files after it has installed what a package needs, and pipx and uv only show the commands of the package itself.
- npm: `@ymlio/cli` needs `@confq/cli`.
- Homebrew: `formula_renames.json` moves an installed ymlio. Scoop and winget have the same files under both names.
- `ghcr.io/mekkyz/ymlio` has an image of its own, because people copy `/ymlio` out of it.

## Make the built-in schemas again

`confq validate` has the schemas of Kubernetes, Kustomize, Compose, GitHub, GitLab and Helm inside. The versions stand at the top of the script. For a
new version of Kubernetes, or of Kustomize, change them there and in the name in `built_in.rs`:

<!-- not run: needs the internet -->
```sh
python3 packaging/schemas.py
```

It also writes what an editor says about the keys, into the files with `-words.txt` at the end.

The files of Kubernetes, Kustomize, Compose and the JSON Schema Store (Helm and Dependabot) have the Apache License 2.0, those of GitHub Actions and
GitLab the MIT License. Both texts and the names of the projects are in `LICENSE` and `NOTICE` in
[crates/confq/schemas](../crates/confq/schemas), and every package with the program brings both files.

## The licences of the crates

The program has other people's crates inside, and parts of Rust and Zig. Most of their licences ask that the text goes along, so every package
has the file `THIRD-PARTY-LICENSES`. [licences.py](licences.py) writes it for each release from `Cargo.lock` and the sources of the crates,
so nobody has to keep it up to date:

<!-- not run: needs the crates for all systems -->
```sh
python3 packaging/licences.py out/THIRD-PARTY-LICENSES
```

It stops at a crate without a text and at a licence that it does not know. A crate that only says the name of its licence stands in
`WITHOUT_TEXT` and gets the usual text. With `--check`, the script looks into a program and names each crate that is not in the file. The tests
do both, and [start-test.sh](start-test.sh) checks the packages of a release.

What Rust and Zig put into the program is in [compiler-licences.txt](compiler-licences.txt), made by hand. If the check names a crate that
is not in `Cargo.lock`, the standard library of Rust has a new one, and it belongs in there.

## Container images

[Dockerfile](../Dockerfile) makes two images. `latest` and `1.2.3` hold only the program. `alpine` and `1.2.3-alpine` also have a shell, because
a job of GitLab runs inside of its image. Compressed, the first one has about 5 MB and the second one 9 MB. git would nearly double that,
so a job that needs it runs `apk add git`.

The tests build both and start them with [test-image.sh](test-image.sh), as GitLab does it. [test.yml](../.github/workflows/test.yml) shows how
to do that on your own computer.

## Record the view again

The recording of the interactive view is a real session. [agg](https://github.com/asciinema/agg) makes the picture from it:

<!-- not run: needs agg -->
```sh
cargo build --release
python3 packaging/record-view.py target/release/confq target/view.cast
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
