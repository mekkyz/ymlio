// Puts changed parts back into the file that they come from. The file is changed in the editor and not saved.
import * as vscode from "vscode";
import { below, compare, folderOf, isYamlName, look, modeFor, nameIn, nameOf, namesBelow, namesIn, read, textOf, write } from "./files.js";
import { print, printsOf } from "./memory.js";
import { are, ask, offer, report, some } from "./messages.js";
import { documentOf, share } from "./split.js";

const { Directory } = vscode.FileType;
const mostFiles = 20;
const largest = 2 << 20;

export const putBack = async (tools, uri) => {
  const { library, memory } = tools;
  const pair = await findPair(tools, uri ?? (await documentOf()).uri);
  if (!pair) return;
  const { file, folder, at } = pair;
  const name = nameOf(file);
  if (!(await saveParts(folder))) return;

  const document = await vscode.workspace.openTextDocument(file);
  const { version } = document;
  const text = document.getText();
  const { files, refused } = await library.ask("split", text, at);
  if (refused) throw new Error(`Nothing can be put back into ${name}: ${refused}`);
  const there = await readParts(folder, file, files);
  const found = sort(files, there, pair.parts);
  const parts = new Map(files.map((file) => [file.name, file]));

  const deletes = await decide(name, found, parts, pair.parts);
  if (deletes === undefined) return;

  const given = files.filter((part) => !deletes || !found.missing.includes(part.name));
  const chosen = given.map((part) => (found.back.includes(part.name) ? there.get(part.name) : part));
  chosen.push(...found.back.filter((name) => !parts.has(name)).map((name) => there.get(name)));
  const lines = chosen.flatMap(({ kind, name, text }) => [kind, name, text]);
  const answer = await library.ask("putBack", text, at, deletes ? "delete" : "", ...lines);
  if (answer.refused) return refuse(answer, folder, file);

  const older = found.older.filter((name) => parts.get(name).kind !== "folder").map((name) => parts.get(name));
  const olderNames = older.map(({ name }) => name);
  const again = older.length === 1 ? `Write ${olderNames[0]} Again` : `Write ${older.length} Parts Again`;
  const writeAgain = async () => {
    await write(await compare(folder, older), await modeFor(file));
    await memory.agree(pair, printsOf(older));
  };
  const actions = older.length ? { [again]: writeAgain } : {};
  await memory.agree(pair, printsOf(files.filter(({ name }) => isSame(there.get(name), parts.get(name)))));

  if (!answer.edits.length) {
    const message = older.length
      ? `${name} is newer than ${some(olderNames)}, so it stays as it is.`
      : `${name} and its parts are the same, there is nothing to put back.`;
    offer(message, actions);
    return;
  }
  if (document.version !== version) throw new Error(`${name} was changed in the meantime. Try it again.`);
  const change = new vscode.WorkspaceEdit();
  for (const [start, end, text] of answer.edits) {
    change.replace(file, new vscode.Range(document.positionAt(start), document.positionAt(end)), text);
  }
  const editor = await vscode.window.showTextDocument(document);
  if (!(await vscode.workspace.applyEdit(change))) throw new Error(`${name} cannot be changed.`);
  const first = document.positionAt(Math.min(...answer.edits.map(([start]) => start)));
  editor.revealRange(new vscode.Range(first, first), vscode.TextEditorRevealType.InCenterIfOutsideViewport);
  // the memory follows when the file is saved
  tools.waiting.set(String(file), { ...pair, parts: printsOf(chosen), deleted: deletes ? found.missing : [] });

  const message = [
    `${some(answer.changed)} ${are(answer.changed)} back in ${name}, which is not saved yet.`,
    ...(older.length ? [`${some(olderNames)} ${are(older)} older than ${name} and stayed out.`] : []),
    ...(answer.notes.length ? [`${name}, ${some(answer.notes, 2)}.`] : []),
  ].join(" ");
  offer(message, {
    "Show Changes": () => vscode.commands.executeCommand("workbench.files.action.compareWithSaved", file),
    Save: () => document.save(),
    ...actions,
  });
};

/** Asks what only a person can know. Returns whether missing parts are deleted, `undefined` stops everything. */
const decide = async (name, found, parts, known) => {
  if (found.both.length) {
    const [take, keep] = [found.both.length === 1 ? "Take the Part" : "Take the Parts", `Keep ${name}`];
    const isKnown = found.both.every((part) => known?.[part]);
    const why = isKnown ? "have both changed since the split" : "are different, and it is not known which one is newer";
    const answer = await ask(`${some(found.both)} and ${name} ${why}.`, take, keep);
    if (!answer) return undefined;
    if (answer === take) found.back.push(...found.both);
    else found.older.push(...found.both.filter((part) => parts.has(part)));
  }
  if (!found.missing.length) return false;
  const [remove, keep] = [`Delete from ${name}`, "Keep"];
  const them = found.missing.length === 1 ? "it" : "them";
  const answer = await ask(`${some(found.missing)} ${are(found.missing)} gone. Delete ${them} from ${name} too?`, remove, keep);
  if (!answer) return undefined;
  if (answer === keep) found.older.push(...found.missing);
  return answer === remove;
};

/** After a file with new parts in it is saved, both sides have the same text again. */
export const saved = async ({ library, memory, waiting }, document) => {
  const split = waiting.get(String(document.uri));
  if (!split) return;
  waiting.delete(String(document.uri));
  const { files } = await library.ask("split", document.getText(), split.at);
  if (!files) return;
  const now = Object.entries(printsOf(files));
  const parts = { ...memory.latest(split).parts };
  for (const name of split.deleted) delete parts[name];
  for (const [name, print] of now) if (split.parts[name] === print) parts[name] = print;
  await memory.keep({ ...split, parts });
};

const isSame = (one, two) => one !== undefined && print(one.text) === print(two.text);

/** Which side has changed since both were the same. */
const sort = (files, there, known) => {
  const found = { back: [], both: [], older: [], missing: [] };
  for (const part of files) {
    const { name, kind } = part;
    const file = there.get(name);
    const before = known?.[name];
    if (!file) {
      const isNew = known && before === undefined && kind !== "folder";
      (isNew ? found.older : found.missing).push(name);
    } else if (!isSame(file, part)) {
      const [isPartNew, isFileNew] = [file, part].map(({ text }) => before === undefined || print(text) !== before);
      if (isPartNew && isFileNew) found.both.push(name);
      else (isPartNew ? found.back : found.older).push(name);
    }
  }
  const names = new Set(files.map(({ name }) => name));
  for (const [name, { text }] of there) {
    if (names.has(name)) continue;
    const before = known?.[name];
    // an unchanged part without an entry was deleted in the file
    if (before === undefined) found.back.push(name);
    else if (print(text) !== before) found.both.push(name);
  }
  return found;
};

/** The parts, and new files that can become one. */
const readParts = async (folder, file, files) => {
  const there = new Map();
  const kinds = new Map(files.map(({ kind, name }) => [name, kind]));
  const hasTexts = files.some(({ kind }) => kind === "text");
  for (const [name, kind] of kinds) {
    if (kind === "folder" && (await look(below(folder, name)))?.type === Directory) there.set(name, { kind, name, text: "" });
  }
  for (const name of await namesBelow(folder)) {
    const uri = below(folder, name);
    const isPart = kinds.has(name) || isYamlName(name) || hasTexts;
    if (!isPart || String(uri) === String(file)) continue;
    const kind = kinds.get(name) ?? (isYamlName(name) ? "yaml" : "text");
    there.set(name, { kind, name, text: textOf(name, await read(uri)) });
  }
  return there;
};

/** False if somebody does not want to save them. */
const saveParts = async (folder) => {
  const isPart = ({ isDirty, uri }) => isDirty && nameIn(folder, uri) !== undefined;
  const open = vscode.workspace.textDocuments.filter(isPart);
  if (!open.length) return true;
  const names = some(open.map(({ uri }) => nameIn(folder, uri)));
  const yes = "Save and Go On";
  const question = `${names} ${are(open)} not saved.`;
  if ((await ask(question, yes)) !== yes) return false;
  for (const document of open) {
    if (!(await document.save())) throw new Error(`${nameOf(document.uri)} cannot be saved.`);
  }
  return true;
};

const refuse = async ({ refused, part }, folder, file) => {
  const uri = part ? below(folder, part) : file;
  const hint = refused.hint ? ` ${refused.hint[0].toUpperCase()}${refused.hint.slice(1)}.` : "";
  const place = refused.line ? `${nameOf(uri)}, line ${refused.line}` : nameOf(uri);
  const error = new Error(`Nothing is put back. ${place}: ${refused.message}.${hint}`);
  if ((await report(error, "Open")) !== "Open") return;
  const document = await vscode.workspace.openTextDocument(uri);
  const start = document.positionAt(refused.start ?? 0);
  await vscode.window.showTextDocument(document, { selection: new vscode.Range(start, start) });
};

/** The file and the folder with its parts, from the memory or by the names of the files. */
const findPair = async ({ library, memory }, uri) => {
  const known = [];
  for (const split of memory.find(uri)) {
    if ((await look(split.file)) && (await look(split.folder))) known.push(split);
  }
  const pairs = known.length ? known : await search(library, uri);
  if (!pairs.length) {
    const hint = "Parts are looked for in the folders beside a file.";
    throw new Error(`No file and folder were found that ${nameOf(uri)} belongs to. ${hint}`);
  }
  if (pairs.length === 1) return pairs[0];
  const choices = pairs.map((pair) => ({
    label: `${nameOf(pair.folder)} into ${nameOf(pair.file)}`,
    description: pair.at,
    pair,
  }));
  return (await vscode.window.showQuickPick(choices, { placeHolder: "Which parts?" }))?.pair;
};

const search = async (library, uri) => {
  const found = await look(uri);
  const isFolder = found?.type === Directory;
  const pairs = isFolder ? [] : await pairsOf(library, uri);
  for (const folder of isFolder ? [uri] : foldersAbove(uri)) {
    const beside = await yamlBeside(folder);
    for (const file of beside) {
      if (String(file) !== String(uri)) pairs.push(...(await pairsOf(library, file, folder)));
    }
  }
  return pairs;
};

/** A part can be in a folder of the folder, but nothing outside of the workspace is read. */
const foldersAbove = (uri) => {
  const folders = [folderOf(uri)];
  while (folders.length < 3 && vscode.workspace.getWorkspaceFolder(folderOf(folders.at(-1)))) {
    folders.push(folderOf(folders.at(-1)));
  }
  return folders.filter((folder) => vscode.workspace.getWorkspaceFolder(folderOf(folder)));
};

const yamlBeside = async (folder) => {
  const parent = folderOf(folder);
  const entries = await vscode.workspace.fs.readDirectory(parent);
  const names = entries.filter(([name, type]) => type === vscode.FileType.File && isYamlName(name));
  return names.slice(0, mostFiles).map(([name]) => below(parent, name));
};

/** The folders beside a file with at least half of the parts that a split would give. */
const pairsOf = async (library, file, wanted) => {
  const bytes = await read(file);
  if (!bytes || bytes.length > largest) return [];
  const { places } = await library.ask("places", textOf(nameOf(file), bytes));
  const parent = folderOf(file);
  const entries = wanted ? [] : await vscode.workspace.fs.readDirectory(parent);
  const folders = wanted ? [wanted] : entries.filter(([, type]) => type === Directory).map(([name]) => below(parent, name));
  const pairs = [];
  for (const folder of folders) {
    const there = await namesIn(folder);
    const fits = places.filter(({ names }) => share(names, there) >= 0.5);
    pairs.push(...fits.map(({ at }) => ({ file, folder, at })));
  }
  return pairs;
};
