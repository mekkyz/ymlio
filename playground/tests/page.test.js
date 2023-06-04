// The built page in a browser. Each test starts its own, because a browser has only one keyboard.
import assert from "node:assert/strict";
import { createServer } from "node:http";
import { after, describe, test } from "node:test";
import { axe, launch, open, serve } from "./browser.js";

const server = await serve();
after(() => server.stop());

const page = (name, work, options) =>
  test(name, async () => {
    const { browser, stop } = await launch();
    try {
      const tab = await open(browser, server.address, options);
      await work(tab, browser);
      assert.deepEqual(tab.mistakes.filter((mistake) => !options?.expected?.test(mistake)), []);
    } finally {
      await stop();
    }
  });

const text = (tab, selector) => tab.$eval(selector, (found) => found.textContent.replace(/\s+/g, " ").trim());
const value = (tab, editor) => tab.$eval(`#${editor} textarea`, (field) => field.value);
const until = (tab, selector, words) =>
  tab.waitForFunction((selector, words) => document.querySelector(selector)?.textContent.replace(/\s+/g, " ").includes(words), {}, selector, words);
const untilExactly = (tab, selector, words) =>
  tab.waitForFunction((selector, words) => document.querySelector(selector).textContent.replace(/\s+/g, " ").trim() === words, {}, selector, words);
/** The page answers after every letter, so only the finished text tells that the last one is read. */
const untilValue = (tab, editor, expected) =>
  tab
    .waitForFunction((selector, expected) => document.querySelector(selector).value === expected, {}, `#${editor} textarea`, expected)
    .catch(async () => assert.equal(await value(tab, editor), expected));
const names = (tab) => tab.$$eval("#names [role=tab]", (tabs) => tabs.map((one) => one.textContent));
/** While somebody types, the page shows half a name for a moment. */
const untilNames = (tab, expected) =>
  tab.waitForFunction(
    (expected) => JSON.stringify([...document.querySelectorAll("#names [role=tab]")].map((one) => one.textContent)) === expected,
    {},
    JSON.stringify(expected),
  );

const mark = (tab, editor, piece) =>
  tab.$eval(
    `#${editor} textarea`,
    (field, piece) => {
      const at = field.value.indexOf(piece);
      field.focus();
      field.setSelectionRange(at, at + piece.length);
    },
    piece,
  );
const type = async (tab, editor, piece, words) => {
  await mark(tab, editor, piece);
  await tab.keyboard.type(words);
};
/** The milliseconds that the page computes for this. Waiting for a busy computer does not count. */
const workOf = async (tab, work, ...given) => {
  const session = await tab.createCDPSession();
  await session.send("Performance.enable", { timeDomain: "threadTicks" });
  const now = async () => {
    const { metrics } = await session.send("Performance.getMetrics");
    return metrics.find(({ name }) => name === "TaskDuration").value * 1000;
  };
  const start = await now();
  await tab.evaluate(work, ...given);
  return (await now()) - start;
};
const drop = (tab, files) =>
  tab.evaluate((files) => {
    const dataTransfer = new DataTransfer();
    for (const [name, bytes] of files) dataTransfer.items.add(new File([new Uint8Array(bytes)], name));
    document.querySelector("#whole textarea").dispatchEvent(new DragEvent("drop", { dataTransfer, bubbles: true, cancelable: true }));
  }, files.map(([name, content]) => [name, [...Buffer.from(content)]]));

describe("playground", { concurrency: Number(process.env.BROWSERS ?? 4) }, () => {
  page("a changed part comes back into the file, and only this change", async (tab) => {
    assert.deepEqual(await names(tab), ["web.yml", "api.yml", "db.yml"]);
    const before = await value(tab, "whole");
    const once = before.replace("1.27", "1.29");
    await type(tab, "part", "1.27", "1.29");
    await untilValue(tab, "whole", once);
    assert.equal(await text(tab, "#summary"), "1 line changed, 43 stay exactly as they are.");
    assert.equal(await text(tab, "#whole .line.changed"), "image: nginx:1.29 # keep in step with staging");
    assert.deepEqual(await names(tab), ["web.yml changed", "api.yml", "db.yml"]);
    assert.match(await text(tab, "#changes"), /10- image: nginx:1\.27 .*10\+ image: nginx:1\.29 /);
    await until(tab, "#status", "compose.yml: 1 line changed");
    // a second part, and then the way back with the keys for undo
    await tab.click("#name-2");
    await type(tab, "part", "17", "18");
    await untilValue(tab, "whole", once.replace("postgres:17", "postgres:18"));
    assert.match(await text(tab, "#summary"), /^2 lines changed, /);
    for (let i = 0; i < 4; i++) {
      await tab.keyboard.down("Control");
      await tab.keyboard.press("z");
      await tab.keyboard.up("Control");
    }
    await untilValue(tab, "whole", once);
    assert.match(await text(tab, "#summary"), /^1 line changed, /);
  });

  page("typing in the file changes the parts", async (tab) => {
    await type(tab, "whole", "  db:", "  cache:\n    image: redis:8\n\n  db:");
    await untilNames(tab, ["web.yml", "api.yml", "cache.yml", "db.yml"]);
    await tab.select("#place select", "");
    await until(tab, "#names", "volumes.yml");
    assert.equal(await text(tab, "#apart"), "ymlio split compose.yml -o parts");
  });

  page("a broken part leaves the file as it is", async (tab) => {
    const before = await value(tab, "whole");
    await type(tab, "part", '"8080:80"', '"8080:80');
    // a repair of the text after an earlier letter goes away again
    await until(tab, "#part-broken .repair .minus", '"8080:80');
    assert.match(await text(tab, "#summary"), /so the file stays as it is\.$/);
    assert.equal(await value(tab, "whole"), before);
    assert.equal(await tab.$eval("#part textarea", (field) => field.getAttribute("aria-invalid")), "true");
    await tab.click("#part-broken .repair button");
    await until(tab, "#summary", "Nothing yet");
    assert.equal(await value(tab, "whole"), before);
    // another part is open while the first one is broken
    await type(tab, "part", '"8080:80"', '"8080:80');
    await until(tab, "#summary", "so the file stays as it is");
    await tab.click("#name-1");
    await until(tab, "#summary", "web.yml");
  });

  page("traps are marked in the text and listed below it", async (tab) => {
    assert.deepEqual(await tab.$$eval("#whole .line .trap", (marks) => marks.map((one) => one.textContent)), ["no", "3.10"]);
    assert.deepEqual(await tab.$$eval("#whole .number.trap", (lines) => lines.map((one) => one.textContent)), ["16", "24"]);
    await tab.click("#traps li:nth-child(2) button");
    const selected = () => tab.$eval("#whole textarea", (field) => field.value.slice(field.selectionStart, field.selectionEnd));
    assert.equal(await selected(), "3.10");
    await tab.keyboard.type('"3.10"');
    await until(tab, "#traps h3", "1 trap");
    // until the last letters are read, the page reports a mistake
    await untilExactly(tab, "#whole-counts", "1 trap 44 lines");
  });

  page("a broken file shows the cause and a repair that can be taken back", async (tab) => {
    await tab.click("[data-example=broken]");
    await tab.waitForSelector("#whole-broken .repair", { visible: true });
    assert.match(await text(tab, "#whole-broken h3"), /^line 13 ?this value has a colon/);
    await until(tab, "#status", "possible repair");
    const before = await value(tab, "whole");
    await tab.click("#whole-broken .repair button");
    await until(tab, "#names", "jobs.yml");
    assert.notEqual(await value(tab, "whole"), before);
    await tab.click("#notice button");
    await tab.waitForSelector("#whole-broken .repair", { visible: true });
    assert.equal(await value(tab, "whole"), before);
  });

  page("parts from before a mistake stay, but cannot be changed", async (tab) => {
    await type(tab, "whole", "name: shop", "name: 'shop");
    await until(tab, "#parts-message", "from before the mistake");
    assert.equal(await tab.$eval("#part textarea", (field) => field.readOnly), true);
    await type(tab, "whole", "name: 'shop", "name: shop");
    await untilExactly(tab, "#whole-counts", "2 traps 44 lines");
    assert.equal(await tab.$eval("#part textarea", (field) => field.readOnly), false);
    assert.equal(await tab.$eval("#whole-broken", (box) => box.hidden), true);
  });

  page("files can be dropped and opened", async (tab) => {
    const before = await value(tab, "whole");
    await drop(tab, [["my file.yml", "\ufeffa:\r\n  x: ü\r\nb: 2\r\n"], ["other.yml", "c: 1\n"]]);
    await untilNames(tab, ["a.yml", "b.yml"]);
    assert.equal(await value(tab, "whole"), "\ufeffa:\n  x: ü\nb: 2\n");
    assert.match(await text(tab, "#notice"), /Only my file\.yml was taken.* Windows line endings/);
    assert.equal(await text(tab, "#apart"), "ymlio split 'my file.yml' -o parts");
    await tab.click("#notice button");
    assert.equal(await value(tab, "whole"), before);
    await drop(tab, [["latin.yml", Buffer.from([0x61, 0x3a, 0x20, 0xfc, 0x0a])]]);
    await until(tab, "#notice", "latin.yml is not UTF-8 text");
    await drop(tab, [["big.yml", Buffer.alloc(1_100_000, "a")]]);
    await until(tab, "#notice", "big.yml has 1.1 MB");
    assert.equal(await value(tab, "whole"), before);
    const [chooser] = await Promise.all([tab.waitForFileChooser(), tab.click("#open")]);
    await chooser.accept([new URL("../examples/kubernetes.yml", import.meta.url).pathname]);
    await until(tab, "#names", "deployment-shop.yml");
    assert.equal(await tab.$eval("#place", (label) => label.hidden), true);
  });

  page("an empty field, a single value and a text that is not YAML are explained", async (tab, browser) => {
    await browser.defaultBrowserContext().overridePermissions(server.address, []);
    await tab.click("#empty");
    await until(tab, "#parts-message", "As soon as there is a file");
    await tab.keyboard.type("only words");
    await until(tab, "#parts-message", "this is a single value");
    await drop(tab, [["a.yml", 'public void start() {\n  log("web: " + port);\n  run("a: b");\n}\n']]);
    await until(tab, "#whole-broken", "this is not YAML, it looks like program code");
  });

  page("the copy buttons fill the clipboard", async (tab, browser) => {
    await browser.defaultBrowserContext().overridePermissions(server.address, ["clipboard-read", "clipboard-sanitized-write"]);
    const copied = () => tab.evaluate(() => navigator.clipboard.readText());
    await tab.click("#copy-whole");
    await until(tab, "#status", "Copied.");
    assert.equal(await copied(), await value(tab, "whole"));
    for (const command of ["apart", "back"]) {
      await tab.click(`[data-copy=${command}]`);
      await tab.waitForFunction((words) => navigator.clipboard.readText().then((found) => found === words), {}, await text(tab, `#${command}`));
    }
  });

  page("nothing from a file becomes a part of the page", async (tab) => {
    const evil = `"<img src=x onerror=alert(1)>": no\n"a\u202eb": |\n  <script>alert(2)</script>\n`;
    await drop(tab, [["<b>x</b>.yml", evil]]);
    await until(tab, "#names", "img");
    assert.equal(await tab.$$eval("img, main script, b", (found) => found.length), 0);
    assert.ok(!(await text(tab, "#names")).includes("\u202e"));
  });

  page("a large file stays quick, and only the lines on the screen are drawn", async (tab) => {
    const lines = Array.from({ length: 5000 }, (_, number) => `key-${number}: {port: ${number}, name: "web ${number}"}`);
    await drop(tab, [["large.yml", lines.join("\n") + "\n"]]);
    await until(tab, "#names", "and 4,700 more files");
    assert.ok((await tab.$$eval("#whole .line", (found) => found.length)) < 300);
    await tab.$eval("#whole", (box) => box.scrollTo(0, box.scrollHeight));
    await until(tab, "#whole .paint", "key-4999: ");
    const letters = "# abc";
    const time = await workOf(tab, (letters) => {
      const field = document.querySelector("#whole textarea");
      field.focus();
      field.setSelectionRange(field.value.length, field.value.length);
      for (const letter of letters) document.execCommand("insertText", false, letter);
    }, letters);
    assert.ok(time / letters.length < 250, `a letter takes ${time / letters.length} ms`);
  });

  page("the coloured letters stand exactly where the cursor is", async (tab) => {
    const text = "a: 1\nwide: 漢字漢字 x # ü\n\ttab: no\nemoji: 🎉🎉 end\n" + `long: ${"word ".repeat(60)}end\n`;
    await drop(tab, [["a.yml", text]]);
    await until(tab, "#whole .paint", "emoji");
    const difference = await tab.evaluate(() => {
      const field = document.querySelector("#whole textarea");
      const lines = document.querySelector("#whole .paint .lines");
      const [one, two] = [field.getBoundingClientRect(), lines.getBoundingClientRect()];
      const { paddingLeft, lineHeight, fontFamily, fontSize } = getComputedStyle(field);
      const line = getComputedStyle(lines.firstChild);
      const same = line.paddingLeft === paddingLeft && line.lineHeight === lineHeight && line.fontFamily === fontFamily && line.fontSize === fontSize;
      return { left: one.left - two.left, top: one.top - two.top, same, cut: field.scrollWidth - field.clientWidth };
    });
    assert.deepEqual(difference, { left: 0, top: 0, same: true, cut: 0 });
  });

  page("the page can be in a folder, and loads only what is in it", async (tab) => {
    await tab.waitForNetworkIdle();
    assert.ok(tab.asked.length > 5, tab.asked.join("\n"));
    assert.deepEqual(tab.asked.filter((address) => !address.startsWith(server.address) && !address.startsWith("blob:")), []);
    assert.deepEqual(server.asked.filter(({ isThere }) => !isThere), []);
    const icon = await fetch(await tab.$eval("link[rel=icon]", (link) => link.href));
    assert.equal(icon.headers.get("content-type"), "image/svg+xml");
  });

  page("the page needs nothing after it was loaded, and can reach no other address", async (tab) => {
    const other = createServer((request, response) => response.writeHead(200, { "access-control-allow-origin": "*" }).end("ok"));
    await new Promise((resolve) => other.listen(0, "127.0.0.1", resolve));
    let reached = 0;
    other.on("request", () => reached++);
    const address = `http://127.0.0.1:${other.address().port}/`;
    try {
      await tab.waitForNetworkIdle();
      const requests = [];
      tab.on("request", (request) => requests.push(request.url()));
      const changed = (await value(tab, "whole")).replace("1.27", "1.29");
      await type(tab, "part", "1.27", "1.29");
      await untilValue(tab, "whole", changed);
      for (const name of ["broken", "kubernetes"]) await tab.click(`[data-example=${name}]`);
      await until(tab, "#names", "service-shop.yml");
      assert.deepEqual(requests, []);
      const reach = (address) => fetch(address).then(() => "reached", () => "refused");
      assert.equal(await tab.workers()[0].evaluate(reach, address), "refused");
      assert.equal(await tab.evaluate(reach, address), "refused");
      const refused = await tab.evaluate(
        (address) =>
          new Promise((resolve) => {
            document.addEventListener("securitypolicyviolation", (event) => resolve(event.effectiveDirective));
            navigator.sendBeacon(address, "x");
          }),
        address,
      );
      assert.equal(refused, "connect-src");
      assert.equal(reached, 0);
      assert.ok(tab.mistakes.length >= 1);
      assert.ok(server.asked.every(({ method }) => method === "GET"));
    } finally {
      other.close();
    }
  }, { expected: /Content Security Policy|Refused|Fetch API|Failed to load/ });

  page("everything can be done with the keyboard", async (tab) => {
    const stops = [];
    for (let i = 0; i < 25; i++) {
      await tab.keyboard.press("Tab");
      const stop = await tab.evaluate(() => {
        const now = document.activeElement;
        if (now === document.body) return "";
        const box = now.closest(".editor") ?? now;
        const { outlineStyle, outlineWidth } = getComputedStyle(box);
        return `${now.getAttribute("aria-label") ?? now.textContent.trim().replace(/\s+/g, " ").slice(0, 60)} (${outlineStyle} ${outlineWidth})`;
      });
      if (!stop) break;
      stops.push(stop);
    }
    assert.ok(stops.every((stop) => stop.endsWith("(solid 2px)")), stops.join("\n"));
    const order = ["More about ymlio", "Compose", "Kubernetes", "A broken file", "Paste", "Open a file", "Copy the file", "compose.yml, the whole file", "line 16", "line 24"];
    assert.deepEqual(stops.slice(0, order.length).map((stop) => stop.replace(/ \(solid 2px\)$/, "")), order);
    assert.ok(stops.some((stop) => stop.startsWith("web.yml")) && !stops.some((stop) => stop.startsWith("db.yml (")), stops.join("\n"));
    await tab.focus("#name-0");
    await tab.keyboard.press("ArrowRight");
    await until(tab, "#names [aria-selected=true]", "api.yml");
    await tab.keyboard.press("End");
    await until(tab, "#names [aria-selected=true]", "db.yml");
    await tab.keyboard.press("ArrowRight");
    await until(tab, "#names [aria-selected=true]", "web.yml");
    assert.equal(await tab.evaluate(() => document.activeElement.id), "name-0");
    await tab.keyboard.press("Tab");
    await tab.keyboard.press("Tab");
    assert.notEqual(await tab.evaluate(() => document.activeElement.ariaLabel), "web.yml");
  });

  page("a screen reader hears names, states and changes", async (tab) => {
    const read = async () => {
      const session = await tab.createCDPSession();
      const { nodes } = await session.send("Accessibility.getFullAXTree");
      return nodes.filter((node) => !node.ignored).map((node) => `${node.role?.value} "${node.name?.value ?? ""}"`);
    };
    const heard = await read();
    for (const expected of [
      'heading "ymlio playground"', 'heading "compose.yml , the whole file"', 'textbox "compose.yml, the whole file"', 'tablist "Its parts"', 'tab "web.yml"',
      'tabpanel "web.yml"', 'textbox "web.yml"', 'button "Copy the command that takes the file apart"', 'combobox "taken apart at"', 'group "Examples"',
    ]) {
      assert.ok(heard.includes(expected), `${expected} is missing in\n${heard.filter((line) => !/Text|generic|none/.test(line)).join("\n")}`);
    }
    // the coloured copy of the text is not read a second time
    assert.ok(!heard.some((line) => line === 'StaticText "x-logging"'));
    await type(tab, "part", "1.27", "1.29");
    await until(tab, "#status", "compose.yml: 1 line changed, 43 stay exactly as they are.");
    assert.equal(await tab.$eval("#status", (status) => status.getAttribute("role")), "status");
  });

  for (const scheme of ["light", "dark"]) {
    for (const isPhone of [false, true]) {
      const size = isPhone ? { width: 390, height: 844, isPhone } : {};
      page(`axe finds nothing, ${scheme}, ${isPhone ? "phone" : "desktop"}`, async (tab) => {
        await tab.setBypassCSP(true);
        await tab.reload();
        await tab.waitForSelector("#part .is-key");
        await tab.evaluate(await axe());
        const check = async (state) => {
          const found = await tab.evaluate(() => axe.run(document, { runOnly: { type: "tag", values: ["wcag2a", "wcag2aa", "wcag21a", "wcag21aa", "wcag22aa", "best-practice"] } }));
          const words = found.violations.map(({ id, nodes }) => `${state}: ${id}, ${nodes.length}: ${nodes[0].html.slice(0, 200)} ${nodes[0].failureSummary}`);
          assert.deepEqual(words, []);
          assert.ok(found.passes.length > 20);
        };
        await check("start");
        const changed = (await value(tab, "whole")).replace("1.27", "1.29");
        await type(tab, "part", "1.27", "1.29");
        await untilValue(tab, "whole", changed);
        await check("changed");
        assert.deepEqual(await lowContrast(tab), []);
        await tab.click("[data-example=broken]");
        await tab.waitForSelector("#whole-broken .repair", { visible: true });
        await check("broken");
        assert.deepEqual(await lowContrast(tab), []);
        const wide = await tab.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
        assert.equal(wide, 0);
        if (isPhone) {
          const small = await tab.$$eval("button, select", (all) => all.filter((one) => one.offsetHeight > 0 && one.offsetHeight < 44).map((one) => one.textContent));
          assert.deepEqual(small, []);
          assert.equal(await tab.$eval("#whole textarea", (field) => getComputedStyle(field).fontSize), "16px");
        }
      }, { scheme, ...size });
    }
  }

  page("the page fits on the smallest phone and with large letters", async (tab) => {
    const tooWide = () => tab.evaluate(() => document.documentElement.scrollWidth - document.documentElement.clientWidth);
    assert.equal(await tooWide(), 0);
    await tab.evaluate(() => (document.documentElement.style.fontSize = "200%"));
    assert.equal(await tooWide(), 0);
  }, { width: 320, height: 640, isPhone: true });
});

/** The coloured letters stand behind the field, where axe does not look. WCAG asks for 4.5. */
const lowContrast = (tab) =>
  tab.evaluate(() => {
    const read = (colour) => colour.match(/[\d.]+/g).map(Number);
    const light = (colour) => {
      const [red, green, blue] = colour.map((part) => (part / 255 <= 0.03928 ? part / 255 / 12.92 : ((part / 255 + 0.055) / 1.055) ** 2.4));
      return 0.2126 * red + 0.7152 * green + 0.0722 * blue;
    };
    const behind = (found) => {
      for (let now = found; now; now = now.parentElement) {
        const colour = read(getComputedStyle(now).backgroundColor);
        if ((colour[3] ?? 1) === 1) return colour.slice(0, 3);
      }
      return [255, 255, 255];
    };
    const low = new Set();
    for (const found of document.querySelectorAll(".paint .line span, .paint .line, .number, .rows span, .rows mark")) {
      const [one, two] = [light(read(getComputedStyle(found).color).slice(0, 3)), light(behind(found))];
      const contrast = (Math.max(one, two) + 0.05) / (Math.min(one, two) + 0.05);
      if (contrast < 4.5) low.add(`${found.className || found.tagName} ${contrast.toFixed(2)}`);
    }
    return [...low];
  });
