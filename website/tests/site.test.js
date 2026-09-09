// The built site: what search engines read, and how it behaves in a browser.
import assert from "node:assert/strict";
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { join } from "node:path";
import { after, before, describe, test } from "node:test";
import { fileURLToPath } from "node:url";
import { axe, launch, serve } from "../../playground/tests/browser.js";

const folder = process.env.SITE ?? fileURLToPath(new URL("../dist", import.meta.url));
const read = (name) => readFileSync(join(folder, name), "utf8");
const inProject = (name) => readFileSync(new URL(`../../${name}`, import.meta.url), "utf8");
const first = (text, pattern) => text.match(pattern)?.[1].replaceAll("&quot;", '"').replaceAll("&#39;", "'").replaceAll("&amp;", "&");
const canonicalOf = (text) => first(text, /<link rel="canonical" href="([^"]+)"/);

const { homepage } = JSON.parse(inProject("website/package.json"));
const site = canonicalOf(read("index.html"));
const { origin, pathname: base } = new URL(site);
const pages = readdirSync(folder, { recursive: true })
  .filter((name) => name.endsWith(".html") && name !== "404.html")
  .map((name) => ({ path: name.replace(/index\.html$/, ""), text: read(name) }));
const wcag = ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa"];
const docs = pages.filter(({ path }) => path.startsWith("docs/"));

describe("for search engines", () => {
  test("each page has its own title, description and address", () => {
    assert.equal(site, process.env.ADDRESS ?? homepage);
    assert.ok(pages.length > 30, `${pages.length} pages`);
    for (const pattern of [/<title>([^<]+)<\/title>/, /<meta name="description" content="([^"]+)"/]) {
      const found = pages.map(({ path, text }) => first(text, pattern) ?? assert.fail(`${path} has no ${pattern}`));
      assert.deepEqual(found.filter((value, index) => found.indexOf(value) !== index), []);
      assert.deepEqual(found.filter((value) => value.length > 165), []);
    }
    for (const { path, text } of pages) assert.equal(canonicalOf(text), site + path);
  });

  test("the list of all addresses is complete, and robots.txt names it", () => {
    const listed = [...read("sitemap-0.xml").matchAll(/<loc>([^<]+)<\/loc>/g)].map(([, address]) => address);
    assert.deepEqual(listed.sort(), pages.map(({ path }) => site + path).sort());
    assert.ok(read("robots.txt").endsWith(`User-agent: *\nAllow: /\n\nSitemap: ${site}sitemap-index.xml\n`));
  });

  test("the search engines take the pages, and not their Markdown copies", () => {
    assert.match(read("robots.txt"), /^User-agent: Googlebot\nUser-agent: Bingbot\nDisallow: \/\*\.md\$\n\n/);
  });

  test("the facts about the program are the ones of Cargo.toml", () => {
    const facts = JSON.parse(first(read("index.html"), /<script type="application\/ld\+json">(.+?)<\/script>/));
    const version = first(inProject("Cargo.toml"), /^version = "(.+)"$/m);
    assert.deepEqual([facts["@type"], facts.name, facts.url, facts.softwareVersion], ["SoftwareApplication", "confq", site, version]);
  });

  test("a link to any page has a preview with the picture in the usual size", () => {
    const names = (text) => [...text.matchAll(/<meta (?:property|name)="((?:og|twitter):[^"]+)"/g)].map(([, name]) => name).sort();
    for (const { path, text } of pages) {
      assert.equal(first(text, /<meta property="og:image" content="([^"]+)"/), `${site}preview.png`, path);
      assert.equal(first(text, /<meta property="og:url" content="([^"]+)"/), site + path);
      assert.deepEqual(names(text), names(read("index.html")), path);
    }
    const picture = readFileSync(join(folder, "preview.png"));
    assert.deepEqual([picture.readUInt32BE(16), picture.readUInt32BE(20)], [1200, 630]);
  });

  test("install.sh is the file of the repository", () => {
    assert.equal(read("install.sh"), inProject("install.sh"));
  });

  test("the start page, the README and the docs install confq with the same lines", () => {
    const lines = [`curl -fsSL ${homepage}install.sh | sh`, "npm install --global @confq/cli", "cargo install --locked confq"];
    for (const page of [read("index.html"), inProject("README.md"), inProject("docs/installation.md")]) {
      const text = page.replaceAll("\\|", "|").replace(/<\/?span[^>]*>/g, "");
      assert.deepEqual(lines.filter((line) => !text.includes(line)), []);
      for (const [address] of text.matchAll(/https:[^ ]*install\.sh(?= \|)/g)) assert.equal(address, `${homepage}install.sh`);
    }
  });

  test("each page of the docs is there as Markdown, and llms.txt lists it", () => {
    const list = read("llms.txt");
    for (const { path, text } of docs) {
      const name = path.replace(/\/$/, ".md");
      assert.ok(text.includes(`<link rel="alternate" type="text/markdown" href="${site}${name}"`), path);
      const markdown = read(name);
      assert.match(markdown, /^# .+\n\n/);
      assert.ok(!markdown.includes("<!--"), name);
      const outside = markdown.replace(/^```[\s\S]*?^```$/gm, "").replace(/`[^`\n]*`/g, "");
      assert.deepEqual([...outside.matchAll(/\]\((?!https:\/\/)[^)]*\)/g)].map(([link]) => link), [], name);
      for (const [, address] of outside.matchAll(/\]\(([^)#]+)/g)) {
        if (address.startsWith(site)) assert.ok(existsSync(join(folder, address.slice(site.length))), `${name}: ${address}`);
      }
      if (name !== "docs.md") assert.ok(list.includes(`](${site}${name}): `), name);
    }
  });
});

/** The largest difference of a colour between two pictures of the same size, from 0 to 255. */
const difference = (tab, ...pictures) =>
  tab.evaluate(async (pictures) => {
    const [one, two] = await Promise.all(
      pictures.map(async (picture) => {
        const image = new Image();
        image.src = `data:image/png;base64,${picture}`;
        await image.decode();
        const canvas = new OffscreenCanvas(image.width, image.height).getContext("2d");
        canvas.drawImage(image, 0, 0);
        return canvas.getImageData(0, 0, image.width, image.height).data;
      }),
    );
    return one.reduce((most, value, place) => Math.max(most, Math.abs(value - two[place])), 0);
  }, pictures);

/** The words in code that are not on one line. */
const cutWords = (tab, selector, pattern) =>
  tab.evaluate(
    (selector, pattern, options) => {
      const range = document.createRange();
      const top = ([node, place]) => {
        range.setStart(node, place);
        range.setEnd(node, place + 1);
        return range.getBoundingClientRect().top;
      };
      return [...document.querySelectorAll(selector)].flatMap((part) => {
        const letters = [];
        const walker = document.createTreeWalker(part, NodeFilter.SHOW_TEXT);
        for (let node; (node = walker.nextNode()); ) letters.push(...[...node.data].map((_, place) => [node, place]));
        const words = [...part.textContent.matchAll(new RegExp(pattern, options))];
        return words.filter(({ index, 0: text }) => top(letters[index + text.length - 1]) > top(letters[index]) + 5).map(([text]) => text);
      });
    },
    selector,
    pattern.source,
    pattern.flags,
  );

describe("in a browser", { concurrency: Number(process.env.BROWSERS ?? 4) }, () => {
  let server, browser, stop;
  before(async () => {
    server = await serve(folder, base);
    ({ browser, stop } = await launch());
  });
  after(async () => {
    await stop();
    server.stop();
  });

  const open = async (path, { scheme = "light", width = 1300, height = 900, isPhone = false, motion = "no-preference", waitUntil = "networkidle0" } = {}) => {
    // each one has its own storage and its own clipboard rights
    const context = await browser.createBrowserContext();
    const tab = await context.newPage();
    tab.mistakes = [];
    tab.asked = [];
    tab.on("request", (request) => tab.asked.push(request.url()));
    tab.on("pageerror", (error) => tab.mistakes.push(String(error)));
    tab.on("console", (message) => message.type() === "error" && tab.mistakes.push(message.text()));
    await tab.setViewport({ width, height, isMobile: isPhone, hasTouch: isPhone });
    await tab.emulateMediaFeatures([
      { name: "prefers-color-scheme", value: scheme },
      { name: "prefers-reduced-motion", value: motion },
    ]);
    await tab.goto(server.address + path, { waitUntil });
    return tab;
  };
  const isPlaying = (tab) => tab.$eval(".recording video", (video) => !video.paused);
  const label = (tab) => tab.$eval(".recording button", (button) => button.textContent);

  test("the recording plays and stops with the button", async () => {
    const tab = await open("");
    const show = () => tab.$eval(".recording", (part) => part.scrollIntoView());
    await show();
    await tab.waitForFunction(() => document.querySelector(".recording video").currentTime > 0, { polling: 100 });
    assert.equal(await label(tab), "Pause");
    await tab.click(".recording button");
    assert.deepEqual([await isPlaying(tab), await label(tab)], [false, "Play"]);
    await tab.evaluate(() => scrollTo(0, 0));
    await show();
    await new Promise((resolve) => setTimeout(resolve, 300));
    assert.equal(await isPlaying(tab), false);
    assert.deepEqual(tab.mistakes, []);
  });

  test("the recording waits for people who want less motion", async () => {
    const tab = await open("", { motion: "reduce" });
    await tab.$eval(".recording", (part) => part.scrollIntoView());
    await new Promise((resolve) => setTimeout(resolve, 500));
    assert.deepEqual([await isPlaying(tab), await label(tab)], [false, "Play"]);
    assert.ok(!tab.asked.some((address) => address.endsWith(".mp4")));
    await tab.click(".recording button");
    await tab.waitForFunction(() => document.querySelector(".recording video").currentTime > 0, { polling: 100 });
  });

  test("the start page has the real playground, which comes when it is seen and follows the choice of colours", async () => {
    const tab = await open("", { height: 400 });
    assert.ok(!tab.asked.some((address) => address.endsWith(".wasm")));
    await tab.$eval(".live", (part) => part.scrollIntoView());
    const inside = await (await tab.waitForSelector(".live iframe[data-is-loaded]")).contentFrame();
    await inside.waitForSelector("#part .is-key");
    assert.equal(await inside.$eval("header", (header) => header.checkVisibility()), false);
    await inside.focus("#part textarea");
    await tab.keyboard.type("# mine\n");
    await inside.waitForFunction(() => document.querySelector("#whole textarea").value.includes("# mine"));
    await tab.select("starlight-theme-select select", "dark");
    await inside.waitForFunction(() => document.documentElement.dataset.theme === "dark");
    await Promise.all([tab.waitForNavigation(), inside.$eval("#command a", (link) => link.click())]);
    assert.equal(tab.url(), `${server.address}docs/installation/`);
    assert.deepEqual(tab.mistakes, []);
  });

  test("a file that was opened in the playground is still there after a visit to the start page", async () => {
    const tab = await open("");
    const link = '.live a[href$="playground/"]';
    const names = () => tab.$$eval("#file option", (options) => options.map((option) => option.textContent));
    await tab.$eval(".live", (part) => part.scrollIntoView());
    await (await (await tab.waitForSelector(".live iframe[data-is-loaded]")).contentFrame()).waitForSelector("#part .is-key");
    await Promise.all([tab.waitForNavigation(), tab.click(link)]);
    await tab.waitForSelector("#part .is-key");
    await tab.evaluate(() => {
      const dataTransfer = new DataTransfer();
      dataTransfer.items.add(new File(["a: 1\nb: 2\n"], "mine.yml"));
      document.querySelector("#whole textarea").dispatchEvent(new DragEvent("drop", { dataTransfer, bubbles: true, cancelable: true }));
    });
    await tab.waitForFunction(() => document.querySelector("#whole textarea").value.startsWith("a: 1"));
    await tab.goBack();
    await tab.click(link);
    let found = [];
    for (const end = Date.now() + 10_000; !found.length && Date.now() < end; await new Promise((resolve) => setTimeout(resolve, 100))) {
      found = await names().catch(() => []);
    }
    assert.ok(found.includes("mine.yml"), found.join(", "));
  });

  test("on the narrowest phones no name covers the text of the file at the top", async () => {
    for (const width of [320, 360, 390]) {
      const tab = await open("", { width, height: 700, isPhone: true });
      const outside = await tab.$$eval(".top .part", (parts) =>
        parts.flatMap((part) => {
          const range = document.createRange();
          const name = part.querySelector(".name").getBoundingClientRect();
          return [...part.querySelectorAll(".line")].filter((line) => {
            range.selectNodeContents(line);
            const { right, top, bottom } = range.getBoundingClientRect();
            return right > part.getBoundingClientRect().right || (right > name.left && top < name.bottom && bottom > name.top);
          }).map((line) => line.textContent);
        }),
      );
      assert.deepEqual(outside, [], `${width} pixels`);
    }
  });

  test("a phone does not load the playground on the start page", async () => {
    const tab = await open("", { width: 390, height: 800, isPhone: true });
    await tab.$eval(".live", (part) => part.scrollIntoView());
    await tab.waitForNetworkIdle();
    assert.ok(!tab.asked.some((address) => address.includes("/playground/page.js")));
  });

  test("the copy buttons take the command, without the $ and the output", async () => {
    const tab = await open("");
    await tab.browserContext().overridePermissions(server.address, ["clipboard-read", "clipboard-sanitized-write"]);
    const copied = async (selector) => {
      await tab.hover(selector);
      await tab.click(`${selector} .copy button`);
      return tab.evaluate(() => navigator.clipboard.readText());
    };
    assert.match(await copied(".install .frame"), /^curl .*install\.sh \| sh$/);
    assert.equal(
      await copied(".job:has(#change) .frame"),
      "confq set compose.yml services.web.image nginx:1.29\ngrep nginx compose.yml",
    );
  });

  test("the search keeps every letter, also right after the page has come", async () => {
    const tab = await open("docs/", { waitUntil: "domcontentloaded" });
    await tab.keyboard.down("Control");
    await tab.keyboard.press("k");
    await tab.keyboard.up("Control");
    await tab.waitForSelector("#starlight__search input:focus");
    await tab.keyboard.type("helm");
    const text = () => tab.$eval("#starlight__search input", (field) => field.value);
    assert.equal(await text(), "helm");
    await tab.click(".pagefind-ui__search-clear");
    assert.equal(await text(), "");
    await tab.keyboard.type("diff");
    assert.equal(await text(), "diff");
  });

  test("the search finds a page, and nothing comes from another server", async () => {
    const tab = await open("docs/");
    await tab.click("button[data-open-modal]");
    await tab.waitForSelector("#starlight__search input", { visible: true });
    await tab.type("#starlight__search input", "kubernetes");
    await tab.waitForSelector(".pagefind-ui__result-link", { visible: true });
    await tab.evaluate(await axe());
    const { violations } = await tab.evaluate((values) => axe.run("dialog[open]", { runOnly: { type: "tag", values } }), wcag);
    assert.deepEqual(violations.map(({ id, nodes }) => `${id}: ${nodes[0].html}`), []);
    // the list is drawn again after each letter
    await Promise.all([tab.waitForNavigation(), tab.click(".pagefind-ui__result-link")]);
    assert.match(tab.url(), /\/docs\/(documents|image-versions|commands\/split)\//);
    assert.deepEqual(tab.asked.filter((address) => !address.startsWith(server.address) && !address.startsWith("data:")), []);
    assert.deepEqual(await tab.browserContext().cookies(), []);
    assert.deepEqual(tab.mistakes, []);
  });

  test("the search finds the page for the words that people type", async () => {
    const tab = await open("docs/");
    const best = (words) =>
      tab.evaluate(async (from, words) => {
        const { search } = await import(from);
        const { results } = await search(words);
        return Promise.all(results.slice(0, 3).map(async ({ data }) => (await data()).url));
      }, `${base}pagefind/pagefind.js`, words);
    for (const [words, page] of [
      ["comments", "changing-values"],
      ["blank lines", "changing-values"],
      ["replace value", "changing-values"],
      ["split docker compose", "way-back"],
      ["split kubernetes", "documents"],
      ["norway", "surprising-values"],
      ["indentation", "problems"],
      ["image tag", "image-versions"],
      ["homebrew", "installation"],
      ["yq", "comparison"],
      ["anchor", "way-back"],
      ["string", "surprising-values"],
      ["unexpected end of stream", "problems"],
      ["command not found", "installation"],
    ]) {
      const found = await best(words);
      assert.ok(found.includes(`${base}docs/${page}/`), `${words}: ${found.join(", ")}`);
    }
  });

  test("each page has the menu on phones, and only the docs have it on wide screens", async () => {
    for (const path of ["", "nothing/here/", "docs/view/"]) {
      const phone = await open(path, { width: 390, height: 844, isPhone: true, motion: "reduce" });
      await phone.click(".sl-menu-button");
      const link = await phone.waitForSelector(`nav.sidebar a[href="${base}docs/log/"]`, { visible: true });
      await phone.evaluate(await axe());
      const { violations } = await phone.evaluate((values) => axe.run("nav.sidebar", { runOnly: { type: "tag", values } }), wcag);
      assert.deepEqual(violations.map(({ id, nodes }) => `${id}: ${nodes[0].html}`), []);
      await Promise.all([phone.waitForNavigation(), link.click()]);
      assert.match(phone.url(), /\/docs\/log\/$/);

      const wide = await open(path, { motion: "reduce" });
      const [menu, text] = await wide.$$eval("nav.sidebar, .main-frame", (all) => all.map((part) => [part.checkVisibility(), parseFloat(getComputedStyle(part).paddingInlineStart)]));
      assert.deepEqual([menu[0], text[1] > 0], path.startsWith("docs/") ? [true, true] : [false, false], path);
    }
  });

  test("the way back does not bring the open menu", async () => {
    const tab = await open("docs/view/", { width: 390, height: 844, isPhone: true });
    await tab.evaluate(() => (window.isKept = true));
    await tab.click(".sl-menu-button");
    await Promise.all([tab.waitForNavigation(), tab.click(`nav.sidebar a[href="${base}docs/log/"]`)]);
    await tab.goBack();
    await tab.waitForFunction(() => !document.querySelector(".main-frame").inert);
    assert.deepEqual(await tab.evaluate(() => [isKept, document.querySelectorAll(":popover-open").length]), [true, 0]);
    await tab.click(".sl-menu-button");
    await tab.waitForFunction(() => document.querySelector(":popover-open") && document.querySelector(".main-frame").inert);
    assert.deepEqual(tab.mistakes, []);
  });

  test("the page can be used after a search from the open menu", async () => {
    const tab = await open("docs/view/", { width: 390, height: 844, isPhone: true });
    await tab.click(".sl-menu-button");
    await tab.click("button[data-open-modal]");
    await tab.waitForSelector("#starlight__search input:focus");
    // Safari leaves it like this
    await tab.$eval(".main-frame", (page) => (page.inert = true));
    await tab.click("button[data-close-modal]");
    await tab.waitForFunction(() => !document.querySelector(".main-frame").inert);
  });

  test("a browser that cannot open the menu shows neither the menu nor its button", async () => {
    const tab = await open("docs/view/", { width: 390, height: 844, isPhone: true });
    await tab.evaluateOnNewDocument(() => ["popover", "hidePopover"].forEach((name) => delete HTMLElement.prototype[name]));
    await tab.setRequestInterception(true);
    tab.on("request", async (request) => {
      if (!["document", "stylesheet"].includes(request.resourceType())) return request.continue();
      const answer = await fetch(request.url());
      const body = (await answer.text()).replaceAll(":popover-open", ":unknown").replace("<sl-sidebar-pane popover", "<sl-sidebar-pane");
      await request.respond({ contentType: answer.headers.get("content-type"), body });
    });
    const shown = () => tab.$$eval(".sidebar-pane, .sl-menu-button", (all) => all.map((part) => part.checkVisibility()));
    await tab.reload();
    assert.deepEqual(await shown(), [false, false]);
    await tab.setViewport({ width: 1300, height: 900 });
    await tab.reload();
    assert.deepEqual(await shown(), [false, true]);
    assert.deepEqual(tab.mistakes, []);
  });

  test("the copy buttons have the same picture on phones, with and without a title", async () => {
    const tab = await open("docs/first-steps/", { width: 390, height: 844, isPhone: true });
    const sizes = await tab.$$eval(".copy button", (all) => all.map((button) => ["width", "height"].map((side) => Math.floor(parseFloat(getComputedStyle(button, "::after")[side])))));
    assert.ok(sizes.length > 5);
    assert.deepEqual(sizes.filter(([width, height]) => width !== 16 || height !== 16), []);
  });

  test("a short command in the text stays on one line", async () => {
    for (const path of ["docs/way-back/", "docs/problems/"]) {
      const tab = await open(path, { width: 390, height: 844, isPhone: true });
      const lines = await tab.$$eval(".sl-markdown-content p .short", (all) => all.map((code) => code.getClientRects().length));
      assert.ok(lines.length > 10, `${lines.length} commands`);
      assert.ok(lines.every((count) => count === 1), `${path}: ${lines.join(" ")}`);
    }
  });

  test("on phones no flag and no word in a table is cut, and only a table with many columns scrolls", async () => {
    const tab = await open("docs/", { width: 360, height: 780, isPhone: true });
    const found = [];
    for (const { path } of docs) {
      await tab.goto(server.address + path, { waitUntil: "load" });
      const flags = await cutWords(tab, ".ec-line, :not(pre) > code", /(?<!\S)--?[a-z][\w-]*/g);
      const inTables = await cutWords(tab, "td code", /\w+/g);
      const wide = await tab.$$eval("table", (all) => all.filter((table) => table.tabIndex < 0 && table.scrollWidth > table.clientWidth).map((table) => table.textContent.slice(0, 40)));
      found.push(...[...flags, ...inTables, ...wide].map((text) => `${path}: ${text}`));
    }
    assert.deepEqual(found, []);
  });

  test("on a small phone no line of code makes a page or a block wider", async () => {
    const tab = await open("", { width: 320, height: 568, isPhone: true });
    const found = [];
    for (const path of ["", ...docs.map(({ path }) => path)]) {
      await tab.goto(server.address + path, { waitUntil: "load" });
      found.push(...(await tab.$$eval("html, pre", (all) => all.filter((part) => part.scrollWidth > part.clientWidth).map((part) => part.tagName))).map((name) => `${path}: ${name}`));
    }
    assert.deepEqual(found, []);
  });

  test("the columns of confq log can be read on a normal screen", async () => {
    for (const path of ["docs/log/", "docs/commands/log/"]) {
      const tab = await open(path);
      const heights = await tab.$$eval('[data-language="console"], [data-language="text"]', (blocks) => blocks.flatMap((block) => [...block.querySelectorAll(".ec-line")].map((line) => line.offsetHeight)));
      assert.ok(heights.length > 10 && heights.every((height) => height === Math.min(...heights)), `${path}: ${heights.join(" ")}`);
    }
  });

  test("a wrong address leads to a page with a way out", async () => {
    const tab = await open("nothing/here/");
    const links = await tab.$$eval("main a", (all) => all.map((link) => link.pathname));
    assert.deepEqual(links, [`${base}docs/`, base]);
  });

  test("the playground works below the site and leads back", async () => {
    const tab = await open("playground/");
    await tab.waitForSelector("#part .is-key");
    const links = await tab.$$eval("header a, #command a", (all) => all.map((link) => link.href));
    assert.deepEqual(links, [server.address, `${server.address}docs/`, `${server.address}playground/`, "https://github.com/mekkyz/confq", `${server.address}docs/installation/`]);
    await Promise.all([tab.waitForNavigation(), tab.click("header a")]);
    assert.equal(tab.url(), server.address);
    assert.deepEqual(tab.mistakes, []);
  });

  test("the choice of light or dark in the playground counts for the whole site", async () => {
    const tab = await open("playground/");
    const theme = () => tab.evaluate(() => [document.documentElement.dataset.theme, getComputedStyle(document.body).backgroundColor]);
    await tab.select("header select", "dark");
    assert.deepEqual(await theme(), ["dark", "rgb(29, 31, 33)"]);
    await tab.goto(`${server.address}docs/`);
    assert.equal((await theme())[0], "dark");
    await tab.select("starlight-theme-select select", "light");
    await tab.goto(`${server.address}playground/`);
    assert.deepEqual(await theme(), ["light", "rgb(255, 255, 255)"]);
    await tab.select("header select", "auto");
    assert.deepEqual(await theme(), [null, "rgb(255, 255, 255)"]);
  });

  test("the way back does not bring the old colours", async () => {
    for (const path of ["docs/", "playground/"]) {
      const tab = await open(path);
      const theme = () => tab.evaluate(() => [document.documentElement.dataset.theme, document.querySelector("header select").value, isKept]);
      await tab.evaluate(() => (window.isKept = true));
      await tab.select("starlight-theme-select select", "dark");
      await tab.goto(`${server.address}docs/view/`);
      await tab.select("starlight-theme-select select", "light");
      await tab.goBack();
      assert.deepEqual(await theme(), ["light", "light", true], path);
    }
  });

  test("the header of the playground looks like the one of the docs", async () => {
    for (const [scheme, stored] of [["light", ""], ["light", "dark"]]) {
      const pictures = [];
      for (const path of ["docs/", "playground/"]) {
        const tab = await open(path, { scheme });
        await tab.evaluate((stored) => localStorage.setItem("starlight-theme", stored), stored);
        await tab.reload({ waitUntil: "networkidle0" });
        // the search between the name and the links is only in the docs
        for (const clip of [{ x: 0, y: 0, width: 120, height: 64 }, { x: 900, y: 0, width: 400, height: 64 }]) pictures.push(await tab.screenshot({ clip, encoding: "base64" }));
        await tab.browserContext().close();
      }
      const tab = await open("404.html");
      for (const side of [0, 1]) assert.ok((await difference(tab, pictures[side], pictures[side + 2])) < 40, `${scheme} ${stored}, ${side ? "right" : "left"}`);
      await tab.browserContext().close();
    }
  });

  for (const scheme of ["light", "dark"]) {
    for (const isPhone of [false, true]) {
      const size = isPhone ? { width: 390, height: 844, isPhone } : {};
      test(`axe finds nothing on any page, ${scheme}, ${isPhone ? "phone" : "desktop"}`, async () => {
        const found = [];
        const source = await axe();
        for (const { path } of [...pages.filter(({ path }) => path !== "playground/"), { path: "404.html" }]) {
          const tab = await open(path, { scheme, motion: "reduce", waitUntil: "load", ...size });
          await tab.evaluate(source);
          const { violations, passes } = await tab.evaluate((values) => axe.run(document, { runOnly: { type: "tag", values } }), [...wcag, "best-practice"]);
          found.push(...violations.map(({ id, nodes }) => `${path}: ${id}, ${nodes.length}: ${nodes[0].html.slice(0, 200)}`));
          assert.ok(passes.length > 20);
          const wide = await tab.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
          if (wide) found.push(`${path} is ${wide} pixels too wide`);
          await tab.browserContext().close();
        }
        assert.equal(found.join("\n"), "");
      });
    }
  }
});

describe("in Firefox", () => {
  let server, browser;
  before(async () => {
    server = await serve(folder, base);
    const puppeteer = createRequire(new URL("../../playground/package.json", import.meta.url))("puppeteer-core");
    browser = await puppeteer.launch({ browser: "firefox", executablePath: process.env.FIREFOX ?? "/usr/bin/firefox", headless: true });
  });
  after(async () => {
    await browser?.close();
    server.stop();
  });
  const open = async (path, width) => {
    const tab = await browser.newPage();
    await tab.setViewport({ width, height: 844 });
    await tab.goto(server.address + path, { waitUntil: "load" });
    return tab;
  };

  test("the page can be used after the window became wide with the menu open", async () => {
    const tab = await open("docs/view/", 390);
    await tab.click(".sl-menu-button");
    await tab.waitForFunction(() => document.querySelector(".main-frame").inert);
    await tab.setViewport({ width: 900, height: 844 });
    await tab.waitForFunction(() => innerWidth === 900 && !document.querySelector(".main-frame[inert], .sl-skip-link[inert]"));
  });

  test("on a small phone no path is cut after a slash", async () => {
    for (const path of ["", "docs/installation/", "docs/first-steps/", "docs/image-versions/"]) {
      const tab = await open(path, 320);
      assert.deepEqual(await cutWords(tab, ".ec-line, :is(p, li) code", /(?<!\S)(?=\S*\/)\S{1,30}(?!\S)/g), [], path);
    }
  });
});
