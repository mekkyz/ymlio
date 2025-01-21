// Reads and writes the files of a split.
import * as vscode from "vscode";

const { fs } = vscode.workspace;
const { Directory, File, SymbolicLink } = vscode.FileType;
/** Only there on a computer, not in a browser. */
const system = globalThis.process?.getBuiltinModule?.("node:fs/promises");
const usualMode = 0o644;
/** So many files that are no parts may be in a folder with parts. */
const mostOthers = 5000;

export const nameOf = (uri) => uri.path.slice(uri.path.lastIndexOf("/") + 1);
export const folderOf = (uri) => vscode.Uri.joinPath(uri, "..");
export const below = (folder, name) => vscode.Uri.joinPath(folder, ...name.split("/"));
export const isYamlName = (name) => /\.ya?ml$/i.test(name);

/** VS Code writes the letter of a drive large or small. */
const pathOf = (uri) => uri.path.replace(/^\/[A-Z]:/, (drive) => drive.toLowerCase());

/** The name of a file as seen from a folder, `undefined` if it is somewhere else. */
export const nameIn = (folder, uri) => {
  const [start, path] = [`${pathOf(folder)}/`, pathOf(uri)];
  const isSamePlace = folder.scheme === uri.scheme && folder.authority === uri.authority;
  return isSamePlace && path.startsWith(start) ? path.slice(start.length) : undefined;
};

/** The folders above a name, such as `a` and `a/b` for `a/b/c.yml`. */
const parents = (name) => {
  const steps = name.split("/").slice(0, -1);
  return steps.map((_, index) => steps.slice(0, index + 1).join("/"));
};

const isMissing = (error) => error.code === "FileNotFound";

const orNothing = async (answer) => {
  try {
    return await answer;
  } catch (error) {
    if (isMissing(error)) return undefined;
    throw error;
  }
};

export const look = (uri) => orNothing(fs.stat(uri));
export const read = (uri) => orNothing(fs.readFile(uri));

export const textOf = (name, bytes) => {
  try {
    return new TextDecoder("utf-8", { fatal: true }).decode(bytes);
  } catch {
    throw new Error(`${name} is not UTF-8 text.`);
  }
};

/** The names directly in a folder, empty if there is no such folder. */
export const namesIn = async (folder) => {
  const entries = (await orNothing(fs.readDirectory(folder))) ?? [];
  return new Set(entries.map(([name]) => name));
};

const isRubbish = (name) => /^(\.DS_Store|Thumbs\.db|desktop\.ini)$|~$|\.sw[po]$/i.test(name);

/** The names of all files in a folder, without links and the data of git. */
const namesBelow = async (folder, most, before = "", names = new Set()) => {
  for (const [name, type] of (await orNothing(fs.readDirectory(below(folder, before)))) ?? []) {
    if (type === File && !isRubbish(name)) names.add(before + name);
    if (type === Directory && name !== ".git") await namesBelow(folder, most, `${before}${name}/`, names);
    if (names.size > most) throw new Error(`There are more than ${most} files in the folder ${nameOf(folder)}, which is too much.`);
  }
  return names;
};

const isLink = (type) => (type & SymbolicLink) !== 0;

/** True if there is a file with this name, also if it is not in the list. A link is an error, because it is neither there nor gone. */
const isThere = async (folder, name) => {
  let type;
  for (const step of [...parents(name), name]) {
    type = (await look(below(folder, step)))?.type;
    if (type === undefined) return false;
    if (isLink(type)) throw new Error(`${step} is a symbolic link, and nothing is read through links.`);
  }
  return type === File;
};

/** The names of these parts that are there, and of all other files in the folder. */
export const namesOfParts = async (folder, parts) => {
  const names = await namesBelow(folder, parts.length + mostOthers);
  const known = new Set([...names].map(folded));
  for (const name of parts) if (!known.has(folded(name)) && (await isThere(folder, name))) names.add(name);
  return names;
};

/** The same for two names that are one file on macOS. */
const folded = (name) => name.normalize("NFD").toLowerCase();

/** The library has the rules that hold everywhere. In a browser nobody knows where the files are. */
export const checkNames = (folder, names) => {
  const isStrict = !system || folder.scheme !== "file" || process.platform === "win32";
  const bad = isStrict && names.find((name) => /[<>:"|?*]/.test(name));
  if (bad) throw new Error(`${bad} has one of the characters <>:"|?*, which Windows does not allow in the name of a file.`);
  const known = new Map();
  for (const name of names) {
    const other = known.get(folded(name));
    if (other) throw new Error(`${other} and ${name} differ only in the form of a letter and are the same file on macOS.`);
    known.set(folded(name), name);
  }
};

/** What is there already under the names of new files. Nothing is written yet. */
export const compare = async (folder, files) => {
  checkNames(folder, files.map(({ name }) => name));
  const hasFolder = Boolean(await look(folder));
  const newFolders = new Set(hasFolder ? [] : [""]);
  const kinds = new Map();
  const kindOf = async (name) => {
    if (!kinds.has(name)) kinds.set(name, hasFolder || name === "" ? (await look(below(folder, name)))?.type : undefined);
    return kinds.get(name);
  };
  const targets = [];
  for (const { kind, name, text } of files) {
    const isFolder = kind === "folder";
    for (const above of ["", ...parents(name), ...(isFolder ? [name] : [])]) {
      const found = await kindOf(above);
      const place = nameOf(above ? below(folder, above) : folder);
      if (isLink(found)) throw new Error(`${place} is a symbolic link, and nothing is written through links.`);
      if (found & File) throw new Error(`${place} is a file, so there can be no folder with this name.`);
      if (found === undefined) newFolders.add(above);
    }
    if (isFolder) continue;
    const found = await kindOf(name);
    if (isLink(found)) throw new Error(`${name} is a symbolic link, and nothing is written through links.`);
    if (found & Directory) throw new Error(`${name} is a folder, so there can be no file with this name.`);
    const before = found === undefined ? undefined : await read(below(folder, name));
    const content = new TextEncoder().encode(text);
    targets.push({ name, content, before, isSame: isEqual(before, content) });
  }
  const git = await repository(folder, targets);
  if (git) throw new Error(`${git} together with the files beside it would be a repository of git, and git can run programs from there.`);
  return { folder, targets, newFolders: [...newFolders].sort() };
};

/** Also for `undefined`, which stands for no file. */
const isEqual = (one, two) => one === two || (one?.length === two?.length && one.every((byte, index) => byte === two[index]));

/** Git takes a folder with such names for a repository and runs programs that its settings name. */
const repository = async (folder, targets) => {
  const special = /^(HEAD|config|objects|refs|commondir)$/i;
  const names = targets.filter((target) => !target.isSame).map(({ name }) => name);
  const planned = new Set(targets.flatMap(({ name }) => [...parents(name), name]).map((name) => name.toLowerCase()));
  const folders = new Set();
  for (const name of names.flatMap((name) => [...parents(name), name])) {
    const start = name.lastIndexOf("/") + 1;
    if (special.test(name.slice(start))) folders.add(name.slice(0, start));
  }
  for (const start of folders) {
    const has = async (name) =>
      planned.has((start + name).toLowerCase()) || Boolean(await look(below(folder, start + name)));
    const hasData = async () => ((await has("objects")) && (await has("refs"))) || has("commondir");
    if ((await has("HEAD")) && (await hasData())) return `${start}HEAD`;
  }
  return undefined;
};

/** The permissions for the parts of a file: never more than the file has. */
export const modeFor = async (uri) => {
  if (!system || uri.scheme !== "file" || process.platform === "win32") return usualMode;
  const { mode } = await system.stat(uri.fsPath);
  return usualMode & (mode | 0o600);
};

/** Writes what `compare` has found out, and takes everything back if one file cannot be written or was changed since. */
export const write = async ({ folder, targets, newFolders }, mode = usualMode) => {
  const written = { folder, newFolders, files: [] };
  try {
    for (const name of newFolders) {
      const place = name ? below(folder, name) : folder;
      await fs.createDirectory(place);
      if ((mode & 0o077) === 0) await system.chmod(place.fsPath, 0o700);
    }
    for (const target of targets.filter((target) => !target.isSame)) {
      const uri = below(folder, target.name);
      if (!isEqual(await read(uri), target.before)) throw new Error(`${target.name} was changed in the meantime. Try it again.`);
      written.files.push(target);
      if (mode !== usualMode && !target.before) await system.writeFile(uri.fsPath, "", { flag: "wx", mode });
      await fs.writeFile(uri, target.content);
    }
  } catch (error) {
    await undo(written, true);
    throw error;
  }
  return written;
};

/** Brings the old files back and removes the new ones, except those that somebody has changed since. */
export const undo = async ({ folder, newFolders, files }, hasFailed = false) => {
  const kept = [];
  for (const { name, content, before } of files) {
    const uri = below(folder, name);
    const now = await read(uri);
    if (now === undefined) continue;
    const isOurs = isEqual(now, content) || (hasFailed && now.length === 0);
    if (!isOurs) kept.push(name);
    else if (before) await fs.writeFile(uri, before);
    else await fs.delete(uri);
  }
  for (const name of [...newFolders].reverse()) {
    const place = name ? below(folder, name) : folder;
    const inside = await orNothing(fs.readDirectory(place));
    if (inside?.length === 0) await fs.delete(place);
  }
  return kept;
};
