# The playground

A page that shows in the browser what ymlio does: paste or open a YAML file, look at its parts, change one of them, and see that
only this change comes back into the file. It also marks traps, and shows a possible repair for a broken file.

The library of ymlio runs in the browser. Nothing is sent: the page forbids itself every other address
(`Content-Security-Policy`), and the wasm file has no way to reach one.

## Build it

Needs Rust with the target `wasm32-unknown-unknown`. Any web server can show the folder `dist`, for example the one of Python:

<!-- not run: needs the target for wasm, and the server runs until somebody stops it -->
```sh
playground/build.sh
python3 -m http.server --directory playground/dist
```

A visitor loads about 360 KB with gzip, nearly all of it the wasm file. A file can have up to 1 MB.

## Test it

Needs Node.js 20 or newer and Chrome. `CHROME` names another browser than `/usr/bin/google-chrome`, and with `YMLIO` the
commands that the page shows are tried with the real program:

<!-- not run: needs Node.js and Chrome -->
```sh
npm ci --prefix playground
YMLIO=$PWD/target/debug/ymlio npm test --prefix playground
```

## What is where

| File | What it does |
|---|---|
| `page.js`, `page.css`, `index.html` | the page |
| `editor.js` | a text field with coloured text below it |
| `worker.js`, `library.js` | the library, beside the page, so that typing never waits for it |
| `examples/` | the files behind the buttons |
| `../crates/ymlio-wasm` | the questions that the page asks, answered with `ymlio-core` |
