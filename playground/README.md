# The playground

<https://mekkyz.github.io/ymlio/playground/> shows in the browser what ymlio does: open a YAML file, change one of its parts and see that only this
change comes back into the file. It also marks traps and shows a possible repair for a broken file.

The library of ymlio runs in the browser, and nothing is sent: the `Content-Security-Policy` of the page forbids every other address.

It is a part of the [website](../website/README.md), which takes the finished page from `playground/dist`. Every push to `main` tests both
and puts them online ([pages.yml](../.github/workflows/pages.yml)).

## Build it

This needs Rust with the target `wasm32-unknown-unknown`. Any web server can show the folder `dist`:

<!-- not run: needs the target for wasm, and the server runs until somebody stops it -->
```sh
playground/build.sh
python3 -m http.server --directory playground/dist
```

A visitor downloads about 360 KB, nearly all of it the wasm file. The page takes files up to 1 MB.

## Test it

This needs Node.js 20 or newer and Chrome. `CHROME` names a browser other than `/usr/bin/google-chrome`. With `YMLIO`, the tests also
run the commands from the page with the real program. `PLAYGROUND` names another folder than `playground/dist`:

<!-- not run: needs Node.js and Chrome -->
```sh
npm ci --prefix playground
YMLIO=$PWD/target/debug/ymlio npm test --prefix playground
```
