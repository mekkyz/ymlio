// The built library without a browser.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { test } from "node:test";
import { deflateRawSync } from "node:zlib";
import { folder, script } from "./browser.js";

const { Library } = await script("library.js");
const { pack, unpack } = await script("link.js");

const library = await Library.from(await readFile(join(folder, "confq.wasm")));
const example = (name) => readFile(join(folder, "examples", `${name}.yml`), "utf8");

test("the library cannot reach anything outside", async () => {
  const module = await WebAssembly.compile(await readFile(join(folder, "confq.wasm")));
  assert.deepEqual(WebAssembly.Module.imports(module), []);
});

test("unchanged parts give the same file", async () => {
  for (const [name, wanted, at, count] of [["compose", undefined, "services", 4], ["compose", "", "", 3], ["kubernetes", undefined, "", 3]]) {
    const text = await example(name);
    const { files, broken, at: found } = library.look(text, `${name}.yml`, text, wanted);
    assert.deepEqual([broken, found, files.length], [null, at, count]);
    const back = library.putBack(text, text, at, files);
    assert.deepEqual([back.text, back.change], [text, null]);
  }
});

test("a changed part changes one line, and the places in it are right", async () => {
  const text = await example("compose");
  const { files } = library.look(text, "compose.yml", text);
  files[1].text = files[1].text.replace("@db/shop", "@db/🎉");
  files[3].text = files[3].text.replace("postgres:17", "postgres:18");
  const back = library.putBack(text, text, "services", files);
  assert.equal(back.text, text.replace("@db/shop", "@db/🎉").replace("postgres:17", "postgres:18"));
  assert.equal(back.change.summary, "2 lines changed, 32 stay exactly as they are");
  const pieces = back.change.new.flatMap(([, pieces]) => pieces.map(([start, end]) => back.text.slice(start, end)));
  assert.deepEqual(pieces, ["🎉", "18"]);
  assert.deepEqual(back.change.new.map(([line, , was]) => [line, was]), [[16, "postgres://shop:shop@db/shop"], [26, "postgres:17"]]);
  assert.deepEqual(back.findings.map(({ start, end }) => back.text.slice(start, end)), ["3.10"]);
});

test("the lines of each part are the ones it was made of", async () => {
  for (const name of ["compose", "kubernetes"]) {
    const text = await example(name);
    const all = text.split("\n");
    for (const { lines: [first, last], text: part } of library.look(text, "a.yml", text).files) {
      const words = (lines) => lines.map((line) => line.trim()).filter(Boolean);
      const [found, expected] = [words(all.slice(first - 1, last)), words(part.split("\n"))];
      assert.deepEqual(found.slice(-expected.length), expected);
      assert.ok(found.length - expected.length <= 1);
    }
  }
});

test("the broken example has a repair that can be read", async () => {
  const text = await example("broken");
  assert.equal(library.look(text, "release.yml", text).broken.line, 11);
  const [best] = library.repairs(text);
  assert.equal(best.causes[0].line, 11);
  assert.equal(library.look(best.text, "release.yml", text).broken, null);
});

test("colours cover every letter only once and in order", async () => {
  for (const name of ["compose", "kubernetes", "broken"]) {
    const text = await example(name);
    const { colours } = library.look(text, "a.yml", text);
    for (let i = 0; i < colours.length; i += 3) {
      assert.ok(colours[i] < colours[i + 1]);
      assert.ok(i === 0 || colours[i] >= colours[i - 2]);
    }
  }
});

test("the worker starts a new library after a crash", async () => {
  const start = Library.from;
  const answers = [];
  let count = 0;
  Library.from = (bytes) => {
    count++;
    return start(bytes);
  };
  Object.assign(globalThis, { onmessage: null, postMessage: (answer) => answers.push(answer) });
  await script("worker.js");
  const ask = (kind, ...texts) => globalThis.onmessage({ data: { id: answers.length, kind, texts } });
  await ask("start", await readFile(join(folder, "confq.wasm")));
  await ask("nothing");
  await ask("part", "a: 1\n", "a: 2\n");
  assert.equal(count, 2);
  assert.match(answers[1].error, /not a function/);
  assert.equal(answers[2].answer.change.new.length, 1);
});

test("a link that somebody has made up is not taken", async () => {
  const good = { name: "a.yml", text: "a: 1\n", before: "a: 2\n", at: "", part: "a.yml" };
  assert.deepEqual(await unpack(await pack(good)), good);
  assert.deepEqual(await unpack(await pack({ name: "a.yml", text: "a: 1\n" })), { name: "a.yml", text: "a: 1\n", before: undefined, at: undefined, part: undefined });
  const long = "a".repeat(1_000_001);
  for (const wrong of [{ name: 1 }, { name: "a".repeat(256) }, { text: undefined }, { text: long }, { before: 1 }, { before: long }, { at: { toString: 1 } }, { at: long }, { part: ["a"] }]) {
    assert.equal(await unpack(await pack({ ...good, ...wrong })), null, Object.keys(wrong)[0]);
  }
  for (const wrong of ["", "x", "damaged", "a".repeat(17_000)]) assert.equal(await unpack(wrong), null);
  const large = { ...good, text: Array.from({ length: 9000 }, (_, i) => (i * 104729) % 1299709).join() };
  assert.equal(await pack(large), null);
  assert.equal(await unpack(deflateRawSync(JSON.stringify(large)).toString("base64url")), null);
});
