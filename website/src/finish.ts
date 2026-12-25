// The last steps of a build: the playground is copied into the site, and every link is followed.
import { appendFileSync, cpSync, existsSync, readdirSync, readFileSync, writeFileSync } from "node:fs";
import { join } from "node:path";
import { fileURLToPath } from "node:url";
import type { AstroIntegration } from "astro";
import { found } from "./found.ts";

/** Without the search, and without scripts and styles in the text, which the playground forbids. */
const headerOf = (page: string) => {
  const header = found(page, /<header[\s\S]*?<\/header>/);
  const rest = header.split(/<site-search[\s\S]*?<\/site-search>|<script[\s\S]*?<\/script[^>]*>/i).join("");
  return rest.replace(/ (?:style|data-astro-cid-\w+)(?:="[^"]*")?/g, "");
};

const addPlayground = (from: string, folder: string, address: URL, anotherPage: string) => {
  if (!existsSync(join(from, "confq.wasm"))) throw new Error("the playground is missing, run playground/build.sh first");
  cpSync(from, folder, { recursive: true });
  const page = join(folder, "index.html");
  const text = readFileSync(page, "utf8");
  const title = found(text, /<title>(.*)<\/title>/);
  const description = found(text, /<meta name="description" content="(.*)">/);
  const sameEverywhere = anotherPage.match(/<meta (?:property="og:(?:image|locale|site_name)|name="twitter:card")[^>]*>/g) ?? [];
  const lines = [
    '<link rel="preload" href="../fonts/source-sans-3.woff2" as="font" type="font/woff2" crossorigin="anonymous">',
    `<link rel="canonical" href="${new URL("playground/", address).href}">`,
    `<meta property="og:title" content="${title}">`,
    `<meta property="og:description" content="${description}">`,
    `<meta property="og:url" content="${new URL("playground/", address).href}">`,
    '<meta property="og:type" content="website">',
    ...sameEverywhere,
  ];
  writeFileSync(page, text.replace("</head>", `${lines.join("\n")}\n</head>`).replace(/<header>.*<\/header>/, () => headerOf(anotherPage)));
  const font = found(readFileSync(new URL("site.css", import.meta.url), "utf8"), /@font-face {[^}]*}/);
  appendFileSync(join(folder, "page.css"), font.replace("/fonts/", "../fonts/"));
};

/** Links of the built pages that lead nowhere, each with its page. */
export const deadLinks = (folder: string, address: URL) => {
  const pages = new Map<string, string>();
  for (const name of readdirSync(folder, { recursive: true, encoding: "utf8" })) {
    if (name.endsWith(".html")) pages.set(name, readFileSync(join(folder, name), "utf8"));
  }
  const places = new Map([...pages].map(([name, text]) => [name, new Set([...text.matchAll(/\sid="([^"]+)"/g)].map(([, id]) => id))]));
  const isDead = (target: URL) => {
    if (target.origin !== address.origin) return false;
    if (!target.pathname.startsWith(address.pathname)) return true;
    const path = decodeURIComponent(target.pathname.slice(address.pathname.length));
    const name = path === "" || path.endsWith("/") ? `${path}index.html` : path;
    if (!existsSync(join(folder, name))) return true;
    return target.hash !== "" && places.get(name)?.has(decodeURIComponent(target.hash.slice(1))) === false;
  };
  const dead = [];
  for (const [name, text] of pages) {
    const here = new URL(name.replace(/index\.html$/, ""), address);
    for (const [, link = ""] of text.matchAll(/\s(?:href|src|poster)="([^"]*)"/g)) {
      const target = new URL(link.replaceAll("&amp;", "&"), here);
      if (isDead(target)) dead.push(`${name}: ${link}`);
    }
  }
  return dead;
};

export const finish = (address: URL): AstroIntegration => ({
  name: "finish",
  hooks: {
    "astro:build:done": ({ dir, logger }) => {
      const folder = fileURLToPath(dir);
      const playground = process.env.PLAYGROUND ?? fileURLToPath(new URL("../../playground/dist", import.meta.url));
      addPlayground(playground, join(folder, "playground"), address, readFileSync(join(folder, "404.html"), "utf8"));
      const dead = deadLinks(folder, address);
      if (dead.length) throw new Error(`these links lead nowhere:\n${dead.join("\n")}`);
      logger.info("every link leads to a page");
    },
  },
});
