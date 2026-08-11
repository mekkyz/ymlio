// Changes values in YAML, TOML and JSON files and leaves every other byte as it is.
"use strict";

const { spawnSync } = require("node:child_process");
const { readFileSync } = require("node:fs");
const { isAbsolute, resolve } = require("node:path");
const { fileURLToPath } = require("node:url");
const { version } = require("./package.json");
const { find, missing } = require("./program.js");

const OPTIONS = {
  get: ["default", "document"],
  source: ["document"],
  paths: ["document"],
  set: ["changeType", "create", "document", "parse"],
  assign: ["changeType", "create", "document"],
  delete: ["document"],
};

class ConfqError extends Error {
  constructor(message, line = null, code = "not-possible") {
    super(message);
    this.line = line;
    this.code = code;
  }
}
ConfqError.prototype.name = "ConfqError";

class MissingError extends ConfqError {}
MissingError.prototype.name = "MissingError";

function open(file, ...others) {
  if (others.length > 0) {
    throw new TypeError("open takes only a file and no options, in map write (file) => confq.open(file)");
  }
  const name = typeof file === "string" ? file : fileURLToPath(file);
  let content;
  try {
    content = readFileSync(name);
  } catch (error) {
    // the error would show the whole text
    if (name.includes("\n")) throw new TypeError("open takes the name of a file, and new confq.Config(text) takes a text");
    throw error;
  }
  return new Config(content, name);
}

class Config {
  #name;
  #place;
  #text;
  #saved;

  // only open gives a name
  constructor(text, name = null) {
    // Jest can have another Uint8Array, so instanceof does not help
    if (typeof text !== "string" && !ArrayBuffer.isView(text)) {
      throw new TypeError("a text is a string or a Buffer, and confq.open reads a file");
    }
    this.#name = name;
    this.#place = name && fullPath(name);
    this.#text = this.#saved = typeof text === "string" ? text : decode(text, name);
    this.notes = [];
    this.#change([], {});
  }

  get text() {
    return this.#text;
  }

  /** So that String(doc) is not "[object Object]". */
  toString() {
    return this.#text;
  }

  get(path, options) {
    const { document, ...more } = checkOptions("get", options);
    try {
      return withNumbers(this.#ask("get", document, { path: checkPath(path) }).value);
    } catch (error) {
      if (error instanceof MissingError && "default" in more) return more.default;
      throw error;
    }
  }

  source(path, options) {
    const { document } = checkOptions("source", options);
    return this.#ask("source", document, { path: checkPath(path) }).source;
  }

  paths(path = "", options) {
    const { document } = checkOptions("paths", options);
    const { entries } = this.#ask("paths", document, { path: checkPath(path) });
    return entries.map((entry) => ({ ...entry, value: withNumbers(entry.value) }));
  }

  set(path, value, options) {
    const chosen = checkOptions("set", options);
    if (chosen.parse && typeof value !== "string") {
      throw new TypeError('{ parse: true } reads a string as YAML, such as "[a, 1]"');
    }
    this.#change([`{"set": ${JSON.stringify(checkPath(path))}, "value": ${json(value)}}`], chosen);
  }

  assign(path, values, options) {
    if (!isPlain(values) || Array.isArray(values)) {
      throw new TypeError('assign takes a path and an object, such as doc.assign("services.web", { replicas: 4 })');
    }
    const chosen = checkOptions("assign", options);
    this.#change([`{"update": ${JSON.stringify(checkPath(path))}, "values": ${json(values)}}`], chosen);
  }

  delete(path, options) {
    this.#change([`{"delete": ${JSON.stringify(checkPath(path))}}`], checkOptions("delete", options));
  }

  save(...others) {
    if (others.length > 0) {
      throw new TypeError("save writes only the file that was opened, so write doc.text yourself to another one");
    }
    if (!this.#place) {
      throw new ConfqError("this document has no file, so write doc.text where you want it", null, "no-file");
    }
    const answer = ask({ do: "save", file: this.#place, text: this.#text, document: null, before: this.#saved });
    this.#saved = this.#text;
    this.notes.push(...answer.notes);
  }

  #ask(task, document, fields) {
    const chosen = document === undefined || document === null ? null : String(document);
    return ask({ do: task, file: this.#name, text: this.#text, document: chosen, ...fields });
  }

  #change(steps, { document, changeType, create, parse }) {
    const ways = { change_type: Boolean(changeType), create: Boolean(create), parse: Boolean(parse) };
    const answer = this.#ask("change", document, { steps, ...ways });
    this.#text = answer.text;
    this.notes.push(...answer.notes);
  }
}

/** The answer to one request. An error in it is thrown. */
function ask(request) {
  const program = find();
  if (!program) throw new ConfqError(missing, null, "no-program");
  // each step is JSON already
  const fields = Object.entries({ version, language: "javascript", ...request }).map(
    ([name, value]) => `"${name}": ${name === "steps" ? `[${value}]` : JSON.stringify(value)}`,
  );
  const ran = spawnSync(program, ["--library"], {
    input: `{${fields.join(", ")}}`,
    maxBuffer: Infinity,
    windowsHide: true,
  });
  if (ran.status !== 0) {
    const said = String(ran.stderr ?? "").replace("error: ", "").split("\n")[0];
    const why = said || ran.signal || ran.error?.code || `exit code ${ran.status}`;
    throw new ConfqError(`the program ${program} did not answer: ${why}`, null, "no-program");
  }
  let answer;
  try {
    answer = JSON.parse(ran.stdout);
  } catch {
    // the error of JSON.parse would show a part of the file
    throw new ConfqError(`the program ${program} did not answer with JSON`, null, "no-program");
  }
  if (answer.error) {
    const { message, line, code } = answer.error;
    throw new (code === "missing" ? MissingError : ConfqError)(message, line, code);
  }
  return answer;
}

/** Where to save, also if the script changes its folder before. */
function fullPath(name) {
  if (process.platform === "win32") return resolve(name);
  // resolve would take away the dots behind a link
  return isAbsolute(name) ? name : `${process.cwd()}/${name}`;
}

function decode(bytes, name) {
  const buffer = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const text = buffer.toString();
  const again = Buffer.from(text);
  if (again.equals(buffer)) return text;
  const before = buffer.subarray(0, buffer.findIndex((byte, index) => byte !== again[index]));
  const line = before.filter((byte) => byte === 10).length + 1;
  throw new ConfqError(`${name ?? "this"} is not UTF-8 text, save it as UTF-8 (line ${line})`, line, "not-valid");
}

function checkPath(path) {
  const isKey = (key) => typeof key === "string" || Number.isSafeInteger(key);
  // every would jump over a hole in the array
  if (typeof path === "string" || (Array.isArray(path) && Array.from(path).every(isKey))) return path;
  throw new TypeError(
    'a path is a string, such as "services.web.ports[0]", or an array of keys, each a string or a whole number',
  );
}

/** JavaScript would say nothing about a typo in an option. */
function checkOptions(method, options = {}) {
  const names = OPTIONS[method];
  if (isPlain(options) && Object.keys(options).every((name) => names.includes(name))) return options;
  throw new TypeError(`${method} takes only options with these names: ${names.join(", ")}, such as { document: 2 }`);
}

function isPlain(value) {
  if (value === null || typeof value !== "object") return false;
  const prototype = Object.getPrototypeOf(value);
  // Object.prototype can be the one of another context, as in Jest
  return prototype === null || Object.getPrototypeOf(prototype) === null;
}

/** JSON.stringify would leave out undefined, turn a Date into a text and round a large number. */
function json(value, name = "the new value", parents = []) {
  switch (typeof value) {
    case "string":
      return JSON.stringify(value);
    case "boolean":
    case "bigint":
      return String(value);
    case "number":
      if (!Number.isFinite(value)) {
        throw new RangeError(`${name} is NaN or Infinity, set with { parse: true } writes ".nan" or ".inf"`);
      }
      if (Number.isInteger(value) && !Number.isSafeInteger(value)) {
        throw new RangeError(`${name} is a whole number above 2^53, which JavaScript rounds, write it as a BigInt such as 2n`);
      }
      return String(value);
    case "undefined":
      throw new TypeError(`${name} is undefined, leave it out or use null`);
  }
  if (value === null) return "null";
  if (parents.includes(value)) throw new TypeError(`${name} contains itself`);
  const inside = [...parents, value];
  if (Array.isArray(value)) {
    return `[${Array.from(value, (item) => json(item, `an item of ${name}`, inside)).join(", ")}]`;
  }
  if (!isPlain(value)) {
    const type = typeof value === "object" ? value.constructor?.name || "special object" : typeof value;
    throw new TypeError(`${name} is a ${type}, turn it into a string, number, boolean, array or plain object first`);
  }
  const entries = Object.entries(value);
  return `{${entries.map(([key, item]) => `${JSON.stringify(key)}: ${json(item, `the value of ${key}`, inside)}`).join(", ")}}`;
}

/** The program writes a number that JSON.parse would refuse or round as a text behind a zero character. */
function withNumbers(value) {
  if (typeof value === "string" && value.startsWith("\0")) {
    const text = value.slice(1);
    if (text.startsWith("\0")) return text;
    return /^-?\d+$/.test(text) ? BigInt(text) : Number(text);
  }
  if (Array.isArray(value)) return value.map((item) => withNumbers(item));
  if (value !== null && typeof value === "object") {
    for (const [key, item] of Object.entries(value)) value[key] = withNumbers(item);
  }
  return value;
}

module.exports = { Config, MissingError, ConfqError, open };
