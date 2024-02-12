// Tests the extension in the browser version of VS Code, with Chrome without a window. Usage: node tests/web.js
// VSCODE_WEB names a folder with the browser version, CHROME a browser, FOLDER a place for all files of the tests.
const { execFileSync, spawn } = require("node:child_process");
const { mkdirSync, mkdtempSync, rmSync, writeFileSync } = require("node:fs");
const { readFile } = require("node:fs/promises");
const { createServer } = require("node:http");
const { tmpdir } = require("node:os");
const { extname, join } = require("node:path");
const { buildSync } = require("esbuild");

const extension = join(__dirname, "..");
const longest = 180_000;
const types = {
  ".css": "text/css",
  ".html": "text/html",
  ".js": "text/javascript",
  ".json": "application/json",
  ".svg": "image/svg+xml",
  ".wasm": "application/wasm",
};

const download = async (base) => {
  const answer = await fetch("https://update.code.visualstudio.com/latest/web-standalone/stable");
  if (!answer.ok) throw new Error(`the browser version cannot be loaded: ${answer.status}`);
  writeFileSync(join(base, "web.tar.gz"), Buffer.from(await answer.arrayBuffer()));
  execFileSync("tar", ["xzf", "web.tar.gz"], { cwd: base });
  return join(base, "vscode-web");
};

const page = (host) => {
  const place = (path) => ({ scheme: "http", authority: host, path });
  const settings = {
    productConfiguration: { enableTelemetry: false, webEndpointUrlTemplate: `http://{{uuid}}.${host}/code` },
    developmentOptions: { extensions: [place("/extension")], extensionTestsPath: place("/extension/tests/web-tests.js") },
  };
  return `<!DOCTYPE html>
<meta charset="utf-8">
<link rel="stylesheet" href="/code/out/vs/workbench/workbench.web.main.internal.css">
<body>
<script>globalThis._VSCODE_FILE_ROOT = "http://${host}/code/out/";</script>
<script src="/code/out/nls.messages.js"></script>
<script type="module">
  import { create, URI } from "/code/out/vs/workbench/workbench.web.main.internal.js";
  const workspace = { folderUri: URI.from({ scheme: "tmp", path: "/project" }) };
  create(document.body, {
    ...${JSON.stringify(settings)},
    workspaceProvider: { workspace, trusted: true, open: async () => false },
  });
</script>`;
};

const main = async () => {
  const base = mkdtempSync(join(process.env.FOLDER ?? tmpdir(), "ymlio-web-"));
  const code = process.env.VSCODE_WEB ?? (await download(base));
  buildSync({
    entryPoints: [join(__dirname, "inside", "web.js")],
    outfile: join(base, "web-tests.js"),
    bundle: true,
    format: "cjs",
    external: ["vscode"],
  });
  const fileOf = (path) => {
    if (path === "/extension/tests/web-tests.js") return join(base, "web-tests.js");
    if (path.startsWith("/extension/")) return join(extension, path.slice("/extension/".length));
    return path.startsWith("/code/") ? join(code, path.slice("/code/".length)) : undefined;
  };
  let finish;
  const results = new Promise((resolve) => (finish = resolve));
  const server = createServer(async (request, response) => {
    const { pathname } = new URL(request.url, "http://localhost");
    const path = decodeURIComponent(pathname);
    response.setHeader("Access-Control-Allow-Origin", "*");
    response.setHeader("Cross-Origin-Resource-Policy", "cross-origin");
    if (path === "/results") {
      let text = "";
      for await (const piece of request) text += piece;
      response.end();
      if (text) finish(text);
      return;
    }
    response.setHeader("Content-Type", path === "/" ? "text/html" : (types[extname(path)] ?? "application/octet-stream"));
    if (path === "/") {
      response.end(page(request.headers.host));
      return;
    }
    const content = path.includes("..") || !fileOf(path) ? undefined : await readFile(fileOf(path)).catch(() => undefined);
    if (!content) response.statusCode = 404;
    response.end(content);
  });
  await new Promise((resolve) => server.listen(0, "localhost", resolve));
  mkdirSync(join(base, "chrome"));
  const flags = ["--headless=new", "--no-first-run", "--disable-gpu", "--no-sandbox", `--user-data-dir=${join(base, "chrome")}`];
  const chrome = spawn(process.env.CHROME ?? "google-chrome", [...flags, `http://localhost:${server.address().port}/`], {
    stdio: "ignore",
  });
  const timer = setTimeout(() => finish("no results in time"), longest);
  const text = await results;
  clearTimeout(timer);
  console.log(text);
  const closed = new Promise((resolve) => chrome.on("close", resolve));
  chrome.kill();
  await closed;
  server.closeAllConnections();
  server.close();
  rmSync(base, { recursive: true, force: true, maxRetries: 5, retryDelay: 500 });
  process.exitCode = text.trimEnd().endsWith("all passed") ? 0 : 1;
};

main();
