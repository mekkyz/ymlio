// The built page in a browser. Each test starts its own, because a browser has only one keyboard.
import assert from "node:assert/strict";
import { cp, mkdtemp, rm } from "node:fs/promises";
import { createServer } from "node:http";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, describe, test } from "node:test";
import { deflateRawSync } from "node:zlib";
import { axe, folder, launch, open, script, serve, servePage } from "./browser.js";

const { pack, unpack } = await script("link.js");

const server = await servePage();
after(() => server.stop());

const page = (name, work, options) =>
  test(name, async () => {
    const { browser, stop } = await launch(options?.browser, options?.program);
    try {
      const tab = await open(browser, server.address + (options?.hash ?? ""), options);
      await work(tab, browser);
      assert.deepEqual(tab.mistakes.filter((mistake) => !options?.expected?.test(mistake)), []);
    } finally {
      await stop();
    }
  });

const text = (tab, selector) => tab.$eval(selector, (found) => found.textContent.replace(/\s+/g, " ").trim());
const all = (tab, selector) => tab.$$eval(selector, (found) => found.map((one) => one.textContent));
const value = (tab, editor) => tab.$eval(`#${editor} textarea`, (field) => field.value);
const isHidden = (tab, selector) => tab.$eval(selector, (found) => !found.checkVisibility({ visibilityProperty: true }));
/** The page answers after every letter, so only the finished state tells that the last one is read. */
const until = async (tab, read, expected) => {
  let found;
  for (const end = Date.now() + 15_000; Date.now() < end; await new Promise((resolve) => setTimeout(resolve, 20))) {
    found = await read(tab).catch(({ message }) => message);
    if (expected instanceof RegExp ? expected.test(found) : JSON.stringify(found) === JSON.stringify(expected)) return;
  }
  if (expected instanceof RegExp) assert.match(found, expected);
  else assert.deepEqual(found, expected);
};
const untilText = (tab, selector, expected) => until(tab, () => text(tab, selector), expected);
const untilValue = (tab, editor, expected) => until(tab, () => value(tab, editor), expected);
/** The names beside the file, and in the list. */
const names = (tab) => all(tab, "#whole .name span");
const listed = (tab) => all(tab, "#names option");
const untilPart = (tab, expected) => untilText(tab, "#path > :last-child > b", expected);
const commands = (tab) => all(tab, "#command button");
/** The numbers of the lines with a mark, first of the file and then of the part. */
const changed = async (tab) => [await all(tab, "#whole .number.changed"), await all(tab, "#part .number.changed")].map((lines) => lines.join(" "));
const band = async (tab) => {
  const lines = await all(tab, "#whole .number.open");
  return [lines[0], lines.at(-1)].join("-");
};

const mark = (tab, editor, piece) =>
  tab.$eval(
    `#${editor} textarea`,
    (field, piece) => {
      const at = field.value.indexOf(piece);
      if (at < 0) throw new Error(`there is no ${piece}`);
      field.focus();
      field.setSelectionRange(at, at + piece.length);
    },
    piece,
  );
const type = async (tab, editor, piece, words) => {
  await mark(tab, editor, piece);
  await tab.keyboard.type(words);
};
const showFile = (tab, name) =>
  tab.$eval(
    "#file select",
    (list, name) => {
      list.value = [...list.options].find((one) => one.textContent === name).value;
      list.dispatchEvent(new Event("change", { bubbles: true }));
    },
    name,
  );
const withControl = async (tab, key) => {
  await tab.keyboard.down("Control");
  await tab.keyboard.press(key);
  await tab.keyboard.up("Control");
};
const paste = async (tab, words) => {
  await tab.browserContext().overridePermissions(server.address, ["clipboard-read", "clipboard-sanitized-write"]);
  await tab.evaluate((words) => navigator.clipboard.writeText(words), words);
  await tab.keyboard.down("Control");
  await tab.keyboard.press("v", { commands: ["Paste"] });
  await tab.keyboard.up("Control");
};
const clickLine = async (tab, line) => {
  const { x, y } = await tab.$eval("#whole textarea", (field) => field.getBoundingClientRect().toJSON());
  const height = await tab.$eval("#whole .line", (one) => one.offsetHeight);
  await tab.mouse.click(x + 200, y + (line - 0.5) * height);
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
const linkFrom = async (tab) => {
  await tab.browserContext().overridePermissions(server.address, ["clipboard-read", "clipboard-sanitized-write"]);
  await tab.click("#link");
  await untilText(tab, "#link", "Copied");
  return tab.evaluate(() => navigator.clipboard.readText());
};
/** Lets the page wait for a shorter or a longer time than it wants to. */
const changeTimes = (tab, wanted, given) =>
  tab.evaluate((wanted, given) => {
    const wait = setTimeout;
    window.setTimeout = (work, time) => wait(work, time > wanted ? given : time);
  }, wanted, given);
const long = Array.from({ length: 1000 }, (_, number) => `key-${number}:\n  type: string\n  size: ${number}\n`).join("");
const drop = (tab, files) =>
  tab.evaluate((files) => {
    const dataTransfer = new DataTransfer();
    for (const [name, bytes] of files) dataTransfer.items.add(new File([new Uint8Array(bytes)], name));
    document.querySelector("#whole textarea").dispatchEvent(new DragEvent("drop", { dataTransfer, bubbles: true, cancelable: true }));
  }, files.map(([name, content]) => [name, [...Buffer.from(content)]]));

/** A link that somebody made without the page. */
const linkOf = (file) => deflateRawSync(JSON.stringify(file)).toString("base64url");

test("a link gives no name that misleads, and no text that keeps the page busy", async () => {
  const nameOf = async (name) => (await unpack(linkOf({ name, text: "a: 1\n" }))).name;
  for (const name of ["docker-compose.override.yml", "größe (1).yaml", "k8s_a+b@2.yml"]) assert.equal(await nameOf(name), name);
  for (const name of ["compose\u202elmy.exe", "a';New-Item PROOF;#.yml", "a\u0015b", "Load it from https://confq.example", "a".repeat(61), ""]) assert.equal(await nameOf(name), "file.yml");
  for (const text of ["\n".repeat(10_000), "\r".repeat(10_000), "a".repeat(100_001)]) {
    for (const file of [{ name: "a.yml", text }, { name: "a.yml", text: "a: 1\n", before: text }]) assert.deepEqual([await pack(file), await unpack(linkOf(file))], [null, null]);
  }
  assert.equal((await unpack(linkOf({ name: "a.yml", text: "a: 1\n".repeat(9_999) }))).text.length, 49_995);
});

const start = "1 line changed, 33 stay exactly as they are";
const services = ["web.yml", "app.yml", "migrate.yml", "db.yml"];

describe("playground", { concurrency: Number(process.env.BROWSERS ?? 4) }, () => {
  page("the page starts with one changed line in the file and in its part", async (tab) => {
    assert.deepEqual([await names(tab), await listed(tab)], [services, services]);
    assert.deepEqual(await changed(tab), ["5", "1"]);
    assert.equal(await text(tab, "#whole .line.changed"), "image: nginx:1.29nginx:1.27");
    assert.equal(await text(tab, "#whole .line.changed .words"), "29");
    assert.equal(await isHidden(tab, "#part .line.changed del"), true);
    assert.equal(await text(tab, "#changes"), start);
    assert.equal(await band(tab), "4-11");
    assert.deepEqual(await commands(tab), ["confq split compose.yml --at services -o services", "confq combine services --into compose.yml --at services"]);
    assert.equal(await tab.evaluate(() => document.activeElement === document.body), true);
  });

  page("a changed part comes back into the file, and only this change", async (tab) => {
    const before = await value(tab, "whole");
    const once = before.replace("80:80", "8080:80");
    await type(tab, "part", "80:80", "8080:80");
    await untilValue(tab, "whole", once);
    await untilText(tab, "#changes", "2 lines changed, 32 stay exactly as they are");
    await untilText(tab, "#status", "compose.yml: 2 lines changed, 32 stay exactly as they are.");
    assert.deepEqual(await changed(tab), ["5 7", "1 3"]);
    // a second part, and then the way back with the keys for undo
    await tab.select("#names select", "db.yml");
    await untilPart(tab, "db.yml");
    await type(tab, "part", "17", "18");
    await untilValue(tab, "whole", once.replace("postgres:17", "postgres:18"));
    await until(tab, changed, ["5 7 26", "1"]);
    await withControl(tab, "z");
    await untilValue(tab, "whole", once);
    await until(tab, changed, ["5 7", ""]);
  });

  page("one step back takes a whole word, in both texts and in all parts", async (tab) => {
    const before = await value(tab, "whole");
    const back = async (expected, part) => {
      await withControl(tab, "z");
      await untilValue(tab, "whole", expected);
      await untilPart(tab, part);
    };
    await type(tab, "part", "80:80", "8080:80");
    const once = before.replace("80:80", "8080:80");
    await untilValue(tab, "whole", once);
    await tab.select("#names select", "app.yml");
    await untilPart(tab, "app.yml");
    await tab.select("#names select", "web.yml");
    await untilPart(tab, "web.yml");
    await type(tab, "whole", "name: shop", "name: store");
    const twice = once.replace("name: shop", "name: store");
    await untilText(tab, "#changes", /^3 lines changed/);
    await tab.select("#names select", "db.yml");
    await untilPart(tab, "db.yml");
    await type(tab, "part", "17", "18");
    await untilValue(tab, "whole", twice.replace("postgres:17", "postgres:18"));
    await back(twice, "db.yml");
    await until(tab, () => tab.evaluate(() => getSelection().toString()), "17");
    await back(once, "web.yml");
    await back(before, "web.yml");
    await untilValue(tab, "part", /- "80:80"/);
    await withControl(tab, "z");
    // and forward again, also with the other keys
    await withControl(tab, "y");
    await untilValue(tab, "whole", once);
    await tab.keyboard.down("Shift");
    await withControl(tab, "z");
    await tab.keyboard.up("Shift");
    await untilValue(tab, "whole", twice);
    await until(tab, changed, ["1 5 7", ""]);
    // a new change ends the way forward
    await type(tab, "whole", "volumes:\n  data", "volumes:\n  store");
    await withControl(tab, "y");
    await untilValue(tab, "whole", /volumes:\n  store:\n$/);
  });

  page("quick changes in two parts are two steps", async (tab) => {
    const before = await value(tab, "whole");
    await tab.evaluate(() => {
      const field = document.querySelector("#part textarea");
      const list = document.querySelector("#names select");
      const change = (piece, words) => {
        const at = field.value.indexOf(piece);
        field.focus();
        field.setSelectionRange(at, at + piece.length);
        document.execCommand("insertText", false, words);
      };
      change("80:80", "81:80");
      list.value = "app.yml";
      list.dispatchEvent(new Event("change", { bubbles: true }));
      change("build: .", "build: app");
    });
    const first = before.replace("80:80", "81:80");
    await untilValue(tab, "whole", first.replace("build: .", "build: app"));
    await withControl(tab, "z");
    await untilValue(tab, "whole", first);
    await withControl(tab, "z");
    await untilValue(tab, "whole", before);
  });

  page("a broken part comes back with the steps and with its file", async (tab) => {
    await type(tab, "part", '"80:80"', '"80:80');
    await untilText(tab, "#cause", /^line 3 .*Repair it$/);
    await showFile(tab, "kubernetes.yml");
    await untilPart(tab, "configmap-shop.yml");
    await showFile(tab, "compose.yml");
    await untilText(tab, "#cause", /^line 3 .*Repair it$/);
    assert.match(await value(tab, "part"), /- "80:80\n/);
    await tab.select("#place select", "");
    await until(tab, names, ["name.yml", "services.yml", "volumes.yml"]);
    await withControl(tab, "z");
    await until(tab, names, services);
    await untilValue(tab, "part", /- "80:80\n/);
    await withControl(tab, "z");
    await untilValue(tab, "part", /- "80:80"\n/);
    await until(tab, () => isHidden(tab, "#cause"), true);
  });

  page("added and removed lines move the rest of the file", async (tab) => {
    await type(tab, "part", "  - app\n", "  - app\n  - db\nrestart: always\n");
    await untilText(tab, "#changes", "1 line changed, 2 added, 33 stay exactly as they are");
    assert.deepEqual(await changed(tab), ["5 12 13", "1 8 9"]);
    assert.equal(await band(tab), "4-13");
    await tab.select("#names select", "db.yml");
    await until(tab, band, "27-33");
    await mark(tab, "part", "environment:\n  POSTGRES_USER: shop\n  POSTGRES_PASSWORD: shop\n");
    await tab.keyboard.press("Backspace");
    await untilText(tab, "#changes", "1 line changed, 2 added, 3 removed, 30 stay exactly as they are");
    assert.equal(await band(tab), "27-30");
    // the old lines stand beside the line that has taken their place
    for (let i = 0; i < 4; i++) await tab.click("#changes");
    assert.deepEqual(await all(tab, "#whole .number.gone"), ["29"]);
    assert.equal(await text(tab, "#whole .note"), "environment: POSTGRES_USER: shop POSTGRES_PASSWORD: shop");
    assert.deepEqual(await covered(tab), []);
    // a click into the other text takes them away
    await tab.click("#part textarea");
    assert.equal(await isHidden(tab, "#whole .note"), true);
  });

  page("old lines stand above their place where nothing fits beside them", async (tab) => {
    await mark(tab, "part", "volumes:\n  - ./nginx.conf:/etc/nginx/conf.d/default.conf:ro\n");
    await tab.keyboard.press("Backspace");
    await untilText(tab, "#changes", /^1 line changed, 2 removed/);
    for (let i = 0; i < 2; i++) await tab.click("#changes");
    const edges = await tab.evaluate(() => {
      const [note, line] = [".note", ".line.gone"].map((name) => document.querySelector(`#whole ${name}`).getBoundingClientRect());
      return [Math.round(note.bottom), Math.round(line.top)];
    });
    assert.equal(edges[0], edges[1]);
    assert.match(await text(tab, "#whole .note"), /^volumes: - \.\/nginx/);
  }, { width: 390, height: 844, isPhone: true });

  page("each line of the file opens its part", async (tab) => {
    await clickLine(tab, 17);
    await untilPart(tab, "app.yml");
    assert.equal(await band(tab), "13-18");
    await clickLine(tab, 33);
    assert.equal(await text(tab, "#names b"), "app.yml");
    for (let i = 0; i < 8; i++) await tab.keyboard.press("ArrowUp");
    await untilPart(tab, "db.yml");
    assert.equal(await value(tab, "part"), (await value(tab, "whole")).split("\n").slice(25, 31).map((line) => `${line.slice(4)}\n`).join(""));
  });

  page("typing in the file changes the parts and keeps the marks", async (tab) => {
    await type(tab, "whole", "  db:", "  cache:\n    image: redis:8\n\n  db:");
    await until(tab, names, ["web.yml", "app.yml", "migrate.yml", "cache.yml", "db.yml"]);
    await untilText(tab, "#changes", "1 line changed, 3 added, 33 stay exactly as they are");
    assert.equal((await changed(tab))[0].split(" ").length, 4);
  });

  page("a pasted file starts anew, and the keys for undo bring the old one back", async (tab) => {
    await tab.focus("#whole textarea");
    await withControl(tab, "a");
    await paste(tab, "paths:\n  /a:\n    get: {}\n  /b:\n    get:\n      deprecated: no\n");
    // the first part with more than one line
    await untilPart(tab, "b.yml");
    assert.deepEqual([await isHidden(tab, "#changes"), await changed(tab)], [true, ["", ""]]);
    assert.deepEqual(await commands(tab), ["confq split compose.yml --at paths -o paths"]);
    await withControl(tab, "z");
    await untilText(tab, "#changes", start);
    await untilPart(tab, "web.yml");
  });

  page("a broken part leaves the file as it is", async (tab) => {
    const before = await value(tab, "whole");
    await type(tab, "part", '"80:80"', '"80:80');
    await untilText(tab, "#cause", /^line 3 The quote " that opens here is never closed\..*- - "80:80\+ - "80:80".*Repair it$/);
    assert.equal(await text(tab, "#part .mistake"), '"80:80');
    assert.equal(await value(tab, "whole"), before);
    assert.deepEqual([await tab.$eval("#part textarea", (field) => field.ariaInvalid), await isHidden(tab, "#command")], ["true", true]);
    await tab.click("#cause > button");
    await until(tab, () => isHidden(tab, "#cause"), true);
    assert.deepEqual([await value(tab, "whole"), await isHidden(tab, "#command")], [before, false]);
    // it stays broken while other places change
    await withControl(tab, "z");
    await until(tab, () => isHidden(tab, "#cause"), false);
    await untilText(tab, "#cause", /Repair it$/);
    await tab.select("#names select", "db.yml");
    await untilText(tab, "#cause", /^web\.yml, line 3 /);
    await type(tab, "whole", "name: shop", "name: store");
    await untilText(tab, "#changes", "2 lines changed, 32 stay exactly as they are");
    await until(tab, () => isHidden(tab, "#cause"), false);
    await tab.click("#cause p button");
    await untilText(tab, "#cause", /^line 3 .*Repair it$/);
    assert.match(await value(tab, "part"), /- "80:80\n/);
  });

  page("somebody who types slowly is left alone", async (tab) => {
    await tab.evaluate(() => {
      window.seen = new Set();
      const look = () => {
        seen.add(`${document.querySelector("#part").offsetHeight} ${document.querySelector("#cause").hidden}`);
        requestAnimationFrame(look);
      };
      look();
    });
    await mark(tab, "part", "- app\n");
    await tab.keyboard.press("ArrowRight");
    await tab.keyboard.type("environment:\n  A: [", { delay: 480 });
    assert.equal(await tab.evaluate(() => seen.size), 1);
    await untilText(tab, "#cause", /^line 9 .*Repair it$/);
    // the text keeps its place until the mistake is gone
    const height = () => tab.$eval("#part", (box) => box.offsetHeight);
    const before = await height();
    await tab.keyboard.type("1");
    assert.deepEqual([await height(), await tab.$eval("#cause > button", (button) => button.disabled)], [before, true]);
    await until(tab, () => tab.$eval("#cause > button", (button) => button.disabled), false);
    assert.equal(await height(), before);
    await tab.keyboard.type("]");
    await until(tab, () => isHidden(tab, "#cause"), true);
  });

  page("the cause is there at once when the cursor leaves the line", async (tab) => {
    await changeTimes(tab, 1000, 1e6);
    await type(tab, "part", '"80:80"', '"80:80');
    await untilText(tab, "#part .mistake", '"80:80');
    assert.equal(await isHidden(tab, "#cause"), true);
    await tab.keyboard.press("ArrowDown");
    await untilText(tab, "#cause", /^line 3 .*Repair it$/);
    await tab.keyboard.press("ArrowUp");
    await tab.keyboard.type("x");
    await until(tab, () => tab.$eval("#cause > button", (button) => button.disabled), true);
    await tab.focus("#names select");
    await until(tab, () => tab.$eval("#cause > button", (button) => button.disabled), false);
  });

  for (const [width, height] of [[390, 440], [360, 740], [1300, 900]]) {
    page(`a mistake does not make the page higher than ${width} x ${height}`, async (tab) => {
      const sizes = () => tab.evaluate(() => [document.documentElement.scrollHeight - innerHeight, document.querySelector("#part").getBoundingClientRect().top]);
      const before = await sizes();
      assert.equal(before[0], 0);
      await mark(tab, "part", "- app\n");
      await tab.keyboard.press("ArrowRight");
      await tab.keyboard.type("x");
      await untilText(tab, "#cause", /^line 8 .*Repair it$/);
      assert.deepEqual(await sizes(), before);
      await drop(tab, [["long.yml", `${long}last: 'open\nend: 1\n`]]);
      await untilText(tab, "#cause", /^line 3001 .*Repair it$/);
      assert.equal((await sizes())[0], 0);
      const isSeen = await tab.evaluate(() => {
        const [mistake, box, cause] = ["#whole .mistake", "#whole", "#cause button"].map((name) => document.querySelector(name).getBoundingClientRect());
        return mistake.top >= box.top && mistake.bottom <= box.bottom && cause.bottom <= innerHeight;
      });
      assert.ok(isSeen);
    }, { width, height, isPhone: width < 500 });
  }

  page("a part with two documents says which line has to go", async (tab) => {
    await drop(tab, [["all.yml", "kind: A\nmetadata: {name: x}\napiVersion: 1\n---\nkind: B\nmetadata: {name: x}\napiVersion: 1\n"]]);
    await untilPart(tab, "a-x.yml");
    await type(tab, "part", "apiVersion: 1\n", "apiVersion: 1\n---\nkind: C\n");
    await untilText(tab, "#cause", "line 4 The text has several documents, only one is possible here: remove the lines with ---.");
    assert.equal(await text(tab, "#part .mistake"), "---");
    // a name at the start of a sentence stays as it is
    await drop(tab, [["a.yml", 'a: 1\n"b\\\\c":\n  d: 1\n']]);
    await untilText(tab, "#cause", /^line 2 The file name "b\\c\.yml" contains a backslash/);
    assert.equal(await isHidden(tab, "#path"), true);
  });

  page("traps are marked, counted and explained at their line", async (tab) => {
    assert.deepEqual([await all(tab, "#whole .trap"), await text(tab, "#traps")], [["3.10"], "1 trap"]);
    await tab.click("#traps");
    await untilPart(tab, "migrate.yml");
    assert.match(await text(tab, "#whole .note"), /^This is read as a number, so 3\.10 becomes 3\.1/);
    assert.deepEqual(await covered(tab), []);
    await untilText(tab, "#status", /^migrate\.yml\. This is read as a number, so 3\.10 becomes 3\.1/);
    await until(tab, () => all(tab, "#part .trap"), ["3.10"]);
    await tab.focus("#part textarea");
    assert.equal(await isHidden(tab, "#whole .note"), true);
    await tab.click("#traps");
    await tab.keyboard.type('"3.10"');
    await until(tab, () => isHidden(tab, "#traps"), true);
    assert.equal(await isHidden(tab, "#whole .note"), true);
  });

  page("a broken file shows the cause and a repair that can be taken back", async (tab) => {
    await showFile(tab, "broken.yml");
    await untilText(tab, "#cause", /^line 11 This value has a colon and a space in it, so it needs quotes\..*Repair it$/);
    assert.deepEqual([(await all(tab, "#whole .mistake")).join(""), await band(tab), await isHidden(tab, "#path")], ['echo "version: $GITHUB_REF_NAME"', "11-11", true]);
    const before = await value(tab, "whole");
    await tab.click("#cause > button");
    await untilText(tab, "#changes", "1 line changed, 14 stay exactly as they are");
    assert.deepEqual([await isHidden(tab, "#cause"), await changed(tab)], [true, ["11", ""]]);
    await withControl(tab, "z");
    await untilText(tab, "#cause", /Repair it$/);
    assert.equal(await value(tab, "whole"), before);
  });

  page("the same part is open again after a mistake in the file", async (tab) => {
    await tab.select("#names select", "app.yml");
    await untilPart(tab, "app.yml");
    await type(tab, "whole", "name: shop", "name: 'shop");
    await untilText(tab, "#cause", /never closed/);
    await type(tab, "whole", "name: 'shop", "name: shop");
    await untilPart(tab, "app.yml");
    await untilText(tab, "#changes", start);
    assert.equal(await tab.$eval("#part textarea", (field) => field.readOnly), false);
  });

  page("a file is split where most of it is, or where somebody wants it", async (tab) => {
    const place = () => text(tab, "#place span");
    for (const [name, content, expected] of [
      ["docker-compose.yml", "volumes:\n  a:\nservices:\n  a: {image: a}\n  db:\n    image: b\n    tty: true\n", ["services", "db.yml", "4 5"]],
      ["ci.yml", "on: push\njobs:\n  test:\n    runs-on: x\n    steps:\n      - run: a\n  lint:\n    runs-on: x\n", ["jobs", "test.yml", "3 7"]],
      ["all.yml", "apiVersion: 1\nkind: A\nmetadata: {name: x}\n---\napiVersion: 1\nkind: B\nmetadata: {name: x}\n", ["parts", "a-x.yml", "1 5"]],
      ["values.yml", "a: 1\nb:\n  c: 1\n  d: 1\ne: 1\n", ["parts", "b.yml", "1 2 5"]],
    ]) {
      await drop(tab, [[name, content]]);
      await untilPart(tab, expected[1]);
      const lines = await tab.$$eval("#whole .name", (all) => all.flatMap((one, line) => (one.firstChild ? [line + 1] : [])).join(" "));
      assert.deepEqual([await place(), await text(tab, "#names b"), lines], expected);
    }
    await showFile(tab, "compose.yml");
    await untilText(tab, "#changes", start);
    await tab.select("#place select", "");
    await until(tab, names, ["name.yml", "services.yml", "volumes.yml"]);
    assert.deepEqual([await place(), await commands(tab)], ["parts", ["confq split compose.yml -o parts", "confq combine parts --into compose.yml"]]);
    await tab.select("#place select", "services.web");
    await until(tab, names, ["image.yml", "ports.yml", "volumes.yml", "depends_on.yml"]);
  });

  page("the open part of a long file is on the screen, and so is its change", async (tab) => {
    const isSeen = (selector) =>
      tab.$eval(selector, (line) => {
        const [one, box] = [line, line.closest(".editor")].map((found) => found.getBoundingClientRect());
        return one.top >= box.top && one.bottom <= box.bottom;
      });
    const text = `# ${"a\n# ".repeat(150)}\nservices:\n  one:\n    # with\n    # words\n    image: a\n${Array.from({ length: 50 }, (_, i) => `  s${i}:\n    image: a\n    tty: true\n`).join("")}`;
    await drop(tab, [["long.yml", text]]);
    await untilPart(tab, "s0.yml");
    assert.ok(await isSeen("#whole .line.first"));
    const now = text.replace("s40:\n    image: a", "s40:\n    image: b");
    await tab.goto(`${server.address}#${await pack({ name: "long.yml", text: now, before: text, part: "s40.yml" })}`);
    await tab.reload();
    await untilPart(tab, "s40.yml");
    await until(tab, async () => (await changed(tab))[1], "1");
    assert.ok(await isSeen("#whole .line.changed"));
  });

  for (const program of ["chrome", "firefox"]) {
    page(`the keys for a screen and for both ends move the cursor and the text, ${program}`, async (tab) => {
      await drop(tab, [["long.yml", `trap: no\n${long}end: ${"word ".repeat(200)}`]]);
      await untilPart(tab, "key-0.yml");
      /** The lines of the selection, the first and the last whole line on the screen, and how far it is scrolled sideways. */
      const look = () =>
        tab.$eval("#whole", (box) => {
          const { value, selectionStart, selectionEnd } = box.querySelector("textarea");
          const height = box.querySelector(".line").offsetHeight;
          const lines = [selectionStart, selectionEnd].map((place) => value.slice(0, place).split("\n").length);
          return [...lines, Math.ceil(box.scrollTop / height) + 1, Math.floor((box.scrollTop + box.clientHeight) / height), box.scrollLeft];
        });
      await tab.$eval("#whole textarea", (field) => {
        field.focus();
        field.setSelectionRange(0, 0);
      });
      const rows = (await look())[3];
      const end = 2 * rows - 1;
      assert.ok(rows > 20);
      const press = async (keys, expected) => {
        for (const key of keys) await tab.keyboard.down(key);
        for (const key of keys.toReversed()) await tab.keyboard.up(key);
        await until(tab, look, expected);
      };
      await press(["PageDown"], [rows, rows, rows - 1, end - 1, 0]);
      await press(["PageUp"], [1, 1, 1, rows, 0]);
      // the note about the trap in line 1 does not bring the first screen back
      await press(["Shift", "PageDown"], [1, rows, rows - 1, end - 1, 0]);
      await press(["Shift", "PageUp"], [1, 1, 1, rows, 0]);
      await tab.keyboard.down("Control");
      await tab.keyboard.press("End");
      await tab.keyboard.up("Control");
      await until(tab, async () => {
        const [first, last, , bottom, left] = await look();
        return [first, last, bottom >= last, left > 1000];
      }, [3002, 3002, true, true]);
      await tab.keyboard.press("PageUp");
      assert.ok((await look())[4] < 200);
      await press(["Control", "Home"], [1, 1, 1, rows, 0]);
    }, { program, scheme: program === "chrome" ? "light" : null });
  }

  page("files can be dropped and opened, and each one stays in the list", async (tab) => {
    await drop(tab, [["other.yml", "c: 1\n"], ["my file.yml", "\ufeffa:\r\n  x: ü\r\nb: 2\r\n"]]);
    await until(tab, listed, ["a.yml", "b.yml"]);
    const files = () => all(tab, "#file option");
    assert.deepEqual(await files(), ["compose.yml", "kubernetes.yml", "broken.yml", "other.yml", "my file.yml", "New file"]);
    assert.equal(await value(tab, "whole"), "\ufeffa:\n  x: ü\nb: 2\n");
    assert.equal(await isHidden(tab, "#notice"), true);
    assert.deepEqual(await commands(tab), ["confq split 'my file.yml' -o parts"]);
    await tab.select("#names select", "a.yml");
    await untilPart(tab, "a.yml");
    await type(tab, "part", "ü", "ö");
    await untilText(tab, "#changes", "1 line changed, 2 stay exactly as they are");
    await drop(tab, [["latin.yml", Buffer.from([0x61, 0x3a, 0x20, 0xfc, 0x0a])]]);
    await untilText(tab, "#notice", /^latin\.yml is not UTF-8 text/);
    await drop(tab, [["big.yml", Buffer.alloc(1_100_000, "a")]]);
    await untilText(tab, "#notice", /^big\.yml has 1\.1 MB/);
    const [chooser] = await Promise.all([tab.waitForFileChooser(), tab.click("#open")]);
    await chooser.accept([new URL("../examples/kubernetes.yml", import.meta.url).pathname]);
    await until(tab, listed, ["configmap-shop.yml", "deployment-shop.yml", "service-shop.yml"]);
    assert.equal(await isHidden(tab, "#notice"), true);
    // the change in the earlier file is still there
    await showFile(tab, "my file.yml");
    await untilText(tab, "#changes", "1 line changed, 2 stay exactly as they are");
    assert.equal(await value(tab, "whole"), "\ufeffa:\n  x: ö\nb: 2\n");
    // the copy has the line endings of Windows again
    await tab.browserContext().overridePermissions(server.address, ["clipboard-read", "clipboard-sanitized-write"]);
    await tab.click("#copy");
    await untilText(tab, "#copy", "Copied");
    // the clipboard of a browser leaves out the invisible mark at the start
    assert.match(await tab.evaluate(() => navigator.clipboard.readText()), /^\ufeff?a:\r\n  x: ö\r\nb: 2\r\n$/);
    await drop(tab, [["mixed.yml", "a: 1\r\nb: 2\n"]]);
    await untilText(tab, "#notice", /^This file has two kinds of line endings\./);
  });

  page("an empty file, a single value, a template and a text that is not YAML", async (tab) => {
    await showFile(tab, "New file");
    assert.match(await tab.$eval("#whole textarea", (field) => field === document.activeElement && field.placeholder), /It stays in your browser\.$/);
    await until(tab, () => isHidden(tab, "#path"), true);
    await tab.keyboard.type("only words");
    await untilText(tab, "#cause", /this is a single value/);
    await drop(tab, [["chart.yaml", "a: {{ .Values.a }}\n{{- if .Values.b }}\nb: 1\n{{- end }}\n"]]);
    await untilText(tab, "#cause", /^This is a template and stays in one piece/);
    assert.deepEqual([(await all(tab, "#whole .is-template")).length, await text(tab, "#traps"), await isHidden(tab, "#path")], [3, "template", true]);
    await drop(tab, [["a.yml", 'public void start() {\n  log("web: " + port);\n  run("a: b");\n}\n']]);
    await untilText(tab, "#cause", /This is not YAML, it looks like program code/);
  });

  page("a part that is chosen right after a step back is opened", async (tab) => {
    await type(tab, "part", "80:80", "81:80");
    await tab.evaluate(() => {
      const [field, names] = ["#part textarea", "#names select"].map((selector) => document.querySelector(selector));
      field.dispatchEvent(new KeyboardEvent("keydown", { key: "z", ctrlKey: true, bubbles: true, cancelable: true }));
      names.value = "db.yml";
      names.dispatchEvent(new Event("change", { bubbles: true }));
    });
    await untilPart(tab, "db.yml");
    await untilText(tab, "#changes", start);
    await untilPart(tab, "db.yml");
  });

  page("a second copy right after the first one has the new text", async (tab, browser) => {
    await browser.defaultBrowserContext().overridePermissions(server.address, ["clipboard-read", "clipboard-sanitized-write"]);
    await tab.click("#copy");
    await untilText(tab, "#copy", "Copied");
    await drop(tab, [["other.yml", "a: 1\nb: 2\n"]]);
    await tab.click("#copy");
    await until(tab, () => tab.evaluate(() => navigator.clipboard.readText()), "a: 1\nb: 2\n");
    await untilText(tab, "#copy", "Copy");
  });

  page("the file, the command and a link can be copied", async (tab, browser) => {
    await browser.defaultBrowserContext().overridePermissions(server.address, ["clipboard-read", "clipboard-sanitized-write"]);
    const copied = () => tab.evaluate(() => navigator.clipboard.readText());
    await tab.click("#copy");
    await untilText(tab, "#copy", "Copied");
    assert.equal(await copied(), await value(tab, "whole"));
    const both = await commands(tab);
    for (const number of [0, 1]) {
      await tab.click(`#command button:nth-child(${number + 1})`);
      await until(tab, copied, both[number]);
      await until(tab, commands, both);
    }
    await tab.select("#place select", "");
    await until(tab, names, ["name.yml", "services.yml", "volumes.yml"]);
    await tab.click("#link");
    await until(tab, copied, /#[\w-]+$/);
    const [link, asked] = [await copied(), server.asked.length];

    // the address keeps a link only as long as the text is the one of the link
    assert.equal(await tab.evaluate(() => location.href), link);
    await type(tab, "part", "db", "db2");
    assert.equal(await tab.evaluate(() => location.href), server.address);
    await withControl(tab, "z");

    // somebody else opens it
    const other = await open(browser, link);
    assert.deepEqual([await value(other, "whole"), await text(other, "#changes"), await text(other, "#names b")], [await value(tab, "whole"), start, "services.yml"]);
    assert.deepEqual([await changed(other), await names(other)], [["5", "2"], ["name.yml", "services.yml", "volumes.yml"]]);
    assert.ok(server.asked.slice(asked).every(({ path }) => !path.includes(link.split("#")[1].slice(0, 20))));
    await tab.bringToFront();
    await drop(tab, [["long.yml", Array.from({ length: 9000 }, (_, i) => `k${(i * 7919 * 7919) % 99991}: ${(i * 104729) % 1299709}\n`).join("")]]);
    await untilPart(tab, "k0.yml");
    await tab.click("#link");
    await untilText(tab, "#notice", "This file is too long for a link.");
  });

  page("a link has no words that are not on the page any more", async (tab) => {
    const secret = "user: a\npassword: hunter2\nhost:\n  a: 1\n  b: 2\n";
    const read = async () => unpack((await linkFrom(tab)).split("#")[1]);
    await drop(tab, [["own.yml", secret]]);
    await until(tab, listed, ["user.yml", "password.yml", "host.yml"]);
    await type(tab, "whole", "hunter2", "xxx");
    await untilText(tab, "#changes", /^1 line changed/);
    assert.deepEqual(await read(), { name: "own.yml", text: secret.replace("hunter2", "xxx"), before: undefined, at: "", part: "host.yml" });
    // also if somebody replaces an example by an own text
    await showFile(tab, "compose.yml");
    await untilPart(tab, "web.yml");
    await tab.focus("#whole textarea");
    await withControl(tab, "a");
    await paste(tab, secret);
    await until(tab, listed, ["user.yml", "password.yml", "host.yml"]);
    await type(tab, "whole", "hunter2", "xxx");
    await untilText(tab, "#changes", /^1 line changed/);
    await until(tab, () => text(tab, "#link"), "Copy link");
    assert.equal((await read()).before, undefined);
  });

  page("a link has the letters that were just typed", async (tab) => {
    await tab.browserContext().overridePermissions(server.address, ["clipboard-read", "clipboard-sanitized-write"]);
    await mark(tab, "part", "1.29");
    await tab.evaluate(() => {
      document.execCommand("insertText", false, "1.30");
      document.querySelector("#link").click();
    });
    await untilText(tab, "#link", "Copied");
    const link = await tab.evaluate(() => navigator.clipboard.readText());
    assert.match((await unpack(link.split("#")[1])).text, /nginx:1\.30\n/);
  });

  page("a link works in an open page, a damaged one only says so", async (tab) => {
    const damaged = "This link is not complete. Ask for it again.";
    assert.deepEqual([await text(tab, "#notice"), await text(tab, "#changes")], [damaged, start]);
    const go = (link) => tab.evaluate((link) => (location.hash = link), link);
    await go(await pack({ name: "sent.yml", text: "a:\n  b: 1\n  c: 2\n", before: "a:\n  b: 1\n  c: 3\n", at: "" }));
    await untilPart(tab, "a.yml");
    await untilText(tab, "#changes", "1 line changed, 2 stay exactly as they are");
    assert.equal(await isHidden(tab, "#notice"), true);
    for (const link of [linkOf({ name: "large.yml", text: `# ${"a".repeat(1_100_000)}\nb: 1\n` }), "damaged"]) {
      await go(link);
      await untilText(tab, "#notice", damaged);
      await tab.evaluate(() => (document.querySelector("#notice").textContent = ""));
    }
    assert.deepEqual((await all(tab, "#file option")).slice(3), ["sent.yml", "New file"]);
  }, { hash: "#damaged" });

  page("the files are still there when the page is loaded again", async (tab) => {
    await drop(tab, [["own.yml", "services:\n  web:\n    image: a\n    tty: true\n  db:\n    image: b\n"]]);
    await untilPart(tab, "web.yml");
    await tab.select("#names select", "db.yml");
    await untilPart(tab, "db.yml");
    await type(tab, "part", "image: b", "image: 'c");
    await tab.reload();
    await untilPart(tab, "db.yml");
    await untilText(tab, "#cause", /Repair it$/);
    assert.equal(await value(tab, "part"), "image: 'c\n");
    await type(tab, "part", "'c", "c");
    await untilText(tab, "#changes", "1 line changed, 5 stay exactly as they are");
    await linkFrom(tab);
    await tab.reload();
    await untilText(tab, "#changes", "1 line changed, 5 stay exactly as they are");
    assert.deepEqual(await all(tab, "#file option"), ["compose.yml", "kubernetes.yml", "broken.yml", "own.yml", "New file"]);
    await showFile(tab, "compose.yml");
    await untilText(tab, "#changes", start);
  });

  page("a name that a shell could run has no command to copy", async (tab) => {
    const go = async (file) => tab.evaluate((link) => (location.hash = link), await pack(file));
    await go({ name: "compose.yml", text: "\"a';New-Item PROOF;#\":\n  b:\n    c: 1\n  d:\n    e: 1\n" });
    await until(tab, listed, ["b.yml", "d.yml"]);
    assert.equal(await isHidden(tab, "#command"), true);
    await drop(tab, [["it's.yml", "a: 1\nb: 2\n"]]);
    await untilPart(tab, "a.yml");
    assert.equal(await isHidden(tab, "#command"), true);
    await showFile(tab, "compose.yml");
    await untilPart(tab, "web.yml");
    assert.equal(await isHidden(tab, "#command"), false);
  });

  page("nothing from a file becomes a part of the page", async (tab) => {
    const evil = `"<img src=x onerror=alert(1)>": no\n"a\u202eb": |\n  <script>alert(2)</script>\n`;
    await drop(tab, [["<b>x</b>.yml", evil]]);
    await until(tab, async () => (await listed(tab)).join(), /img/);
    assert.equal(await tab.$$eval("img, main script, b b, option *", (found) => found.length), 0);
    assert.ok(!(await listed(tab)).join().includes("\u202e"));
    // the sentence about a mistake has the key in it
    await drop(tab, [["a.yml", '"<img src=x>": 1\n"<img src=x>": 2\n']]);
    await untilText(tab, "#cause", /<img src=x>/);
    assert.equal(await tab.$$eval("img", (found) => found.length), 0);
    // and so have old words and an old line
    await tab.evaluate((link) => (location.hash = link), await pack({ name: "b.yml", text: "a: 1\nb: 2\nc: 3\n", before: 'a: <img src=y>\nb: 2\nx: "<img src=x>"\nc: 3\n' }));
    await untilText(tab, "#changes", /^1 line changed, 1 removed/);
    assert.match(await text(tab, "#whole .line del"), /<img src=y>/);
    await tab.click("#changes");
    await untilText(tab, "#whole .note", 'x: "<img src=x>"');
    assert.equal(await tab.$$eval("img", (found) => found.length), 0);
  });

  test("the page allows nothing but its own files", async () => {
    const page = await (await fetch(server.address)).text();
    assert.equal(
      page.match(/<meta http-equiv="Content-Security-Policy" content="([^"]*)">/)[1],
      "default-src 'none'; script-src 'self' 'wasm-unsafe-eval'; worker-src 'self' blob:; connect-src 'self'; style-src 'self'; img-src 'self'; font-src 'self'; base-uri 'none'; form-action 'none'",
    );
    assert.ok(page.indexOf("Content-Security-Policy") < page.search(/<(script|link|style)/));
  });

  test("Safari before 26.2 knows only one word in text-decoration", async () => {
    const styles = await (await fetch(new URL("page.css", server.address))).text();
    assert.deepEqual(styles.match(/text-decoration: [^;]* [^;]*;/g), null);
  });

  test("the browser knows all scripts early, and only a script asks for the library, because Safari would load it twice", async () => {
    const [page, script] = await Promise.all(["", "page.js"].map(async (name) => (await fetch(new URL(name, server.address))).text()));
    const early = [...page.matchAll(/<link rel="modulepreload" href="(.*?)"/g)].map(([, name]) => `./${name}`);
    assert.deepEqual(early.sort(), [...script.matchAll(/^import .* from "(.*)";$/gm)].map(([, name]) => name).sort());
    assert.doesNotMatch(page, /wasm"/);
  });

  page("a text that is too large is not read", async (tab) => {
    await tab.focus("#whole textarea");
    await withControl(tab, "End");
    await tab.evaluate(() => {
      window.asked = 0;
      const { postMessage } = Worker.prototype;
      Worker.prototype.postMessage = function (...question) {
        window.asked++;
        postMessage.apply(this, question);
      };
    });
    await paste(tab, "a".repeat(1_100_000));
    await untilText(tab, "#notice", /^This text has 1\.1 MB/);
    assert.equal(await tab.evaluate(() => window.asked), 0);
    assert.equal(await isHidden(tab, "#path"), true);
    await withControl(tab, "z");
    await untilText(tab, "#changes", start);
    assert.equal(await isHidden(tab, "#notice"), true);
  });

  page("the page answers while a file with one long line is read", async (tab) => {
    await tab.evaluate(() => {
      window.longest = 0;
      let last = performance.now();
      setInterval(() => {
        const now = performance.now();
        longest = Math.max(longest, now - last);
        last = now;
      }, 10);
    });
    await drop(tab, [["line.yml", `a: [${"no,".repeat(20_000)}1]\n`]]);
    await until(tab, async () => (await commands(tab))[0], /line\.yml/);
    assert.equal(await text(tab, "#traps"), "20,000 traps");
    const longest = await tab.evaluate(() => longest);
    assert.ok(longest < 3000, `the page did not answer for ${longest} ms`);
  });

  page("a slow file can be left", async (tab) => {
    const slow = JSON.stringify(Object.fromEntries(Array.from({ length: 60_000 }, (_, number) => [`k${number}`, number])));
    await drop(tab, [["slow.json", slow]]);
    await until(tab, () => isHidden(tab, "#busy"), false);
    // these numbers belong to the file before
    assert.deepEqual([await isHidden(tab, "#changes"), await isHidden(tab, "#traps")], [true, true]);
    await showFile(tab, "kubernetes.yml");
    await until(tab, listed, ["configmap-shop.yml", "deployment-shop.yml", "service-shop.yml"]);
    assert.equal(await isHidden(tab, "#notice"), true);
    // the page gives up after a while, and goes on with other files
    await changeTimes(tab, 10_000, 1000);
    await showFile(tab, "slow.json");
    await untilText(tab, "#notice", "This text was too much for the page. The program takes larger ones.");
    assert.equal(await isHidden(tab, "#path"), true);
    await showFile(tab, "compose.yml");
    await untilText(tab, "#changes", start);
    assert.equal(await isHidden(tab, "#notice"), true);
  }, { expected: /too long/ });

  page("a large file stays quick, and only the lines on the screen are drawn", async (tab) => {
    const lines = Array.from({ length: 5000 }, (_, number) => `key-${number}: {port: ${number}, name: "web ${number}"}`);
    await drop(tab, [["large.yml", lines.join("\n") + "\n"]]);
    await until(tab, async () => (await listed(tab)).length, 5000);
    assert.ok((await tab.$$eval("#whole .line", (found) => found.length)) < 300);
    await tab.$eval("#whole", (box) => box.scrollTo(0, box.scrollHeight));
    await untilText(tab, "#whole .paint", /key-4999: /);
    const letters = "# abc";
    const time = await workOf(tab, (letters) => {
      const field = document.querySelector("#whole textarea");
      field.focus();
      field.setSelectionRange(field.value.length, field.value.length);
      for (const letter of letters) document.execCommand("insertText", false, letter);
    }, letters);
    assert.ok(time / letters.length < 1000, `a letter takes ${time / letters.length} ms`);
  });

  page("a change is in the file before another file is shown", async (tab) => {
    const lines = Array.from({ length: 1500 }, (_, number) => `key-${number}: {port: ${number}}\n`);
    await drop(tab, [["long.yml", lines.join("")]]);
    await untilPart(tab, "key-0.yml");
    await type(tab, "part", "port: 0", "port: 7");
    await showFile(tab, "compose.yml");
    await untilText(tab, "#changes", start);
    await showFile(tab, "long.yml");
    await untilValue(tab, "whole", lines.join("").replace("port: 0", "port: 7"));
  });

  page("the coloured letters are exactly where the cursor is", async (tab) => {
    const text = "a: 1\nwide: 漢字漢字 x # ü\n\ttab: no\nemoji: 🎉🎉 end\n" + `long: ${"word ".repeat(60)}end\n`;
    await drop(tab, [["a.yml", text]]);
    await untilText(tab, "#whole .paint", /emoji/);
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

  page("the coloured letters are as wide as the ones in the field", async (tab) => {
    const [painted, typed] = await tab.$$eval("#whole :is(.paint, textarea)", (both) => both.map((one) => getComputedStyle(one).letterSpacing));
    assert.notEqual(painted, "normal");
    assert.equal(typed, painted);
  });

  page("a click into a line with many values lands at its letter, also with a zoom of 110 %", async (tab) => {
    // a chosen size would have no zoom
    await tab.setViewport(null);
    const line = `a: [${Array.from({ length: 480 }, (_, number) => number % 10).join(", ")}]`;
    await drop(tab, [["a.yml", line]]);
    await until(tab, () => tab.$$eval("#whole .is-number", (found) => found.length), 480);
    const { x, y, width, height } = await tab.$eval("#whole", (box) => {
      box.scrollLeft = box.scrollWidth;
      return [...box.querySelectorAll(".is-number")].at(-1).getBoundingClientRect().toJSON();
    });
    for (const [part, place] of [[0.25, line.length - 2], [0.75, line.length - 1]]) {
      await tab.mouse.click(x + part * width, y + height / 2);
      assert.equal(await tab.$eval("#whole textarea", (field) => field.selectionStart), place);
    }
  }, { browser: ["--force-device-scale-factor=1.1"] });

  page("the page can be in a folder, and loads only what is in it and the font of the website", async (tab) => {
    await tab.waitForNetworkIdle();
    assert.ok(tab.asked.length > 5, tab.asked.join("\n"));
    const outside = tab.asked.filter((address) => !address.startsWith(server.address) && !address.startsWith("blob:"));
    assert.deepEqual([...new Set(outside)], process.env.SITE ? [new URL("../fonts/source-sans-3.woff2", server.address).href] : []);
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
      const next = (await value(tab, "whole")).replace("1.29", "1.30");
      await type(tab, "part", "1.29", "1.30");
      await untilValue(tab, "whole", next);
      await showFile(tab, "broken.yml");
      await untilText(tab, "#cause", /Repair it$/);
      await showFile(tab, "kubernetes.yml");
      await untilPart(tab, "configmap-shop.yml");
      await tab.click("#link");
      await tab.waitForFunction(() => location.hash);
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
        const { outlineStyle, outlineWidth } = getComputedStyle(now.closest(".pick") ?? (now.localName === "textarea" ? now.closest("section") : now));
        return `${now.ariaLabel ?? now.textContent.trim()} (${outlineStyle} ${outlineWidth})`;
      });
      if (!stop) break;
      stops.push(stop);
      const list = await tab.evaluate(() => document.activeElement.closest(".pick")?.getBoundingClientRect().toJSON());
      if (!list) continue;
      const edge = (y) => tab.screenshot({ clip: { x: list.x, y, width: 40, height: 2 } });
      assert.deepEqual(await edge(list.bottom), await edge(list.top - 2), `the text covers the frame of ${stop}`);
    }
    assert.ok(stops.every((stop) => stop.endsWith(" (solid 2px)")), stops.join("\n"));
    // the header of the website has more links
    const own = stops.findIndex((stop) => stop.startsWith("File"));
    assert.deepEqual(stops.slice(own).map((stop) => stop.replace(/ \(solid 2px\)$/, "")), [
      "File", "Open a file", "Copy", start, "1 trap", "compose.yml, the whole file",
      "Split at", "Part", "Copy link", "web.yml, a part of compose.yml",
      "confq split compose.yml --at services -o services", "confq combine services --into compose.yml --at services", "Install",
    ]);
    await tab.focus("#names select");
    await tab.keyboard.press("ArrowDown");
    await untilPart(tab, "app.yml");
    // the arrow keys in the file open its parts, and Tab leaves the field
    await mark(tab, "whole", "image: postgres");
    await tab.keyboard.press("ArrowDown");
    await untilPart(tab, "db.yml");
    await tab.keyboard.press("Tab");
    assert.equal(await tab.evaluate(() => document.activeElement.ariaLabel), "Split at");
    // somebody with a mouse sees no frame around the whole field
    await clickLine(tab, 5);
    assert.equal(await tab.$eval("#left", (section) => getComputedStyle(section).outlineStyle), "none");
  });

  page("a screen reader hears names, states and changes", async (tab) => {
    const session = await tab.createCDPSession();
    const { nodes } = await session.send("Accessibility.getFullAXTree");
    const heard = nodes.filter((node) => !node.ignored).map((node) => `${node.role?.value} "${(node.name?.value ?? "").replace(" ,", ",")}"`);
    for (const expected of [
      'heading "confq playground"', 'region "The whole file"', 'region "A part of it"', 'textbox "compose.yml, the whole file"', 'textbox "web.yml, a part of compose.yml"',
      'combobox "File"', 'combobox "Split at"', 'combobox "Part"', `button "${start}"`,
    ]) {
      assert.ok(heard.includes(expected), `${expected} is missing in\n${heard.filter((line) => !/Text|generic|none/.test(line)).join("\n")}`);
    }
    // the coloured copy of the text is not read a second time
    assert.ok(!heard.some((line) => line === 'StaticText "services"'));
    const hears = (expected) => untilText(tab, "#status", expected);
    await hears(`compose.yml: ${start}.`);
    await type(tab, "whole", "volumes:\n  data:\n", "volumes:\n  data:\n  logs:\n");
    await hears("compose.yml: 1 line changed, 1 added, 33 stay exactly as they are.");
    await mark(tab, "whole", "image: postgres");
    await tab.keyboard.press("ArrowDown");
    await hears("db.yml.");
    await type(tab, "whole", "name: shop", "name: 'shop");
    await hears(/^Line 1: The quote/);
    await type(tab, "whole", "name: 'shop", "name: shop");
    await hears("compose.yml: 1 line changed, 1 added, 33 stay exactly as they are.");
    await drop(tab, [["a.yml", "a: 1\nb: 2\n"]]);
    await hears("a.yml: 2 parts.");
    await drop(tab, [["b.yml", "only words\n"]]);
    await hears(/this is a single value/);
    await type(tab, "whole", "only", "a: 1 #");
    await hears("b.yml: 1 line changed.");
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
          assert.deepEqual(await lowContrast(tab), [], state);
        };
        await check("start");
        await tab.click("#traps");
        await untilPart(tab, "migrate.yml");
        await check("trap");
        await type(tab, "part", "build: .", "build: '.");
        await untilText(tab, "#cause", /Repair it$/);
        await check("broken part");
        await showFile(tab, "broken.yml");
        await untilText(tab, "#cause", /^line 11 .*Repair it$/);
        await check("broken");
        assert.deepEqual(await outside(tab), []);
        if (isPhone) {
          const small = await tab.$$eval("button, select, header a", (all) => all.filter((one) => one.checkVisibility() && one.offsetHeight < 44).map((one) => one.textContent));
          assert.deepEqual(small, []);
          assert.equal(await tab.$eval("#whole textarea", (field) => getComputedStyle(field).fontSize), "16px");
        }
      }, { scheme, ...size });
    }
  }

  page("the bar shows the whole name of the first file on a small phone", async (tab) => {
    const isCut = (selector) => tab.$eval(selector, (name) => name.scrollWidth > name.clientWidth);
    assert.deepEqual([await isCut("#file b"), await isCut("#names b")], [false, false]);
    assert.equal(await tab.$eval("#changes span", (words) => words.innerText), "1 changed");
    const [height, below] = await tab.$eval("#changes", (button) => [button.offsetHeight, button.children[1].getBoundingClientRect().top - button.getBoundingClientRect().bottom]);
    assert.equal(height, 44);
    assert.ok(below >= 0, `the rest of the sentence is ${below}px below the button`);
    assert.deepEqual(await outside(tab), []);
    // without the font of the website the words can be wider
  }, { width: process.env.SITE ? 360 : 412, height: 740, isPhone: true });

  page("the number of changed lines is never cut, and the name of the file gives way", async (tab) => {
    await drop(tab, [["docker-compose.production.yml", `services:\n  elasticsearch:\n    image: a\n    tty: true\n  kibana:\n    image: b\n`]]);
    await untilPart(tab, "elasticsearch.yml");
    await type(tab, "part", "image: a", "image: b");
    await untilText(tab, "#changes", /^1 line changed/);
    for (const width of [360, 390, 600, 650, 768, 800, 820, 1000, 1024, 1300]) {
      await tab.setViewport({ width, height: 900 });
      // the new width counts only after the next picture
      await tab.evaluate(() => new Promise((done) => requestAnimationFrame(() => requestAnimationFrame(done))));
      const [name, copy, changes, first] = await tab.$$eval("#file, #copy, #changes, #changes > :first-child", (all) => all.map((one) => one.getBoundingClientRect()).map(({ left, right }) => [Math.round(left), Math.round(right)]));
      assert.ok(name[1] - name[0] > 50 && copy[1] < changes[0] && changes[0] <= first[0] && first[1] <= changes[1], `${width}: ${[name, copy, changes, first].join(" ")}`);
      assert.deepEqual(await outside(tab), [], String(width));
    }
  });

  page("a zoomed page keeps its header and its commands, and only a phone goes without them", async (tab) => {
    const seen = async () => tab.$$eval("header, #copy, #command", (all) => all.filter((one) => one.checkVisibility()).map((one) => one.id || one.localName));
    await tab.setViewport({ width: 650, height: 450 });
    assert.deepEqual(await seen(), ["header", "copy", "command"]);
    assert.ok(await tab.evaluate(() => document.querySelector("#command div").getBoundingClientRect().bottom <= document.documentElement.scrollHeight && document.querySelector("#command").scrollHeight <= document.querySelector("#command").offsetHeight));
    await tab.setViewport({ width: 390, height: 844, isMobile: true, hasTouch: true });
    assert.deepEqual(await seen(), ["header", "copy"]);
    await tab.setViewport({ width: 390, height: 420, isMobile: true, hasTouch: true });
    assert.deepEqual(await seen(), ["copy"]);
  });

  for (const [name, letters] of [["", 16], [", with large letters", 32]]) {
    page(`the page fits on the smallest phone${name}`, async (tab) => {
      assert.deepEqual(await outside(tab), []);
      const long = "services:\n  elasticsearch:\n    image: a\n    tty: true\n  kibana:\n    image: b\n";
      await drop(tab, [["docker-compose.production.yml", long]]);
      await untilPart(tab, "elasticsearch.yml");
      await type(tab, "part", "image: a", "image: b");
      await untilText(tab, "#changes", /^1 line changed/);
      assert.deepEqual(await outside(tab), []);
      assert.ok((await tab.$$eval(".editor", (all) => all.map((one) => one.clientHeight / one.querySelector(".line").offsetHeight))).every((lines) => lines >= 3));
    }, { width: 320, height: 640, isPhone: true, browser: [`--blink-settings=defaultFontSize=${letters}`] });
  }

  page("above the keyboard of a phone, the changed line can be seen in both texts", async (tab) => {
    const isSeen = (selector) =>
      tab.$eval(selector, (line) => {
        const [one, box] = [line, line.closest(".editor")].map((found) => found.getBoundingClientRect());
        return one.top >= box.top && one.bottom <= Math.min(box.bottom, innerHeight);
      });
    await tab.select("#names select", "db.yml");
    await untilPart(tab, "db.yml");
    await mark(tab, "part", "17");
    await tab.setViewport({ width: 390, height: 420, isMobile: true, hasTouch: true, deviceScaleFactor: 2 });
    await tab.keyboard.type("18");
    await until(tab, async () => (await changed(tab))[0], /26/);
    await until(tab, async () => [await isSeen("#whole .line.changed:not(:nth-child(5))"), await isSeen("#part .line.changed")], [true, true]);
    // a finger on another part opens it without the keyboard
    await tab.evaluate(() => document.activeElement.blur());
    await tab.$eval("#whole", (box) => box.scrollTo(0, 0));
    const { x, y } = await tab.$eval("#whole textarea", (field) => field.getBoundingClientRect().toJSON());
    await tab.touchscreen.tap(x + 100, y + 24 * 3.5);
    await untilPart(tab, "web.yml");
    assert.equal(await tab.evaluate(() => document.activeElement === document.body), true);
  }, { width: 390, height: 844, isPhone: true });

  page("the choice of the website between light and dark counts here too", async (tab) => {
    const ground = () => tab.evaluate(() => getComputedStyle(document.body).backgroundColor);
    assert.equal(await ground(), "rgb(255, 255, 255)");
    await tab.evaluate(() => localStorage.setItem("starlight-theme", "dark"));
    await tab.reload();
    assert.equal(await ground(), "rgb(29, 31, 33)");
  });

  test("the page says so if a part of it is missing", async () => {
    const copy = await mkdtemp(join(process.env.PROFILES ?? tmpdir(), "without-worker-"));
    await cp(folder, copy, { recursive: true });
    await rm(join(copy, "worker.js"));
    const server = await serve(copy);
    const { browser, stop } = await launch();
    try {
      const tab = await browser.newPage();
      await tab.setRequestInterception(true);
      // the library comes after the worker has failed
      tab.on("request", (request) => setTimeout(() => request.continue(), request.url().endsWith(".wasm") ? 1500 : 0));
      await tab.goto(server.address);
      await untilText(tab, "#notice", /^The page could not be loaded completely/);
      assert.equal(await isHidden(tab, "#busy"), true);
    } finally {
      await stop();
      server.stop();
      await rm(copy, { recursive: true });
    }
  });

  page("the two numbers can be clicked while the next file is read", async (tab) => {
    await tab.evaluate(() => {
      const list = document.querySelector("#file select");
      list.value = [...list.options].find((one) => one.textContent === "kubernetes.yml").value;
      list.dispatchEvent(new Event("change", { bubbles: true }));
      document.querySelector("#changes").click();
      document.querySelector("#traps").click();
    });
    await untilPart(tab, "configmap-shop.yml");
  });

  test("a link that comes before the first file is opened after it", async () => {
    const { browser, stop } = await launch();
    try {
      for (const [link, expected, notice] of [[linkOf({ name: "a.yml", text: "a: 1\n" }), "a: 1\n", ""], ["damaged", /^name: shop/, "This link is not complete. Ask for it again."]]) {
        const tab = await browser.newPage();
        const mistakes = [];
        tab.on("pageerror", (error) => mistakes.push(String(error)));
        await tab.setRequestInterception(true);
        let held;
        tab.on("request", (request) => (request.url().endsWith("compose.yml") ? (held = request) : request.continue()));
        await tab.goto(server.address, { waitUntil: "domcontentloaded" });
        await until(tab, async () => Boolean(held), true);
        await tab.evaluate((link) => (location.hash = link), link);
        await held.continue();
        await untilValue(tab, "whole", expected);
        await untilText(tab, "#notice", notice);
        assert.deepEqual(mistakes, []);
      }
    } finally {
      await stop();
    }
  });

  test("the text can be read before the library is there, and without JavaScript", async () => {
    const { browser, stop } = await launch();
    try {
      const tab = await browser.newPage();
      await tab.setRequestInterception(true);
      let held;
      tab.on("request", (request) => (request.url().endsWith(".wasm") ? (held = request) : request.continue()));
      await tab.goto(server.address, { waitUntil: "domcontentloaded" });
      await untilValue(tab, "whole", /^name: shop/);
      await until(tab, () => isHidden(tab, "#busy"), false);
      await type(tab, "whole", "name: shop", "name: store");
      await held.continue();
      await untilText(tab, "#changes", "2 lines changed, 32 stay exactly as they are");
      await until(tab, () => isHidden(tab, "#busy"), true);

      const plain = await browser.newPage();
      await plain.setJavaScriptEnabled(false);
      await plain.goto(server.address);
      assert.match(await plain.evaluate(() => document.body.innerText), /^confq\n[^]*confq playground\s+The playground needs JavaScript\. The docs show the same in a terminal\.\s*$/);
      assert.equal(await isHidden(plain, "#open"), true);
    } finally {
      await stop();
    }
  });
});

/** The lines of the file that the note lies on. */
const covered = (tab) =>
  tab.evaluate(() => {
    const note = document.querySelector("#whole .note").getBoundingClientRect();
    const lies = (one) => one.bottom > note.top + 1 && one.top < note.bottom - 1 && one.right > note.left && one.left < note.right;
    return [...document.querySelectorAll("#whole .line > *, #whole .name span")].filter((one) => lies(one.getBoundingClientRect())).map((one) => one.textContent);
  });

/** What does not fit into the width of the screen, or lies on something else in its row. */
const outside = (tab) =>
  tab.evaluate((width) => {
    const all = [...document.querySelectorAll("header a, .bar button, .bar .pick, #cause *")].filter((one) => one.checkVisibility());
    const boxes = all.map((one) => one.getBoundingClientRect());
    const covers = (one, two) => one.right > two.left + 1 && two.right > one.left + 1 && one.bottom > two.top + 1 && two.bottom > one.top + 1;
    const isBad = (one, i) => boxes[i].right > width || (!one.closest("#cause") && boxes.some((box, j) => j !== i && !all[j].closest("#cause") && covers(box, boxes[i])));
    return [...all.filter(isBad).map((one) => one.textContent), ...(document.documentElement.scrollWidth > width ? ["the page"] : [])];
  }, tab.viewport().width);

/** The coloured letters are behind the field, where axe does not look. WCAG asks for 4.5. */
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
    for (const found of document.querySelectorAll(".line, .line *, .number, .name span, .note *, .bar *, #cause *, #command *")) {
      const [one, two] = [light(read(getComputedStyle(found).color).slice(0, 3)), light(behind(found))];
      const contrast = (Math.max(one, two) + 0.05) / (Math.min(one, two) + 0.05);
      if (contrast < 4.5) low.add(`${found.className || found.localName} ${contrast.toFixed(2)}`);
    }
    return [...low];
  });
