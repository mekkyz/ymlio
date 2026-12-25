// Passes texts to the wasm library and reads its answers. crates/confq-wasm/src/answers.rs writes them.

/** The first and the last line of a part. */
export type Lines = [first: number, last: number];

interface Mistake {
  message: string;
  hint: string;
}
export interface Placed extends Mistake {
  line: number;
  start: number;
  end: number;
}
/** Some mistakes are about the whole text and have no place. */
export type Problem = Placed | (Mistake & { line: null; start: null; end: null });

export interface Finding {
  line: number;
  start: number;
  end: number;
  message: string;
}
export interface Note {
  line: number | null;
  message: string;
}

export interface Change {
  summary: string;
  /** With the places of the changed words, and the words that were there before. */
  new: [line: number, pieces: [start: number, end: number][], was: string][];
  /** The lines that are gone, by the line above them. The number says how many more there were. */
  old: [after: number, texts: string[], more: number][];
}

interface Read {
  /** Start, end and class in turn. */
  colours: number[];
  findings: Finding[];
  change: Change | null;
}
export interface Part {
  kind: "yaml" | "text" | "folder";
  name: string;
  shown: string;
  text: string;
  before?: string | null;
  /** A folder has none. */
  lines?: Lines;
}
export interface Whole extends Read {
  remark: Note | null;
  broken: Placed | null;
  refused: Problem | null;
  places: { path: string; shown: string }[];
  at: string;
  folder: string;
  files: Part[] | null;
  notes: Note[];
  /** The commands of the program for the same. */
  apart: string | null;
  back: string | null;
}
export interface Single extends Read {
  broken: Placed | null;
}
export type Back = ({ refused?: never; text: string } & Read) | { refused: Problem; part: string };

/** A line with its changed pieces, `null` for a gap, or how many lines are left out. */
type Row = [side: " " | "-" | "+", line: number, pieces: [text: string, isChanged: boolean][]] | number | null;
export interface Repair {
  causes: Problem[];
  text: string;
  rows: Row[];
}

/** What crates/confq-wasm/src/exchange.rs exports. */
interface Exports {
  memory: WebAssembly.Memory;
  room: (length: number) => number;
  ask: (question: number) => number;
  answer: () => number;
}

const questions = { look: 0, part: 1, putBack: 2, repairs: 3 };

export class Library {
  readonly #exports: Exports;

  constructor(exports: Exports) {
    this.#exports = exports;
  }

  static async from(bytes: BufferSource) {
    const { instance } = await WebAssembly.instantiate(bytes);
    return new Library(instance.exports as unknown as Exports);
  }

  #ask(question: number, texts: string[]) {
    const { room, ask, answer, memory } = this.#exports;
    for (const text of texts) {
      const bytes = new TextEncoder().encode(text);
      const place = room(bytes.length);
      // the buffer is a new one after the memory has grown
      new Uint8Array(memory.buffer, place, bytes.length).set(bytes);
    }
    const length = ask(question);
    return JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, answer(), length)));
  }

  /** Without a path, the file is split where most of it is. */
  look(text: string, name: string, before: string, at?: string): Whole {
    return this.#ask(questions.look, at === undefined ? [text, name, before] : [text, name, before, at]);
  }

  /** Everything about one part. */
  part(text: string, before: string): Single {
    return this.#ask(questions.part, [text, before]);
  }

  /** The possible repairs of a broken text. This can take some seconds. */
  repairs(text: string): Repair[] {
    return this.#ask(questions.repairs, [text]);
  }

  /** The file with the parts in it. */
  putBack(text: string, before: string, at: string, parts: Pick<Part, "kind" | "name" | "text">[]): Back {
    const given = parts.flatMap((part) => [part.kind, part.name, part.text]);
    return this.#ask(questions.putBack, [text, before, at, ...given]);
  }
}
