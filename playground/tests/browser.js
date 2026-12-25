// A server for the built page and a browser for the tests.
import { createServer } from "node:http";
import { createRequire } from "node:module";
import { mkdtemp, readFile, rm } from "node:fs/promises";
import { tmpdir } from "node:os";
import { extname, join, normalize } from "node:path";
import { pathToFileURL } from "node:url";
import { gzipSync } from "node:zlib";

const require = createRequire(import.meta.url);
const puppeteer = require("puppeteer-core");

const { SITE } = process.env;

/** The folder that build.sh has filled, or its copy in a built website. */
export const folder = SITE ? join(SITE, "playground") : new URL("../dist", import.meta.url).pathname;
/** Loads a script of the page, as build.sh has made it from TypeScript. */
export const script = (name) => import(pathToFileURL(join(folder, name)).href);
export const axe = () => readFile(process.env.AXE ?? require.resolve("axe-core/axe.min.js"), "utf8");

const types = {
  ".html": "text/html; charset=utf-8",
  ".css": "text/css",
  ".js": "text/javascript",
  ".svg": "image/svg+xml",
  ".png": "image/png",
  ".webp": "image/webp",
  ".mp4": "video/mp4",
  ".md": "text/markdown; charset=utf-8",
  ".txt": "text/plain; charset=utf-8",
  ".xml": "application/xml",
  ".yml": "text/yaml",
  ".wasm": "application/wasm",
};

/** Serves the files below a place, with gzip like GitHub. */
export const serve = async (files, place = "/playground/") => {
  const asked = [];
  const server = createServer(async (request, response) => {
    const path = normalize(decodeURIComponent(new URL(request.url, "http://localhost").pathname));
    const name = path.slice(place.length).replace(/(^|\/)$/, "$1index.html");
    const content = path.startsWith(place) && (await readFile(join(files, name)).catch(() => null));
    asked.push({ method: request.method, path, isThere: Boolean(content) });
    const type = types[extname(name)] ?? "application/octet-stream";
    if (content && /^(image\/(png|webp)|video)/.test(type)) {
      response.writeHead(200, { "content-type": type, "content-length": content.length }).end(content);
    } else if (content) {
      const packed = gzipSync(content, { level: 9 });
      response.writeHead(200, { "content-type": type, "content-encoding": "gzip", "content-length": packed.length }).end(packed);
    } else {
      const missing = await readFile(join(files, "404.html")).catch(() => "");
      response.writeHead(404, { "content-type": types[".html"] }).end(missing);
    }
  });
  await new Promise((resolve) => server.listen(0, "127.0.0.1", resolve));
  return { address: `http://127.0.0.1:${server.address().port}${place}`, asked, stop: () => server.close() };
};

/** The page alone, or with the website around it, which has its font. */
export const servePage = async () => {
  if (!SITE) return serve(folder);
  const server = await serve(SITE, "/");
  return { ...server, address: `${server.address}playground/` };
};

const programs = { chrome: process.env.CHROME ?? "/usr/bin/google-chrome", firefox: process.env.FIREFOX ?? "/usr/bin/firefox" };

export const launch = async (more = [], name = "chrome") => {
  const profile = await mkdtemp(join(process.env.PROFILES ?? tmpdir(), "playground-"));
  const browser = await puppeteer.launch({
    browser: name,
    executablePath: programs[name],
    headless: true,
    userDataDir: profile,
    args: ["--no-first-run", "--disable-background-networking", "--disable-component-update", ...more],
  });
  const stop = async () => {
    await browser.close();
    await rm(profile, { recursive: true, force: true, maxRetries: 5 });
  };
  return { browser, stop };
};

/** Opens the page and waits until it has split the first file. */
export const open = async (browser, address, { scheme = "light", width = 1280, height = 900, isPhone = false } = {}) => {
  const tab = await browser.newPage();
  tab.mistakes = [];
  tab.asked = [];
  tab.on("request", (request) => tab.asked.push(request.url()));
  tab.on("pageerror", (error) => tab.mistakes.push(String(error)));
  tab.on("console", (message) => message.type() === "error" && tab.mistakes.push(message.text()));
  await tab.setViewport({ width, height, isMobile: isPhone, hasTouch: isPhone, deviceScaleFactor: isPhone ? 2 : 1 });
  // puppeteer cannot do this in Firefox
  if (scheme) await tab.emulateMediaFeatures([{ name: "prefers-color-scheme", value: scheme }]);
  await tab.goto(address);
  await tab.waitForSelector("#part .is-key", { timeout: 20_000 });
  return tab;
};
