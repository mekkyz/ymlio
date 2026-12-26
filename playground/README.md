# The playground

<https://confq.dev/playground/> shows a YAML or JSON file on the left and one of its parts on the right. Change the part, and only these lines of the
file change. The page also marks traps and repairs broken files.

The library of confq runs in the browser, and nothing is sent: the `Content-Security-Policy` of the page forbids every other address. A copied
link has the text behind its `#`, a part of the address that stays in the browser. Words that were there before are not in the link. The open
files stay in the tab until somebody closes it.

It is a part of the [website](../website/README.md), which takes the finished page from `playground/dist` and puts its own header on top.
Each pull request tests both, and every push to `main` puts them online ([pages.yml](../.github/workflows/pages.yml)).

## Build it

This needs Rust with the target `wasm32-unknown-unknown`, and Node.js for the compiler of TypeScript. Any web server can show the folder
`dist`:

<!-- not run: needs the target for wasm, and the server runs until somebody stops it -->
```sh
npm ci --prefix playground --ignore-scripts
playground/build.sh
python3 -m http.server --directory playground/dist
```

`build.sh` checks the types and makes one `.js` file from each `.ts` file, with nothing from other packages in it. `library.ts` has the types
of the answers, which `crates/confq-wasm` writes.

A visitor downloads about 650 KB, nearly all of it the wasm file. The page takes files up to 1 MB.

## Test it

This needs Node.js 22.12 or newer, Chrome and Firefox. `CHROME` names a browser other than `/usr/bin/google-chrome`, `FIREFOX` another
one than `/usr/bin/firefox`. With `CONFQ`, the tests also run the commands from the page with the real program. With
`SITE=$PWD/website/dist`, they open the page in the built website:

<!-- not run: needs Node.js, Chrome and Firefox -->
```sh
CONFQ=$PWD/target/debug/confq npm test --prefix playground
```
