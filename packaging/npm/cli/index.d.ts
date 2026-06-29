/**
 * Changes values in YAML, TOML and JSON files and leaves every other byte as it is.
 *
 *     import * as ymlio from "@ymlio/cli";
 *     const doc = ymlio.open("compose.yml");
 *     doc.set("services.web.image", "nginx:1.29");
 *     doc.save();
 */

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

/** Something is wrong, and nothing was changed. */
export class YmlioError extends Error {
  /** The place in the text. */
  readonly line: number | null;
  readonly code: Code;
}

/** The path leads to nothing. */
export class MissingError extends YmlioError {}

/** Reads a YAML file, or a TOML file such as Cargo.toml, by its name or a `file:` URL. It stays as it is until `save`. */
export function open(file: string | { readonly href: string }): Config;

/** The text of a YAML, TOML or JSON file. A text without a file is read as YAML or JSON. */
export class Config {
  constructor(text: string | Uint8Array);

  /** The whole text with all changes. */
  readonly text: string;

  notes: Note[];

  /** The same as `text`. */
  toString(): string;

  /** The value at the path, a list and a map as a copy. A whole number above 2^53 is a `bigint`. */
  get(path: Path, options?: GetOptions): any;

  /** The value as it is written in the file, such as 1.10 for the number 1.1, and a text with its quotes. */
  source(path: Path, options?: InDocument): string;

  /** All single values at the path and below it. */
  paths(path?: Path, options?: InDocument): Entry[];

  /** Changes a value or adds a key. */
  set(path: Path, value: Value, options?: SetOptions): void;

  /**
   * Gives several keys of a map their values, like `Object.assign`, all of them or none. What is the same already stays as
   * it is written, and other keys stay too.
   */
  assign(path: Path, values: { readonly [key: string]: Value }, options?: AssignOptions): void;

  /** Removes a key or an item, with its comments. */
  delete(path: Path, options?: InDocument): void;

  /** Writes the file. It is a `YmlioError` if somebody else has written another text there since `open`. */
  save(): void;
}
