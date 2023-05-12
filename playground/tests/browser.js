// A server for the built page and a browser for the tests.
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { gzipSync } from "node:zlib";

const require = createRequire(import.meta.url);
const puppeteer = require("puppeteer-core");

/** The folder that build.sh has filled. */
export const folder = process.env.PLAYGROUND ?? new URL("../dist", import.meta.url).pathname;
export const axe = () => readFile(process.env.AXE ?? require.resolve("axe-core/axe.min.js"), "utf8");

const types = {
  ".html": "text/html; charset=utf-8",
  ".css": "text/css",
  ".js": "text/javascript",
  ".svg": "image/svg+xml",
  ".yml": "text/yaml",
  ".wasm": "application/wasm",
};

/** Serves the files with gzip and in a folder, like GitHub. */
export const serve = async () => {
  const place = "/ymlio/";
  const asked = [];
  const server = createServer(async (request, response) => {
    const path = normalize(decodeURIComponent(new URL(request.url, "http://localhost").pathname));
    const name = path === place ? "index.html" : path.slice(place.length);
    const content = path.startsWith(place) && (await readFile(join(folder, name)).catch(() => null));
    asked.push({ method: request.method, path, isThere: Boolean(content) });
    if (content) {
      const packed = gzipSync(content, { level: 9 });
      response.writeHead(200, { "content-type": types[extname(name)], "content-encoding": "gzip", "content-length": packed.length }).end(packed);
    } else {
      response.writeHead(404).end();
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { address: `http://127.0.0.1:${server.address().port}${place}`, asked, stop: () => server.close() };
};

export const launch = async () => {
  const profile = await mkdtemp(join(process.env.PROFILES ?? tmpdir(), "playground-"));
  const browser = await puppeteer.launch({
    executablePath: process.env.CHROME ?? "/usr/bin/google-chrome",
    headless: true,
    userDataDir: profile,
    args: ["--no-first-run", "--disable-background-networking", "--disable-component-update"],
  });
  const stop = async () => {
    await browser.close();
    await rm(profile, { recursive: true, force: true, maxRetries: 5 });
  };
  return { browser, stop };
};

/** Opens the page and waits until it has taken the first example apart. */
export const open = async (browser, address, { scheme = "light", width = 1280, height = 900, isPhone = false } = {}) => {
  const tab = await browser.newPage();
  tab.mistakes = [];
  tab.asked = [];
  tab.on("request", (request) => tab.asked.push(request.url()));
  tab.on("pageerror", (error) => tab.mistakes.push(String(error)));
  tab.on("console", (message) => message.type() === "error" && tab.mistakes.push(message.text()));
  await tab.setViewport({ width, height, isMobile: isPhone, hasTouch: isPhone, deviceScaleFactor: isPhone ? 2 : 1 });
  await tab.emulateMediaFeatures([{ name: "prefers-color-scheme", value: scheme }]);
  await tab.goto(address);
  await tab.waitForSelector("#names [role=tab]", { timeout: 20_000 });
  return tab;
};
