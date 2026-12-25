// Changes values in YAML, TOML and JSON files and leaves every other byte as it is.
import { spawnSync } from "node:child_process";
import { readFileSync } from "node:fs";
import { isAbsolute, resolve } from "node:path";
import { fileURLToPath, type URL } from "node:url";
import { find, missing } from "./program.ts";

/** A string is always a text in the file, also "3.10" or "no". An object with an interface fits as `{ ...it }`. */
export type Value = string | number | bigint | boolean | null | readonly Value[] | { readonly [key: string]: Value };

/** A string such as `services.web.ports[0]`, or an array of keys such as `["services", name, "ports", 0]`. */
export type Path = string | readonly (string | number)[];

/** One of several documents in a text: its number, counted from 1, or `kind/name`. */
export interface InDocument {
  document?: number | string | null;
}

export interface GetOptions extends InDocument {
  /** The answer if the path is not there. Without it, that is an error. */
  default?: unknown;
}

export interface AssignOptions extends InDocument {
  /** Allows a text in place of a number, and a single value in place of a whole list or object. */
  changeType?: boolean;
  /** Also adds the keys on the way. */
  create?: boolean;
}

export interface SetOptions extends AssignOptions {
  /** Reads the value as YAML, or as TOML in a TOML file. */
  parse?: boolean;
}

/** A value and where it is. */
export interface Entry {
  path: string;
  // any here and in get, as in JSON.parse, because only the script knows what the file holds
  value: any;
  line: number;
  /** Works as `document` in the options too. */
  document: string;
}

/** Something to know about a change that was made. */
export interface Note {
  message: string;
  line: number | null;
}

/** The word for a kind of problem. It stays when a message changes. */
export type Code =
  | "alias"
  | "file-changed"
  | "missing"
  | "no-file"
  | "no-program"
  | "not-possible"
  | "not-written"
  | "not-valid"
  | "other-type"
  | "several-places"
  | "template"
  | "wrong-path"
  | "wrong-value";

/** What `URL` has, so that these types also work without the ones of Node.js or of a browser. */
export interface FileUrl {
  readonly href: string;
  readonly protocol: string;
  readonly origin: string;
  readonly hostname: string;
  readonly pathname: string;
}

const { version } = require("./package.json") as { version: string };

const OPTIONS = {
  get: ["default", "document"],
  source: ["document"],
  paths: ["document"],
  set: ["changeType", "create", "document", "parse"],
  assign: ["changeType", "create", "document"],
  delete: ["document"],
};

interface Answer {
  text: string;
  notes: Note[];
  value: unknown;
  source: string;
  entries: Entry[];
}

/** Something is wrong, and nothing was changed. */
export class ConfqError extends Error {
  /** The place in the text. */
  readonly line: number | null;
  readonly code: Code;

  constructor(message?: string, line: number | null = null, code: Code = "not-possible") {
    super(message);
    this.line = line;
    this.code = code;
  }
}
ConfqError.prototype.name = "ConfqError";

/** The path leads to nothing. */
export class MissingError extends ConfqError {}
MissingError.prototype.name = "MissingError";

/**
 * Reads a YAML, JSON or TOML file by its name or a `file:` URL. It stays as it is until `save`.
 *
 *     const doc = confq.open("compose.yml");
 *     doc.set("services.web.image", "nginx:1.29");
 *     doc.save();
 */
export function open(file: string | FileUrl, ...others: never[]): Config {
  if (others.length > 0) {
    throw new TypeError("open takes only a file and no options, in map write (file) => confq.open(file)");
  }
  const name = typeof file === "string" ? file : fileURLToPath(file as URL);
  let content: Buffer;
  try {
    content = readFileSync(name);
  } catch (error) {
    // the error would show the whole text
    if (name.includes("\n")) throw new TypeError("open takes the name of a file, and new confq.Config(text) takes a text");
    throw error;
  }
  return new Config(content, name);
}

/** The text of a YAML, TOML or JSON file. A text without a file is read as YAML or JSON. */
export class Config {
  readonly #name: string | null;
  readonly #place: string | null;
  #text: string;
  #saved: string;

  notes: Note[] = [];

  constructor(text: string | Uint8Array);
  /** @internal Only `open` gives a name. */
  constructor(text: string | Uint8Array, name: string | null);
  constructor(text: string | Uint8Array, name: string | null = null) {
    // Jest can have another Uint8Array, so instanceof does not help
    if (typeof text !== "string" && !ArrayBuffer.isView(text)) {
      throw new TypeError("a text is a string or a Buffer, and confq.open reads a file");
    }
    if (name === null && isName(text)) {
      throw new TypeError('Config takes a text, and confq.open("compose.yml") reads a file');
    }
    this.#name = name;
    this.#place = name && fullPath(name);
    this.#text = this.#saved = typeof text === "string" ? text : decode(text, name);
    this.#change([], {});
  }

  /** The whole text with all changes. */
  get text(): string {
    return this.#text;
  }

  /** The same as `text`. */
  toString(): string {
    return this.#text;
  }

  /** The value at the path, a list and a map as a copy. A whole number above 2^53 is a `bigint`. */
  get(path: Path, options?: GetOptions): any {
    const { document, ...more } = checkOptions("get", options);
    try {
      return withNumbers(this.#ask("get", document, { path: checkPath(path) }).value);
    } catch (error) {
      if (error instanceof MissingError && "default" in more) return more.default;
      throw error;
    }
  }

  /** The value as it is written in the file, such as 1.10 for the number 1.1, and a text with its quotes. */
  source(path: Path, options?: InDocument): string {
    const { document } = checkOptions("source", options);
    return this.#ask("source", document, { path: checkPath(path) }).source;
  }

  /** All single values at the path and below it. */
  paths(path: Path = "", options?: InDocument): Entry[] {
    const { document } = checkOptions("paths", options);
    const { entries } = this.#ask("paths", document, { path: checkPath(path) });
    return entries.map((entry) => ({ ...entry, value: withNumbers(entry.value) }));
  }

  /** Changes a value or adds a key. With `{ parse: true }` the value is a string. */
  set(path: Path, value: Value, options?: SetOptions & { parse?: false }): void;
  set(path: Path, value: string, options: SetOptions): void;
  set(path: Path, value: Value, options?: SetOptions): void {
    const chosen = checkOptions("set", options);
    if (chosen.parse && typeof value !== "string") {
      throw new TypeError('{ parse: true } reads a string as YAML, such as "[a, 1]"');
    }
    this.#change([`{"set": ${JSON.stringify(checkPath(path))}, "value": ${json(value)}}`], chosen);
  }

  /**
   * Gives several keys of a map their values, like `Object.assign`, all of them or none. What is the same already stays as
   * it is written, and other keys stay too.
   */
  assign(path: Path, values: { readonly [key: string]: Value }, options?: AssignOptions): void {
    if (!isPlain(values) || Array.isArray(values)) {
      throw new TypeError('assign takes a path and an object, such as doc.assign("services.web", { replicas: 4 })');
    }
    const chosen = checkOptions("assign", options);
    this.#change([`{"update": ${JSON.stringify(checkPath(path))}, "values": ${json(values)}}`], chosen);
  }

  /** Removes a key or an item, with its comments. */
  delete(path: Path, options?: InDocument): void {
    this.#change([`{"delete": ${JSON.stringify(checkPath(path))}}`], checkOptions("delete", options));
  }

  /** Writes the file. It is a `ConfqError` if somebody else has written another text there since `open`. */
  save(...others: never[]): void {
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

  #ask(task: string, document: InDocument["document"], fields: object) {
    const chosen = document === undefined || document === null ? null : String(document);
    return ask({ do: task, file: this.#name, text: this.#text, document: chosen, ...fields });
  }

  #change(steps: string[], { document, changeType, create, parse }: SetOptions) {
    const ways = { change_type: Boolean(changeType), create: Boolean(create), parse: Boolean(parse) };
    const answer = this.#ask("change", document, { steps, ...ways });
    this.#text = answer.text;
    this.notes.push(...answer.notes);
  }
}

/** The answer to one request. An error in it is thrown. */
function ask(request: object): Answer {
  const program = find();
  if (!program) throw new ConfqError(missing, null, "no-program");
  // each step is JSON already
  const fields = Object.entries({ version, language: "javascript", ...request }).map(
    ([name, value]: [string, unknown]) => `"${name}": ${name === "steps" ? `[${value}]` : JSON.stringify(value)}`,
  );
  const ran = spawnSync(program, ["--library"], {
    input: `{${fields.join(", ")}}`,
    maxBuffer: Infinity,
    windowsHide: true,
  });
  if (ran.status !== 0) {
    const said = String(ran.stderr ?? "").replace("error: ", "").split("\n")[0];
    const why = said || ran.signal || (ran.error as NodeJS.ErrnoException | undefined)?.code || `exit code ${ran.status}`;
    throw new ConfqError(`the program ${program} did not answer: ${why}`, null, "no-program");
  }
  let answer: Answer & { error?: { message: string; line: number | null; code: Code } };
  try {
    answer = JSON.parse(String(ran.stdout));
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
function fullPath(name: string) {
  if (process.platform === "win32") return resolve(name);
  // resolve would take away the dots behind a link
  return isAbsolute(name) ? name : `${process.cwd()}/${name}`;
}

function decode(bytes: Uint8Array, name: string | null) {
  const buffer = Buffer.from(bytes.buffer, bytes.byteOffset, bytes.byteLength);
  const text = buffer.toString();
  const again = Buffer.from(text);
  if (again.equals(buffer)) return text;
  const before = buffer.subarray(0, buffer.findIndex((byte, index) => byte !== again[index]));
  const line = before.filter((byte) => byte === 10).length + 1;
  throw new ConfqError(`${name ?? "this"} is not UTF-8 text, save it as UTF-8 (line ${line})`, line, "not-valid");
}

/** True for `compose.yml`, which YAML would read as a text. With a line break behind it, it is one. */
function isName(text: unknown) {
  return typeof text === "string" && /^[^-#?&!\n][^\n]*\.(ya?ml|json|toml)$/.test(text) && !text.includes(": ");
}

function checkPath(path: Path) {
  const isKey = (key: unknown) => typeof key === "string" || Number.isSafeInteger(key);
  // every would jump over a hole in the array
  if (typeof path === "string" || (Array.isArray(path) && Array.from(path).every(isKey))) return path;
  throw new TypeError(
    'a path is a string, such as "services.web.ports[0]", or an array of keys, each a string or a whole number',
  );
}

/** JavaScript would say nothing about a typo in an option. */
function checkOptions<Options extends object>(method: keyof typeof OPTIONS, options: Options = {} as Options) {
  const names = OPTIONS[method];
  if (isPlain(options) && Object.keys(options).every((name) => names.includes(name))) return options;
  throw new TypeError(`${method} takes only options with these names: ${names.join(", ")}, such as { document: 2 }`);
}

function isPlain(value: unknown): value is object {
  if (value === null || typeof value !== "object") return false;
  const prototype = Object.getPrototypeOf(value);
  // Object.prototype can be the one of another context, as in Jest
  return prototype === null || Object.getPrototypeOf(prototype) === null;
}

/** JSON.stringify would leave out undefined, turn a Date into a text and round a large number. */
function json(value: unknown, name = "the new value", parents: unknown[] = []): string {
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
    const type = typeof value === "object" ? (value as object).constructor?.name || "special object" : typeof value;
    if (type === "Date") {
      throw new TypeError(`${name} is a Date, set with { parse: true } writes a date from value.toISOString()`);
    }
    throw new TypeError(`${name} is a ${type}, turn it into a string, number, boolean, array or plain object first`);
  }
  const entries = Object.entries(value);
  return `{${entries.map(([key, item]) => `${JSON.stringify(key)}: ${json(item, `the value of ${key}`, inside)}`).join(", ")}}`;
}

/** The program writes a number that JSON.parse would refuse or round as a text behind a zero character. */
function withNumbers(value: unknown): unknown {
  if (typeof value === "string" && value.startsWith("\0")) {
    const text = value.slice(1);
    if (text.startsWith("\0")) return text;
    return /^-?\d+$/.test(text) ? BigInt(text) : Number(text);
  }
  if (Array.isArray(value)) return value.map((item) => withNumbers(item));
  if (value !== null && typeof value === "object") {
    for (const [key, item] of Object.entries(value)) (value as Record<string, unknown>)[key] = withNumbers(item);
  }
  return value;
}

// this alone reaches require, so that import confq from "@confq/cli" works too
module.exports = { Config, MissingError, ConfqError, open };
