// The built library without a browser.
import assert from "node:assert/strict";
import { readFile } from "node:fs/promises";
import { join } from "node:path";
import { test } from "node:test";
import { Library } from "../library.js";
import { folder } from "./browser.js";

const library = await Library.from(await readFile(join(folder, "ymlio.wasm")));
const example = (name) => readFile(join(folder, "examples", `${name}.yml`), "utf8");

test("the library cannot reach anything outside", async () => {
  const module = await WebAssembly.compile(await readFile(join(folder, "ymlio.wasm")));
  assert.deepEqual(WebAssembly.Module.imports(module), []);
});

test("unchanged parts give the same file", async () => {
  for (const [name, at, count] of [["compose", "services", 3], ["compose", "", 4], ["kubernetes", "", 3]]) {
    const text = await example(name);
    const { files, broken } = library.look(text, `${name}.yml`, at);
    assert.equal(broken, null);
    assert.equal(files.length, count);
    const back = library.putBack(text, at, files);
    assert.equal(back.text, text);
    assert.deepEqual(back.changed, []);
  }
});

test("a changed part changes one line, and the places in it are right", async () => {
  const text = await example("compose");
  const { files } = library.look(text, "compose.yml", "services");
  files[1].text = files[1].text.replace("3.9", "4.0 🎉").replace("at 9.", "at 10.");
  const back = library.putBack(text, "services", files);
  assert.equal(back.text, text.replace("3.9", "4.0 🎉").replace("at 9.", "at 10."));
  assert.equal(back.summary, "2 lines changed, 42 stay exactly as they are");
  const pieces = back.changed.flatMap(([, pieces]) => pieces.map(([start, end]) => back.text.slice(start, end)));
  assert.deepEqual(pieces, ["4.0 🎉", "10"]);
  assert.deepEqual(back.findings.map(({ start, end }) => back.text.slice(start, end)), ["no", "3.10"]);
});

test("the broken example has a repair that can be read", async () => {
  const text = await example("broken");
  assert.equal(library.look(text, "release.yml", "").broken.line, 13);
  const [best] = library.repairs(text);
  assert.equal(best.causes[0].line, 13);
  assert.equal(library.look(best.text, "release.yml", "").broken, null);
});

test("colours cover every letter only once and in order", async () => {
  for (const name of ["compose", "kubernetes", "broken"]) {
    const { colours } = library.look(await example(name), "a.yml", "");
    for (let i = 0; i < colours.length; i += 3) {
      assert.ok(colours[i] < colours[i + 1]);
      assert.ok(i === 0 || colours[i] >= colours[i - 2]);
    }
  }
});
