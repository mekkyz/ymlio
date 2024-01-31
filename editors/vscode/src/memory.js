// Remembers which file was split into which folder, and what each part was like.
import * as vscode from "vscode";
import { below, nameIn } from "./files.js";

const place = "splits";
const most = 50;

/** A short number for a text, the same for both kinds of line breaks. */
export const print = (text) => {
  let [one, two] = [0xdeadbeef, 0x41c6ce57];
  for (const letter of text.replaceAll("\r\n", "\n")) {
    const code = letter.codePointAt(0);
    one = Math.imul(one ^ code, 2654435761);
    two = Math.imul(two ^ code, 1597334677);
  }
  one = Math.imul(one ^ (one >>> 16), 2246822507) ^ Math.imul(two ^ (two >>> 13), 3266489909);
  two = Math.imul(two ^ (two >>> 16), 2246822507) ^ Math.imul(one ^ (one >>> 13), 3266489909);
  return (4294967296 * (two & 2097151) + (one >>> 0)).toString(36);
};

export const printsOf = (files) =>
  Object.fromEntries(files.filter(({ kind }) => kind !== "folder").map(({ name, text }) => [name, print(text)]));

export class Memory {
  #state;

  constructor(state) {
    this.#state = state;
    this.#show();
  }

  /** The splits that a file, a part or a folder belongs to. */
  find(uri) {
    const splits = this.#all().map((split) => ({
      ...split,
      file: vscode.Uri.parse(split.file),
      folder: vscode.Uri.parse(split.folder),
    }));
    const isPart = ({ file, folder }) =>
      [file, folder].some((one) => String(one) === String(uri)) || nameIn(folder, uri) !== undefined;
    return splits.filter(isPart);
  }

  /** The same split with the prints that are known now. */
  latest(split) {
    const isSame = (one) => String(one.folder) === String(split.folder) && one.at === split.at;
    return this.find(split.file).find(isSame) ?? split;
  }

  async keep({ file, folder, at, parts }) {
    const split = { file: String(file), folder: String(folder), at, parts };
    await this.#save([split, ...this.#others(split)]);
  }

  /** Both sides have the same text in these parts. */
  async agree(split, parts) {
    await this.keep({ ...split, parts: { ...this.latest(split).parts, ...parts } });
  }

  async forget({ file, folder, at }) {
    await this.#save(this.#others({ file: String(file), folder: String(folder), at }));
  }

  #all() {
    return this.#state.get(place, []);
  }

  #others(split) {
    return this.#all().filter((one) => ["file", "folder", "at"].some((key) => one[key] !== split[key]));
  }

  async #save(splits) {
    await this.#state.update(place, splits.slice(0, most));
    this.#show();
  }

  /** For the buttons and the menus. */
  #show() {
    const files = this.#all().flatMap(({ file, folder, parts }) => {
      const uri = vscode.Uri.parse(folder);
      return [file, folder, ...Object.keys(parts).map((name) => String(below(uri, name)))];
    });
    vscode.commands.executeCommand("setContext", "ymlio.files", files);
  }
}
