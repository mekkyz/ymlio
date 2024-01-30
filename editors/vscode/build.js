// Puts the extension together in the folder dist.
const { execFileSync } = require("node:child_process");
const { copyFileSync, mkdirSync, rmSync } = require("node:fs");
const { join } = require("node:path");
const { buildSync } = require("esbuild");

const root = join(__dirname, "..", "..");
const target = "wasm32-unknown-unknown";
const cargo = (words, options) => execFileSync("cargo", words, { cwd: root, encoding: "utf8", ...options });

cargo(["build", "--locked", "--profile", "editor", "--package", "ymlio-wasm", "--target", target], { stdio: "inherit" });
const { target_directory: built } = JSON.parse(cargo(["metadata", "--format-version", "1", "--no-deps"], { maxBuffer: 1 << 26 }));

const dist = join(__dirname, "dist");
rmSync(dist, { recursive: true, force: true });
mkdirSync(dist);
copyFileSync(join(built, target, "editor", "ymlio_wasm.wasm"), join(dist, "ymlio.wasm"));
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
