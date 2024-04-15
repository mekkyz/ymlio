// Puts changed parts back into the file that they come from. The file is changed in the editor and not saved.
import * as vscode from "vscode";
import { showDifference } from "./difference.js";
import {
  below,
  checkNames,
  compare,
  folderOf,
  isYamlName,
  look,
  modeFor,
  nameIn,
  nameOf,
  namesIn,
  namesOfParts,
  read,
  textOf,
  write,
} from "./files.js";
import { isSame, match, sort } from "./match.js";
import { print, printsOf, withNewName } from "./memory.js";
import { about, are, ask, offer, report, some } from "./messages.js";
import { documentOf, share } from "./split.js";

const { Directory } = vscode.FileType;
const mostFiles = 20;
const largest = 2 << 20;

export const putBack = async (tools, uri) => {
  const place = uri && uri.scheme !== "untitled" ? uri : (await documentOf(uri)).uri;
  const pair = await findPair(tools, place);
  if (pair) await putBackInto(tools, pair, new Map());
};

const putBackInto = async (tools, pair, decided) => {
  const { library, memory, waiting } = tools;
  const { file, folder, at } = pair;
  const name = nameOf(file);
  if (!(await saveParts(folder))) return;

  const document = await vscode.workspace.openTextDocument(file);
  const { version } = document;
  const text = document.getText();
  const split = await library.ask("split", text, at);
  if (split.refused) throw new Error(`Nothing can be put back into ${name}: ${split.refused}`);
  const there = await readParts(folder, file, split.files);
  const sides = await match(library, split, there, pair.parts);
  const isStranger = ({ part, file, before }) => !part || (!file && before === undefined);
  if (pair.parts && sides.every(isStranger)) throw new Error(`No part in ${nameOf(folder)} belongs to ${name} any more. Split it again.`);
  const found = sort(sides, Boolean(pair.parts), decided);

  const answer = await decide(pair, found, decided);
  if (answer === "again") await putBackInto(tools, pair, decided);
  if (!answer || answer === "again") return;

  const deleted = answer === "delete" ? found.missing : [];
  const lines = sides.flatMap((side) => {
    const { name, shown, part, file } = side;
    if (side.isRenamed) return ["renamed", name, shown, part.kind, shown, part.text];
    if (found.back.includes(side)) return [(part ?? file).kind, name, file.text];
    return part && !deleted.includes(side) ? [part.kind, name, part.text] : [];
  });
  const canDelete = deleted.length > 0 || found.renamed.length > 0;
  const back = await library.ask("putBack", text, at, canDelete ? "delete" : "", ...lines);
  const shownAs = new Map(sides.filter((side) => !side.isRenamed).map(({ name, shown }) => [name, shown]));
  if (back.refused) return refuse(back, pair, shownAs);

  const older = found.older.filter(({ part }) => part && part.kind !== "folder");
  const olderNames = older.map(({ shown }) => shown);
  await memory.agree(pair, printsOf(sides.filter(isSame).map(({ file }) => file)));
  if (!back.edits.length) {
    const what = older.length
      ? `${name} is newer than ${some(olderNames)}, so it stays as it is.`
      : `${name} and its parts are the same, there is nothing to put back.`;
    const names = await newNames(library, pair, text, there);
    const hint = names.map(({ from, to }) => `The name of ${from} does not count, a split would call it ${to}.`);
    offer([what, ...hint.slice(0, 1)].join(" "), { ...renaming(tools, pair, names), ...writingAgain(tools, pair, older) });
    return;
  }
  if (document.version !== version) throw new Error(`${name} was changed in the meantime. Try it again.`);
  await apply(document, back.edits);
  // the memory follows when the file is saved
  const gone = [...deleted.map(({ shown }) => shown), ...found.renamed.map(({ name }) => name)];
  waiting.set(String(file), { ...pair, parts: printsOf([...there.values()]), gone });

  const done = [
    [back.changed.map((name) => shownAs.get(name) ?? name), "back in"],
    [deleted.map(({ shown }) => shown), "deleted from"],
    // without a fitting key the part was put in anew
    ...found.renamed.filter(({ shown }) => !back.changed.includes(shown)).map((side) => [[side.name], `called ${side.shown} in`]),
  ];
  const whatIsDone = done.filter(([names]) => names.length).map(([names, how]) => `${some(names)} ${are(names)} ${how} ${name}`);
  const names = await newNames(library, pair, document.getText(), there);
  const hint = names.map(({ from, to }) => `The part ${from} should now be called ${to}.`);
  const message = [
    whatIsDone.length === 1 ? `${whatIsDone[0]}, which is not saved yet.` : `${whatIsDone.join(", and ")}. The file is not saved yet.`,
    ...(older.length ? [`${some(olderNames)} ${are(older)} older than ${name} and stayed out.`] : []),
    ...hint.slice(0, 1),
    ...back.notes.slice(0, 2).map((note) => about(name, note)),
  ].join(" ");
  offer(message, {
    "Show Changes": () => vscode.commands.executeCommand("workbench.files.action.compareWithSaved", file),
    Save: () => document.save(),
    ...renaming(tools, pair, names),
    ...writingAgain(tools, pair, older),
  });
};

const apply = async (document, edits) => {
  const change = new vscode.WorkspaceEdit();
  for (const [start, end, text] of edits) {
    change.replace(document.uri, new vscode.Range(document.positionAt(start), document.positionAt(end)), text);
  }
  const editor = await vscode.window.showTextDocument(document);
  if (!(await vscode.workspace.applyEdit(change))) throw new Error(`${nameOf(document.uri)} cannot be changed.`);
  const first = document.positionAt(Math.min(...edits.map(([start]) => start)));
  editor.revealRange(new vscode.Range(first, first), vscode.TextEditorRevealType.InCenterIfOutsideViewport);
};

/** Asks what only a person can know: `delete` or `keep` the entries without a part, `again` after a comparison, `undefined` stops everything. */
const decide = async (pair, { both, back, older, missing }, decided) => {
  const name = nameOf(pair.file);
  const shown = (sides) => some(sides.map((side) => side.shown));
  if (both.length) {
    const isOne = both.length === 1;
    const [take, keep, compare] = isOne ? ["Take the Part", `Keep ${name}`, "Compare"] : ["Take the Parts", `Keep ${name}`, "Compare Each"];
    const isKnown = both.every(({ before }) => before !== undefined);
    const why = isKnown ? "have both changed since the split" : "are different, and it is not known which one is newer";
    const answer = await ask(`${shown(both)} and ${name} ${why}.`, take, keep, compare);
    if (!answer) return undefined;
    if (answer === compare) return (await compareEach(pair, both, decided)) ? "again" : undefined;
    (answer === take ? back : older).push(...both);
  }
  if (!missing.length) return "keep";
  const [remove, keep] = [`Delete from ${name}`, "Keep"];
  const them = missing.length === 1 ? "it" : "them";
  const answer = await ask(`${shown(missing)} ${are(missing)} gone. Delete ${them} from ${name} too?`, remove, keep);
  if (answer === keep) older.push(...missing);
  return answer && (answer === remove ? "delete" : "keep");
};

/** Fills `decided`. False if somebody stops. */
const compareEach = async ({ file, folder }, both, decided) => {
  const choices = [
    { label: "Take the Part", state: "back" },
    { label: `Keep ${nameOf(file)}`, state: "older" },
  ];
  for (const [index, side] of both.entries()) {
    await showDifference(file, folder, side);
    const title = both.length === 1 ? side.shown : `${side.shown}, ${index + 1} of ${both.length}`;
    // it stays open while somebody looks at both texts
    const choice = await vscode.window.showQuickPick(choices, { title, ignoreFocusOut: true });
    if (!choice) return false;
    decided.set(side.shown, choice.state);
  }
  return true;
};

/** A button that writes the newer texts of the large file into the parts. */
const writingAgain = ({ memory }, pair, older) => {
  if (!older.length) return {};
  const { file, folder } = pair;
  const run = async () => {
    const files = older.map(({ part, shown }) => ({ ...part, name: shown }));
    const plan = await compare(folder, files);
    for (const [index, { name, before }] of plan.targets.entries()) {
      const isOld = !before || print(textOf(name, before)) === older[index].file?.print;
      if (!isOld) throw new Error(`${name} was changed in the meantime. Try it again.`);
    }
    await write(plan, await modeFor(file));
    await memory.agree(pair, printsOf(files));
  };
  return { [older.length === 1 ? `Write ${older[0].shown} Again` : `Write ${older.length} Parts Again`]: run };
};

/** The files that a split would call something else now, because the name comes from the text. */
const newNames = async (library, pair, text, there) => {
  const split = await library.ask("split", text, pair.at);
  if (split.refused || split.byKey) return [];
  const sides = (await match(library, split, there, pair.parts)).filter(isSame);
  return sides.filter(({ name, shown }) => name !== shown).map(({ name, shown }) => ({ from: shown, to: name }));
};

const renaming = (tools, pair, names) => {
  if (!names.length) return {};
  return { [names.length === 1 ? "Rename" : `Rename ${names.length} Parts`]: () => rename(tools, pair, names) };
};

const rename = async ({ memory, waiting }, pair, names) => {
  const { file, folder } = pair;
  checkNames(folder, names.map(({ to }) => to));
  let left = names;
  while (left.length) {
    const later = [];
    for (const one of left) {
      const [from, to] = [one.from, one.to].map((name) => below(folder, name));
      // that one can get a new name too
      if (await look(to)) {
        later.push(one);
        continue;
      }
      const change = new vscode.WorkspaceEdit();
      change.renameFile(from, to);
      if (!(await vscode.workspace.applyEdit(change))) throw new Error(`${one.from} cannot be renamed.`);
      await memory.rename(pair, one.from, one.to);
      const split = waiting.get(String(file));
      if (split) split.parts = withNewName(split.parts, one.from, one.to);
    }
    if (later.length === left.length) throw new Error(`${later[0].from} cannot be renamed, because ${later[0].to} is there already.`);
    left = later;
  }
};

/** After a file with new parts in it is saved, both sides have the same text again. */
export const saved = async ({ library, memory, waiting }, document) => {
  const split = waiting.get(String(document.uri));
  if (!split) return;
  waiting.delete(String(document.uri));
  const { files } = await library.ask("split", document.getText(), split.at);
  if (!files) return;
  const now = new Set(files.map(({ text }) => print(text)));
  const parts = { ...memory.latest(split).parts };
  for (const name of split.gone) delete parts[name];
  for (const [name, print] of Object.entries(split.parts)) if (now.has(print)) parts[name] = print;
  await memory.keep({ ...split, parts });
};

/** The parts, and new files that can become one. */
const readParts = async (folder, file, parts) => {
  const there = new Map();
  const kinds = new Map(parts.map(({ kind, name }) => [name, kind]));
  const hasTexts = parts.some(({ kind }) => kind === "text");
  for (const [name, kind] of kinds) {
    if (kind === "folder" && (await look(below(folder, name)))?.type === Directory) there.set(name, { kind, name, text: "" });
  }
  const names = parts.filter(({ kind }) => kind !== "folder").map(({ name }) => name);
  for (const name of await namesOfParts(folder, names)) {
    const uri = below(folder, name);
    const isPart = kinds.has(name) || isYamlName(name) || hasTexts;
    const bytes = isPart && String(uri) !== String(file) && (await read(uri));
    const kind = kinds.get(name) ?? (isYamlName(name) ? "yaml" : "text");
    if (bytes) there.set(name, { kind, name, text: textOf(name, bytes) });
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

const refuse = async ({ refused, part }, { folder, file }, shownAs) => {
  const uri = part ? below(folder, shownAs.get(part) ?? part) : file;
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
    const isFolder = (await look(uri))?.type === Directory;
    if (isFolder) throw new Error(`No file was found for the parts in ${nameOf(uri)}.`);
    throw new Error(`There are no parts of ${nameOf(uri)}. Split it first.`);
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
