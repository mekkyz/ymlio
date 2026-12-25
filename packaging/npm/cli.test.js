// Installs target/debug/confq with its module from the npm packages.
// Usage: cargo build && npm ci --prefix packaging/npm --ignore-scripts && node --test packaging/npm/cli.test.js
"use strict";

const assert = require("node:assert/strict");
const { spawnSync } = require("node:child_process");
const fs = require("node:fs");
const { createRequire } = require("node:module");
const os = require("node:os");
const path = require("node:path");
const { after, beforeEach, test } = require("node:test");
const { pathToFileURL } = require("node:url");
const { inspect } = require("node:util");
const vm = require("node:vm");

const ROOT = path.resolve(__dirname, "../..");
const IS_WINDOWS = process.platform === "win32";
const PROGRAM = IS_WINDOWS ? "confq.exe" : "confq";
const SYSTEM = `${process.platform}-${process.arch}`;
const WORK = fs.realpathSync(fs.mkdtempSync(path.join(os.tmpdir(), "confq-")));
// not above the folders of the tests, because Node looks there too
const MODULES = path.join(WORK, "site/node_modules");
const VERSION = /^version = "(.*)"$/m.exec(fs.readFileSync(path.join(ROOT, "Cargo.toml"), "utf8"))[1];

const packed = spawnSync(IS_WINDOWS ? "python" : "python3", ["-", ROOT, VERSION, PROGRAM, path.join(MODULES, "@confq")], {
  input: `
import pathlib, sys
root, version, program, output = sys.argv[1:]
sys.dont_write_bytecode = True
sys.path.insert(0, root + "/packaging")
import registries
# only a release writes the right file
registries.LICENSE_FILES["THIRD-PARTY-LICENSES"] = registries.ROOT / "LICENSE"
data = pathlib.Path(root, "target/debug", program).read_bytes()
target = next(name for name, (system, chip, _) in registries.TARGETS.items() if f"{system}-{chip}" == "${SYSTEM}")
registries.npm(version, {target: (program, data)}, pathlib.Path(output))
`,
  encoding: "utf8",
});
assert.equal(packed.status, 0, packed.stderr);
const confq = require(path.join(MODULES, "@confq/cli"));

const COMPOSE = `\
# demo
services:
  web:
    image: nginx:1.27 # the page
    replicas: 3
  db:
    image: postgres
`;
const STREAM = "kind: Deployment\nmetadata: {name: web}\nreplicas: 1\n---\nkind: Service\nmetadata: {name: web}\nreplicas: 2\n";

let folder;
beforeEach(() => {
  folder = fs.mkdtempSync(path.join(WORK, "test-"));
  process.chdir(folder);
});
after(() => {
  process.chdir(os.tmpdir());
  fs.rmSync(WORK, { recursive: true, force: true, maxRetries: 5 });
});

function write(name, content, mode) {
  const file = path.join(folder, name);
  fs.mkdirSync(path.dirname(file), { recursive: true });
  fs.writeFileSync(file, content, { mode });
  return file;
}

const read = (name) => fs.readFileSync(path.join(folder, name), "utf8");

/** The error of a call. It names no flag and none of the values that are a password here. */
function stops(kind, action) {
  let caught;
  assert.throws(action, (error) => ((caught = error), true));
  assert.equal(caught.constructor.name, kind.name, caught.stack);
  assert.doesNotMatch(inspect(caught), / --|hunter2|=True/);
  return caught;
}

test("a script changes a file", () => {
  write("compose.yml", COMPOSE);
  const doc = confq.open("compose.yml");
  doc.set("services.web.image", "nginx:1.29");
  doc.set("services.web.replicas", 4);
  doc.set("services[*].restart", "no");
  doc.delete("services.db.image");
  assert.equal(read("compose.yml"), COMPOSE);
  doc.save();
  const expected = COMPOSE.replace("1.27", "1.29")
    .replace("3\n", '4\n    restart: "no"\n')
    .replace("image: postgres", 'restart: "no"');
  assert.deepEqual([doc.text, read("compose.yml")], [expected, expected]);
});

test("open takes a name and a URL, and keeps the errors of Node", () => {
  const file = write("compose #1.yml", COMPOSE);
  assert.equal(confq.open(pathToFileURL(file)).text, COMPOSE);
  assert.throws(() => confq.open("nothing.yml"), { code: "ENOENT" });
  for (const text of ["a: hunter2\n", "a: hunter2\n".repeat(1000)]) {
    assert.match(stops(TypeError, () => confq.open(text)).message, /new confq\.Config\(text\)/);
  }
  for (const wrong of [undefined, 0, Buffer.from(file)]) {
    assert.throws(() => confq.open(wrong), { code: "ERR_INVALID_ARG_TYPE" });
  }
});

test("a text and bytes stay as they are", () => {
  for (const text of ["a: 1\r\nä: '\u2028 \u{1f600}'\r\n", "\ufeffa: 1", ""]) {
    const inside = Buffer.from(`xx${text}xx`).subarray(2, -2);
    const foreign = vm.runInNewContext("new Uint8Array(length)", { length: inside.length });
    foreign.set(inside);
    for (const content of [text, Buffer.from(text), new Uint8Array(inside), inside, foreign]) {
      assert.equal(new confq.Config(content).text, text);
    }
  }
});

test("get and paths", () => {
  const doc = new confq.Config(COMPOSE);
  assert.equal(doc.get("services.web.replicas"), 3);
  assert.deepEqual(doc.get("services.db"), { image: "postgres" });
  assert.deepEqual(doc.paths("services.web")[1], { path: "services.web.replicas", value: 3, line: 5, document: "1" });
  assert.deepEqual(
    doc.paths("[**].image").map((entry) => entry.path),
    ["services.web.image", "services.db.image"],
  );
  assert.equal(doc.paths().length, 3);
});

test("values of JavaScript and their text", () => {
  const list = "[.inf, -.inf, .nan, 0x1F, 2026-01-02, 9007199254740993, '\\0NaN', \"\\0NaN\"]";
  const doc = new confq.Config(`a: 1.10\nb: no\nc: False\nd:\ne: ${list}\nf: |\n  x\n  \\ty\ng: 1.0\nh: '1'\n`);
  for (const [name, value, source] of [
    ["a", 1.1, "1.10"],
    ["b", "no", "no"],
    ["c", false, "False"],
    ["d", null, ""],
    ["e", [Infinity, -Infinity, NaN, 31, "2026-01-02", 9007199254740993n, "\\0NaN", "\0NaN"], list],
    ["f", "x\n\\ty\n", "|\n  x\n  \\ty\n"],
    ["g", 1, "1.0"],
    ["h", "1", "'1'"],
  ]) {
    assert.deepEqual([doc.get(name), doc.source(name)], [value, source]);
  }
  assert.deepEqual(
    doc.paths("e").map((entry) => entry.value),
    doc.get("e"),
  );
  const before = doc.text;
  for (const name of ["a", "c", "d", "e[3]", "e[4]", "e[5]", "f", "g", "h"]) doc.set(name, doc.get(name));
  assert.deepEqual([doc.text, doc.notes], [before, []]);
  for (const name of ["a", "e", "f", "g", "h"]) {
    doc.set("copy", doc.source(name), { parse: true });
    assert.deepEqual([doc.get("copy"), doc.source("copy")], [doc.get(name), doc.source(name)]);
  }
});

test("a path can be a list of keys", () => {
  const doc = new confq.Config("a.b:\n  x y: [1, 2]\n");
  assert.deepEqual([doc.get(["a.b", "x y", 1]), doc.source(["a.b", "x y"])], [2, "[1, 2]"]);
  assert.deepEqual([doc.get([]), doc.paths(["a.b"]).length], [{ "a.b": { "x y": [1, 2] } }, 2]);
  assert.equal(doc.get(["a.b", "[*]"], { default: "none" }), "none");
  doc.set(["a.b", "x y", 0], 3);
  doc.set(["a.b", "c.d"], "e");
  doc.delete(["a.b", "x y", 1]);
  assert.equal(doc.text, "a.b:\n  x y: [3]\n  c.d: e\n");
});

test("assign is like Object.assign", () => {
  const text = "a:\n  b: 1.10 # one\n  c: {d: 'x'}  # two\n  e: [1.0]\n";
  const doc = new confq.Config(text);
  const whole = doc.get("a");
  doc.assign("a", whole);
  assert.deepEqual([doc.text, doc.notes], [text, []]);
  Object.assign(whole, { b: 2, f: "3.10" });
  doc.assign(["a"], whole);
  assert.equal(doc.text, `${text.replace("1.10", "2")}  f: "3.10"\n`);
  assert.deepEqual(doc.get("a"), whole);
  const before = doc.text;
  assert.equal(stops(confq.ConfqError, () => doc.assign("a", { b: 3, e: "x" })).code, "other-type");
  stops(confq.MissingError, () => doc.assign("x.y", { z: 1 }));
  for (const wrong of [undefined, null, [["b", 3]], "b", new Map([["b", 3]]), { b: undefined }]) {
    stops(TypeError, () => doc.assign("a", wrong));
  }
  assert.match(stops(TypeError, () => doc.assign("a", { b: "3" }, { parse: true })).message, /takes only options/);
  assert.equal(doc.text, before);
  doc.assign("a", { e: "x" }, { changeType: true });
  doc.assign("x.y", { z: 1 }, { create: true });
  assert.deepEqual([doc.get("a.e"), doc.get("x")], ["x", { y: { z: 1 } }]);
  const stream = new confq.Config(STREAM);
  stream.assign("", { replicas: 7 }, { document: 2 });
  assert.equal(stream.get("replicas", { document: 2 }), 7);
});

test("the top of a Markdown page", () => {
  write("page.md", "---\ntitle: Hello\n---\n# Hello\n\na: {\n");
  const doc = confq.open("page.md");
  doc.set("title", `${doc.get("title")} you`);
  doc.save();
  assert.equal(read("page.md"), "---\ntitle: Hello you\n---\n# Hello\n\na: {\n");
});

test("a key with the name of something in JavaScript", () => {
  const doc = new confq.Config('__proto__: {x: .nan}\nconstructor: 1\n"\\0": 2\n');
  const value = doc.get("");
  assert.deepEqual(Object.keys(value), ["__proto__", "constructor", "\0"]);
  assert.deepEqual([value["__proto__"].x, {}.x], [NaN, undefined]);
  const other = new confq.Config("a: 1\n");
  other.set("b", { ["__proto__"]: 1, toString: "x" });
  assert.equal(other.text, "a: 1\nb:\n  __proto__: 1\n  toString: x\n");
});

test("a default for what is not there", () => {
  const doc = new confq.Config("a: {b: null}\nc: {{ x }}\n");
  assert.equal(doc.get("a.x", { default: "y" }), "y");
  assert.equal(doc.get("a.x", { default: undefined }), undefined);
  assert.equal(doc.get("a.b", { default: "y" }), null);
  stops(confq.MissingError, () => doc.get("a.x"));
  stops(confq.ConfqError, () => doc.get("a[", { default: "y" }));
  // only the template knows if it is there
  stops(confq.ConfqError, () => doc.get("c.x", { default: "y" }));
});

test("wrong arguments, which JavaScript would ignore", () => {
  for (const text of [undefined, null, 5, new URL("file:///a.yml"), [97], "compose.yml", "../k8s/web 1.yaml", "C:\\a\\package.json"]) {
    assert.match(stops(TypeError, () => new confq.Config(text)).message, /confq\.open/);
  }
  for (const [text, value] of [
    ["a.yml\n", "a.yml"],
    [Buffer.from("a.yml"), "a.yml"],
    ["- a.yml", ["a.yml"]],
    ["file: a.yml", { file: "a.yml" }],
    ["a: 1\n# see a.yml", { a: 1 }],
    ["# see a.yml", null],
  ]) {
    assert.deepEqual(new confq.Config(text).get("", { default: null }), value);
  }
  write("a.yml", "a: 1\n");
  for (const wrong of [() => confq.open("a.yml", "utf8"), () => ["a.yml"].map(confq.open)]) {
    assert.match(stops(TypeError, wrong).message, /only a file/);
  }
  const doc = confq.open("a.yml");
  for (const wrong of [
    () => doc.set("a", 2, { craete: true }),
    () => doc.set("a", 2, true),
    () => doc.set("a", 2, null),
    () => doc.set("a", 2, [1]),
    () => doc.get("b", "a default"),
    () => doc.get("b", { create: true }),
    () => doc.delete("a", "b"),
    () => doc.source("a", 2),
    () => doc.paths("a", new Map()),
  ]) {
    assert.match(stops(TypeError, wrong).message, /takes only options/);
  }
  assert.match(stops(TypeError, () => doc.set("a", 2, { parse: true })).message, /a string as YAML/);
  assert.match(stops(TypeError, () => doc.save("b.yml")).message, /doc\.text/);
  for (const wrong of [
    () => doc.get(5),
    () => doc.source(),
    () => doc.paths(null),
    () => doc.delete(["a", 1.5]),
    () => doc.delete(["a", ["b"]]),
    () => doc.set(undefined, 1),
    () => doc.set(["a", undefined], 1),
  ]) {
    assert.match(stops(TypeError, wrong).message, /a path is a string/);
  }
  assert.equal(doc.text, "a: 1\n");
  doc.set("b.c", 1, { create: true, document: undefined });
  doc.set("b.c", 2, { create: undefined, document: null });
  assert.equal(doc.text, "a: 1\nb:\n  c: 2\n");
});

test("one of several documents", () => {
  for (const [document, value] of [
    [1, 1],
    ["Deployment/web", 1],
    [2, 2],
  ]) {
    const doc = new confq.Config(STREAM);
    assert.equal(doc.get("replicas", { document }), value);
    assert.equal(doc.source("replicas", { document }), String(value));
    assert.deepEqual(
      doc.paths("replicas", { document }).map((entry) => entry.value),
      [value],
    );
    doc.set("replicas", 7, { document });
    assert.equal(doc.text, STREAM.replace(`replicas: ${value}`, "replicas: 7"));
    doc.delete("replicas", { document });
    assert.equal(doc.text, STREAM.replace(`replicas: ${value}\n`, ""));
  }
  const problem = stops(confq.ConfqError, () => new confq.Config(STREAM).get("kind"));
  assert.match(problem.message, /\{ document: 1 \}/);
});

test("create, changeType and parse", () => {
  const doc = new confq.Config(COMPOSE);
  const missing = stops(confq.MissingError, () => doc.set("services.cache.image", "redis"));
  assert.match(missing.message, /\{ create: true \}/);
  doc.set("services.cache.image", "redis", { create: true });
  const other = stops(confq.ConfqError, () => doc.set("services.web.replicas", "4"));
  assert.match(other.message, /\{ changeType: true \}/);
  doc.set("services.web.replicas", "4", { parse: true });
  assert.equal(doc.text, `${COMPOSE.replace("3", "4")}  cache:\n    image: redis\n`);
  doc.set("services.web.replicas", "4", { changeType: true });
  doc.set("services.cache", null, { changeType: true });
  assert.equal(doc.text, `${COMPOSE.replace("3", '"4"')}  cache: null\n`);
});

test("a broken text is a problem at once", () => {
  for (const [content, line] of [
    ['a: 1\nb: "hunter2\n', 2],
    [Buffer.from("a: 1\nb: hunter2 \xe4\n", "latin1"), 2],
    [Buffer.from("a: 1\n\n# \xef", "latin1"), 3],
  ]) {
    assert.equal(stops(confq.ConfqError, () => new confq.Config(content)).line, line);
  }
  write("a.yml", "a: 1\nb: [hunter2\n");
  assert.equal(stops(confq.ConfqError, () => confq.open("a.yml")).message, "a.yml: this is not valid YAML (line 2)");
});

test("a change that stops leaves the ones before it", () => {
  const doc = new confq.Config(COMPOSE);
  doc.set("services.web.replicas", 4);
  const problem = stops(confq.MissingError, () => doc.delete("services.web.hunter"));
  assert.deepEqual([problem.line, doc.text], [4, COMPOSE.replace("3", "4")]);
  assert.ok(problem instanceof confq.ConfqError && problem instanceof Error);
  assert.match(String(problem), /^MissingError: /);
});

test("notes since open", () => {
  write("a.yml", "a: 1\n# hunter2\n\nb: 2\n");
  const doc = confq.open("a.yml");
  assert.deepEqual(doc.notes, []);
  doc.delete("a");
  doc.set("c", "x");
  assert.deepEqual(doc.notes, [
    { message: "a.yml: the comment below a goes with it", line: 2 },
    { message: "a.yml: c is a new key", line: null },
  ]);
});

test("no value is in the log of a document", () => {
  const doc = new confq.Config("a: hunter2\n");
  assert.doesNotMatch(`${inspect(doc, { showHidden: true, depth: 9 })} ${JSON.stringify(doc)}`, /hunter2/);
  // but whoever wants a text gets the right one
  assert.equal(`${doc}`, doc.text);
});

test("save keeps every other byte and can be called again", () => {
  write("a.yml", "\ufeff# ä\r\na: 1  # one\r\n\r\nb: 'x'");
  const doc = confq.open("a.yml");
  for (const value of [2, 3]) {
    doc.set("a", value);
    doc.save();
    assert.equal(read("a.yml"), `\ufeff# ä\r\na: ${value}  # one\r\n\r\nb: 'x'`);
  }
});

test("save never writes over the work of somebody else", () => {
  write("a.yml", "a: 1\n");
  const doc = confq.open("a.yml");
  doc.set("a", 2);
  write("a.yml", "a: 5\n");
  assert.match(stops(confq.ConfqError, () => doc.save()).message, /changed in the meantime/);
  assert.equal(read("a.yml"), "a: 5\n");
});

test("save finds the file from another folder", () => {
  for (const name of ["a.yml", "other/a.yml"]) write(name, "a: 1\n");
  const doc = confq.open("a.yml");
  doc.set("a", 2);
  process.chdir("other");
  doc.save();
  assert.deepEqual([read("a.yml"), read("other/a.yml")], ["a: 2\n", "a: 1\n"]);
});

test("dots behind a link", { skip: IS_WINDOWS && "not everybody can make a link there" }, () => {
  for (const name of ["a.yml", "far/a.yml", "far/away/b.yml"]) write(name, "a: 1\n");
  fs.symlinkSync(path.join(folder, "far/away"), path.join(folder, "link"));
  const doc = confq.open("link/../a.yml");
  doc.set("a", 2);
  doc.save();
  assert.deepEqual([read("a.yml"), read("far/a.yml")], ["a: 1\n", "a: 2\n"]);
});

test("a document without a file", () => {
  assert.match(stops(confq.ConfqError, () => new confq.Config("a: 1\n").save()).message, /write doc\.text/);
});

test("a large file and a name with an emoji", () => {
  const text = `a: 1\nb: |\n${"  hunter \u{1f600}\n".repeat(200_000)}`;
  write("\u{1f600} ä.yml", text);
  const doc = confq.open("\u{1f600} ä.yml");
  doc.set("a", 2);
  doc.save();
  assert.ok(read("\u{1f600} ä.yml") === text.replace("1", "2"));
});

test("the type decides", () => {
  const shared = { x: 1 };
  for (const [value, expected] of [
    ["nginx:1.29", "nginx:1.29"],
    ["3.10", '"3.10"'],
    [true, "true"],
    [null, "null"],
    [1, "1"],
    [-0, "0"],
    [9007199254740991, "9007199254740991"],
    [2n ** 70n, "1180591620717411303424"],
    [1e-7, "1.0e-7"],
    [["x", ["no"]], '\n  - x\n  - - "no"'],
    [{ b: { c: 1.5 }, d: [], e: 5n }, "\n  b:\n    c: 1.5\n  d: []\n  e: 5"],
    [Object.assign(Object.create(null), { b: 1 }), "\n  b: 1"],
    [vm.runInNewContext("({ b: [1] })"), "\n  b:\n    - 1"],
    [{ b: shared, c: shared }, "\n  b:\n    x: 1\n  c:\n    x: 1"],
  ]) {
    const doc = new confq.Config("a: 1\n");
    doc.set("new", value);
    assert.equal(doc.text, `a: 1\nnew: ${expected}\n`.replace(": \n", ":\n"));
  }
});

test("what YAML cannot hold, or JavaScript has changed already", () => {
  const doc = new confq.Config("a: 1\n");
  const circle = { b: [] };
  circle.b.push(circle);
  class Password {
    value = "hunter2";
  }
  for (const [kind, value, expected] of [
    [TypeError, undefined, /^the new value is undefined, leave it out or use null$/],
    [TypeError, { PORT: undefined }, /^the value of PORT is undefined/],
    [TypeError, [1, , 2], /^an item of the new value is undefined/],
    [RangeError, NaN, /parse: true/],
    [RangeError, { a: [-Infinity] }, /^an item of the value of a is NaN or Infinity/],
    [RangeError, 9007199254740993, /BigInt/],
    [RangeError, -1e21, /BigInt/],
    [TypeError, new Date(), /^the new value is a Date, set with \{ parse: true \} writes a date from value\.toISOString\(\)$/],
    [TypeError, new Map([["a", "hunter2"]]), /is a Map/],
    [TypeError, Buffer.from("hunter2"), /is a Buffer/],
    [TypeError, new String("hunter2"), /is a String/],
    [TypeError, new Password(), /is a Password/],
    [TypeError, Promise.resolve("hunter2"), /is a Promise/],
    [TypeError, () => "hunter2", /is a function/],
    [TypeError, Symbol("hunter2"), /is a symbol/],
    [TypeError, circle, /contains itself/],
    [confq.ConfqError, "hunter2 \ud800", /half of a character/],
    [confq.ConfqError, { "\udcff": 1 }, /half of a character/],
  ]) {
    assert.match(stops(kind, () => doc.set("a", value)).message, expected);
  }
  assert.equal(doc.text, "a: 1\n");
  doc.set("a", new Date(0).toISOString(), { parse: true });
  assert.equal(doc.text, "a: 1970-01-01T00:00:00.000Z\n");
});

test("every example of the page", () => {
  // `file: NAME` above a block writes a file, `now: NAME` compares it. `text` is what the script above it prints
  const page = fs.readFileSync(path.join(ROOT, "docs/javascript.md"), "utf8").replaceAll("\r\n", "\n");
  const blocks = [...page.matchAll(/^(?:<!-- ([\w ]+): ([^\n]+) -->\n)?```(\w+)\n(.*?)^```$/gms)];
  assert.equal(blocks.length, (page.split("\n```").length - 1) / 2);
  let printed = "";
  const print = (...values) => (printed += `${values.map((value) => (typeof value === "string" ? value : inspect(value))).join(" ")}\n`);
  const names = vm.createContext({ console: { log: print }, require: (name) => require(path.join(MODULES, name)) });
  for (const [, mark, name, language, text] of blocks) {
    if (language === "text") {
      assert.equal(printed.trimEnd(), text.trimEnd());
      printed = "";
      continue;
    }
    assert.equal(printed, "", "the page does not show this");
    if (language === "js") vm.runInContext(text, names);
    else if (mark === "file") write(name, text);
    else if (mark === "now") assert.equal(read(name), text);
    else assert.equal(mark, "not run", `nobody looks at this block:\n${text}`);
  }
  assert.equal(printed, "", "the page does not show this");
});

/** The module in a folder of its own, with another program or without one. */
function installed(content, mode = 0o755) {
  const modules = path.join(folder, "node_modules/@confq");
  fs.cpSync(path.join(MODULES, "@confq/cli"), path.join(modules, "cli"), { recursive: true });
  if (content !== undefined) write(`node_modules/@confq/${SYSTEM}/${PROGRAM}`, content, mode);
  return path.join(modules, "cli");
}

test("import and require give the same, and nothing is printed", () => {
  write("a.yml", "a: 1\n# below\n\nb: 2\n");
  installed(fs.readFileSync(path.join(MODULES, "@confq", SYSTEM, PROGRAM)));
  write(
    "script.mjs",
    `import assert from "node:assert";
import { createRequire } from "node:module";
import whole, { Config, MissingError, ConfqError, open } from "@confq/cli";
import * as confq from "@confq/cli";
assert.deepEqual({ Config, MissingError, ConfqError, open }, whole);
assert.equal(createRequire(import.meta.url)("@confq/cli"), whole);
// newer versions of Node add "module.exports"
assert.deepEqual(Object.keys(confq).filter((name) => name !== "module.exports"), ["Config", "ConfqError", "MissingError", "default", "open"]);
const doc = confq.open(new URL("a.yml", import.meta.url));
doc.delete("a");
doc.save();
assert(doc.notes.length > 0);
assert.throws(() => doc.get("a"), MissingError);
`,
  );
  const ran = spawnSync(process.execPath, ["script.mjs"], { encoding: "utf8" });
  assert.deepEqual([ran.status, ran.stdout, ran.stderr], [0, "", ""]);
  assert.equal(read("a.yml"), "b: 2\n");
});

test("require, import and npx work with the packed file", () => {
  const run = (command) => {
    const ran = spawnSync(command, { encoding: "utf8", shell: true });
    assert.equal(ran.status, 0, `${command}\n${ran.stdout}\n${ran.stderr}`);
    return ran.stdout.trim();
  };
  write("package.json", "{}");
  write("a.yml", "a: 1\n");
  const packed = run(`npm pack --silent "${path.join(MODULES, "@confq/cli")}"`);
  run(`npm install --offline --no-audit --no-fund "./${packed}" "${path.join(MODULES, "@confq", SYSTEM)}"`);
  write("script.cjs", 'console.log(require("@confq/cli").open("a.yml").get("a"));\n');
  write("script.mjs", 'import { open } from "@confq/cli";\nconsole.log(open("a.yml").get("a"));\n');
  for (const script of ["script.cjs", "script.mjs"]) assert.equal(run(`"${process.execPath}" ${script}`), "1");
  assert.equal(run("npx --no-install confq get a.yml a"), "1");
  const there = createRequire(path.join(folder, "script.cjs"));
  assert.equal(there("@confq/cli/package.json").version, VERSION);
  assert.ok(there.resolve("@confq/cli/bin/confq.js"));
  assert.throws(() => there("@confq/cli/program.js"), { code: "ERR_PACKAGE_PATH_NOT_EXPORTED" });
});

test("a package without a program", () => {
  const cli = installed();
  assert.match(stops(confq.ConfqError, () => new (require(cli).Config)("a: 1")).message, /is missing/);
  const ran = spawnSync(process.execPath, [path.join(cli, "bin/confq.js"), "--version"], { encoding: "utf8" });
  assert.equal(ran.status, 2);
  assert.match(ran.stderr, new RegExp(`^confq: the package @confq/${SYSTEM} is missing\\.\n`));
});

test("a program that does not answer", { skip: IS_WINDOWS && "the other programs are shell scripts" }, () => {
  const long = `a: ${"x".repeat(1 << 20)}`;
  for (const [content, expected, mode] of [
    ["#!/bin/sh\ncat >/dev/null\necho 'a: hunter2'\n", /did not answer with JSON/],
    ["#!/bin/sh\ncat >/dev/null\n", /did not answer with JSON/],
    ["#!/bin/sh\necho 'error: unknown flag: --library\nmore' >&2\nexit 2\n", /did not answer: unknown flag: --library$/],
    ["#!/bin/sh\nexit 3\n", /did not answer: exit code 3$|EPIPE/],
    ["#!/bin/sh\nkill -9 $$\n", /did not answer: SIGKILL$/],
    ["", /did not answer: EACCES$/, 0o644],
  ]) {
    fs.rmSync("node_modules", { recursive: true, force: true });
    const cli = installed(content, mode);
    for (const name of Object.keys(require.cache)) if (name.startsWith(cli)) delete require.cache[name];
    const other = require(cli);
    for (const text of ["a: 1", long]) {
      let caught;
      assert.throws(() => new other.Config(text), (error) => ((caught = error), true));
      assert.equal(caught.constructor.name, "ConfqError");
      assert.match(caught.message, expected);
      assert.doesNotMatch(inspect(caught), /hunter2/);
    }
  }
});

test("no window flashes up on Windows", (context) => {
  const answer = { status: 0, stdout: '{"text": "", "notes": []}' };
  const { mock } = context.mock.method(require("node:child_process"), "spawnSync", () => answer);
  new (require(installed("")).Config)("");
  assert.equal(mock.calls[0].arguments[2].windowsHide, true);
});

test("another version of the program", () => {
  const cli = installed(fs.readFileSync(path.join(MODULES, "@confq", SYSTEM, PROGRAM)));
  const data = path.join(cli, "package.json");
  fs.writeFileSync(data, fs.readFileSync(data, "utf8").replace(`"version": "${VERSION}"`, '"version": "0.9.0"'));
  const { message } = stops(confq.ConfqError, () => new (require(cli).Config)("a: 1"));
  assert.match(message, new RegExp(`the module has the version 0.9.0, and the program has ${VERSION}`));
});

test("the types name everything that is there", () => {
  const types = fs.readFileSync(path.join(MODULES, "@confq/cli/index.d.ts"), "utf8");
  const exported = [...types.matchAll(/^export declare (?:class|function) (\w+)/gm)].map(([, name]) => name);
  assert.deepEqual(exported.sort(), Object.keys(confq).sort());
  const inside = /^export declare class Config \{$.*?^\}$/ms.exec(types)[0];
  const members = new Set([...inside.matchAll(/^    (?:get )?(\w+)[(:]/gm)].map(([, name]) => name));
  const real = [...Object.getOwnPropertyNames(confq.Config.prototype), ...Object.keys(new confq.Config(""))];
  assert.deepEqual([...members].sort(), real.sort());
  const options = [...types.matchAll(/^    (\w+)\?:/gm)].map(([, name]) => name);
  const known = ["get", "set"].flatMap((method) => {
    const { message } = stops(TypeError, () => new confq.Config("")[method]("a", ...(method === "set" ? [1, 1] : [1])));
    return /names: (.*), such/.exec(message)[1].split(", ");
  });
  assert.deepEqual(options.sort(), [...new Set(known)].sort());
});

test("the types allow what works, and nothing that always stops", () => {
  installed();
  write(
    "script.mts",
    `import whole, * as confq from "@confq/cli";
import { Config, open, type Entry, type Path, type SetOptions, type Value } from "@confq/cli";
declare const url: { href: string; protocol: string; origin: string; hostname: string; pathname: string; searchParams: object };
declare const options: SetOptions;
declare const value: Value;
const doc: Config = whole.open("a.yml");
open(url);
doc.set("a", "[1]", { parse: true });
doc.set(["a", 0], { b: [1, 2n, null] }, { create: true, document: 1 });
doc.set("a", "b", options);
doc.assign("", { a: 1 }, { changeType: true });
const entries: Entry[] = doc.paths();
const texts: string[] = [doc.text, doc.source("a"), String(entries[0]?.value)];
new confq.ConfqError();
const { line, code } = new confq.MissingError("text", 3, "missing");
/** Stands in for a document in the tests of somebody. */
const other: Config = { text: "", notes: [], toString: () => "", get: (path: Path) => path, source: () => "", paths: () => [], set() {}, assign() {}, delete() {}, save() {} };
export { code, line, other, texts };

// @ts-expect-error
open({ href: "file:///a.yml" });
// @ts-expect-error
["a.yml"].map(open);
// @ts-expect-error
new confq.ConfqError("text", { cause: 1 });
// @ts-expect-error
doc.set("a", 1, { parse: true });
// @ts-expect-error
doc.set("a", value, options);
// @ts-expect-error
new Config("a: 1", "a.yml");
// @ts-expect-error
doc.save("b.yml");
`,
  );
  // no types of Node.js or of a browser, so the module has to do without them
  const compiler = path.join(ROOT, "packaging/npm/node_modules/typescript/bin/tsc");
  const more = ["--strict", "--exactOptionalPropertyTypes", "--module", "node18", "--lib", "es2022"];
  const ran = spawnSync(process.execPath, [compiler, "--noEmit", ...more, "script.mts"], { encoding: "utf8" });
  assert.deepEqual([ran.stdout, ran.stderr, ran.status], ["", "", 0]);
});

test("the page and the types have every code", () => {
  assert.equal(stops(confq.MissingError, () => new confq.Config(COMPOSE).get("x")).code, "missing");
  assert.equal(stops(confq.ConfqError, () => new confq.Config(Buffer.from([0xff]))).code, "not-valid");
  assert.equal(stops(confq.ConfqError, () => new confq.Config("a: 1").save()).code, "no-file");
  const types = fs.readFileSync(path.join(MODULES, "@confq/cli/index.d.ts"), "utf8");
  const codes = [.../^export type Code = (.*);$/m.exec(types)[1].matchAll(/"([a-z-]+)"/g)].map(([, name]) => name);
  const [, table] = fs.readFileSync(path.join(ROOT, "docs/javascript.md"), "utf8").split("| `code` |");
  const listed = [...table.split("\n\n")[0].matchAll(/^\| `([a-z-]+)`/gm)].map(([, name]) => name);
  assert.deepEqual(listed.sort(), codes.sort());
});

test("the package has every file of the module", () => {
  const sources = fs.readdirSync(path.join(ROOT, "packaging/npm/cli"), { recursive: true }).map((name) => name.replaceAll("\\", "/"));
  const files = ["index.d.ts", ...sources.map((name) => name.replace(/\.ts$/, ".js"))];
  const data = require(path.join(MODULES, "@confq/cli/package.json"));
  assert.deepEqual(data.files.sort(), files.filter((name) => name !== "bin").sort());
  assert.deepEqual([data.main, data.types, data.version], ["index.js", "index.d.ts", VERSION]);
  assert.deepEqual(new Set(Object.values(data.optionalDependencies)), new Set([VERSION]));
});
