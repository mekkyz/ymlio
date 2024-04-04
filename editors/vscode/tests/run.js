// Tests the extension in a real VS Code without a window. Usage: node tests/run.js [VERSION]
// VSCODE names a program that is there already, FOLDER a place for all files of the tests, WHICH only some files with tests.
const { spawn } = require("node:child_process");
const { mkdirSync, mkdtempSync, readFileSync, rmSync } = require("node:fs");
const { tmpdir } = require("node:os");
const { join } = require("node:path");
const { downloadAndUnzipVSCode } = require("@vscode/test-electron");
const { engines } = require("../package.json");

const extension = join(__dirname, "..");
const longest = 300_000;

const start = (program, folder, words, which) => {
  const results = join(folder, "results.txt");
  const place = (name) => {
    mkdirSync(join(folder, name), { recursive: true });
    return join(folder, name);
  };
  const flags = [
    place("workspace"),
    `--user-data-dir=${place("user")}`,
    `--extensions-dir=${place("extensions")}`,
    `--extensionDevelopmentPath=${extension}`,
    `--extensionDevelopmentPath=${join(__dirname, "neighbour")}`,
    `--extensionTestsPath=${join(__dirname, "inside", "index.js")}`,
    "--disable-updates",
    "--disable-telemetry",
    "--skip-welcome",
    "--skip-release-notes",
    "--no-sandbox",
    "--disable-gpu",
    "--password-store=basic",
    ...(process.platform === "linux" ? ["--ozone-platform=headless"] : []),
    ...words,
  ];
  const env = { ...process.env, RESULTS: results, WHICH: which };
  // set by a terminal inside of VS Code
  for (const name of Object.keys(env)) if (/^(VSCODE_|ELECTRON_)/.test(name)) delete env[name];
  return new Promise((resolve) => {
    const child = spawn(program, flags, { env, stdio: ["ignore", "pipe", "pipe"], timeout: longest });
    let log = "";
    for (const stream of [child.stdout, child.stderr]) stream.on("data", (data) => (log += data));
    child.on("close", () => {
      let text = "";
      try {
        text = readFileSync(results, "utf8");
      } catch {
        text = `VS Code gave no results\n${log.slice(-3000)}`;
      }
      console.log(text);
      resolve(text.trimEnd().endsWith("all passed"));
    });
  });
};

const main = async () => {
  const wanted = process.argv[2] ?? engines.vscode.replace("^", "");
  const program = process.env.VSCODE ?? (await downloadAndUnzipVSCode(wanted));
  const base = mkdtempSync(join(process.env.FOLDER ?? tmpdir(), "ymlio-vscode-"));
  const runs = [
    ["--disable-workspace-trust", process.env.WHICH ?? "marks repairs split put-back speed"],
    ["", "untrusted"],
  ];
  let isFine = true;
  for (const [index, [flag, which]] of runs.entries()) {
    const folder = join(base, String(index));
    mkdirSync(folder);
    isFine = (await start(program, folder, flag ? [flag] : [], which)) && isFine;
  }
  rmSync(base, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
  process.exitCode = isFine ? 0 : 1;
};

main();
