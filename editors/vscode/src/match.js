// Finds out which file belongs to which part, and which of both is newer.
import { print } from "./memory.js";

/**
 * One entry for each part of the large file and for each other file: `part` and `file` with their texts as far as both are there, the `name`
 * for the library, the name that is `shown`, and `before`, the print of the text when both sides were the same.
 */
export const match = async (library, { files: parts, byKey }, there, known) => {
  const prints = new Map(Object.entries(known ?? {}));
  const sides = parts.map((part) => ({ name: part.name, part: withPrint(part) }));
  const left = new Map([...there].map(([name, file]) => [name, withPrint(file)]));
  const pair = (keyOfPart, keyOfFile) => {
    const files = new Map([...left.values()].map((file) => [keyOfFile(file), file]));
    for (const side of sides.filter(({ file }) => !file)) {
      const key = keyOfPart(side.part);
      const file = key === undefined ? undefined : files.get(key);
      if (file && left.delete(file.name)) side.file = file;
    }
  };
  const byName = () => pair(({ name }) => name, ({ name }) => name);

  if (byKey) {
    byName();
    for (const side of sides.filter(({ file, name }) => !file && prints.has(name))) {
      side.file = [...left.values()].find(({ name, print }) => !prints.has(name) && print === side.part.print);
      side.isRenamed = side.file !== undefined && left.delete(side.file.name);
    }
  } else {
    // the name comes from the text, so another name of the file says nothing
    pair(({ name, print }) => print && `${name}\n${print}`, ({ name, print }) => `${name}\n${print}`);
    pair(({ print }) => print, ({ print }) => print);
    byName();
    for (const file of left.values()) if (file.kind === "yaml") file.ownName = await library.ask("objectName", file.text);
    pair(({ name }) => name, ({ ownName }) => ownName);
    pair(({ print }) => print, ({ name }) => prints.get(name));
  }

  const names = new Set(sides.map(({ name }) => name));
  for (const file of left.values()) {
    const name = file.ownName && !names.has(file.ownName) ? file.ownName : file.name;
    names.add(name);
    sides.push({ name, file });
  }
  const lost = [...prints].filter(([name]) => !byKey && !there.has(name)).map(([name, print]) => [print, name]);
  const oldNames = new Map(lost);
  for (const side of sides) {
    side.shown = side.file?.name ?? oldNames.get(side.part.print) ?? side.name;
    side.before = prints.get(side.shown);
  }
  return sides;
};

/** Folders have no text that anybody could change. */
const withPrint = (file) => ({ ...file, print: file.kind === "folder" ? undefined : print(file.text) });

export const isSame = ({ part, file }) => Boolean(part && file) && part.print === file.print;

const stateOf = (side, isKnown) => {
  const { part, file, before } = side;
  if (side.isRenamed) return "renamed";
  if (!file) return isKnown && before === undefined && part.print ? "older" : "missing";
  if (isSame(side)) return "same";
  const isNew = (one) => before === undefined || one.print !== before;
  // a file that has not changed since its entry was deleted is no part any more
  if (!part) return before === undefined ? "back" : isNew(file) ? "both" : "same";
  return isNew(file) ? (isNew(part) ? "both" : "back") : "older";
};

/** What has to be done with the parts. `decided` holds the answers for those that have changed on both sides. */
export const sort = (sides, isKnown, decided) => {
  const found = { back: [], both: [], older: [], missing: [], renamed: [], same: [] };
  for (const side of sides) {
    const state = stateOf(side, isKnown);
    found[(state === "both" && decided.get(side.shown)) || state].push(side);
  }
  return found;
};
