// Puts the extension together in the folder dist.
const { execFileSync } = require("node:child_process");
const { copyFileSync, mkdirSync, readFileSync, rmSync } = require("node:fs");
const { homedir } = require("node:os");
const { join } = require("node:path");
const { buildSync } = require("esbuild");

const root = join(__dirname, "..", "..");
const target = "wasm32-unknown-unknown";
const cargo = (words, options) => execFileSync("cargo", words, { cwd: root, encoding: "utf8", ...options });

// the package needs the licence of every library that is in it
const notices = join(root, "crates", "ymlio-wasm", "THIRD-PARTY.txt");
const tree = cargo(["tree", "--locked", "--package", "ymlio-wasm", "--target", target, "--edges", "normal", "--prefix", "none"]);
const libraries = tree.split("\n").map((line) => line.split(" ")[0]).filter((name) => name && !name.startsWith("ymlio-"));
const missing = libraries.filter((name) => !readFileSync(notices, "utf8").includes(`\n${name}, `));
if (missing.length) throw new Error(`${notices} does not name ${missing.join(", ")}`);

// no path of this computer gets into the library
const paths = { [process.env.CARGO_HOME ?? join(homedir(), ".cargo")]: "/cargo", [root]: "/ymlio" };
const flags = Object.entries(paths).map(([path, name]) => `--remap-path-prefix=${path}=${name}`);
const env = { ...process.env, CARGO_ENCODED_RUSTFLAGS: flags.join("\x1f") };
cargo(["build", "--locked", "--profile", "editor", "--package", "ymlio-wasm", "--target", target], { env, stdio: "inherit" });
const { target_directory: built } = JSON.parse(cargo(["metadata", "--format-version", "1", "--no-deps"], { maxBuffer: 1 << 26 }));

const dist = join(__dirname, "dist");
rmSync(dist, { recursive: true, force: true });
mkdirSync(dist);
copyFileSync(join(built, target, "editor", "ymlio_wasm.wasm"), join(dist, "ymlio.wasm"));
copyFileSync(notices, join(dist, "THIRD-PARTY.txt"));
buildSync({
  absWorkingDir: __dirname,
  entryPoints: ["src/extension.js", "src/worker.js"],
  outdir: "dist",
  bundle: true,
  minify: true,
  format: "cjs",
  target: "es2023",
  external: ["vscode"],
});
