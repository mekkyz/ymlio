// Splits a file into parts in a folder beside it.
import * as vscode from "vscode";
import { below, compare, folderOf, modeFor, nameOf, namesIn, undo, write } from "./files.js";
import { printsOf } from "./memory.js";

const aboutAliases = "https://ymlio.com/docs/way-back/#values-that-services-share-with-an-anchor";

export const plural = (count, word) => `${count} ${word}${count === 1 ? "" : "s"}`;

/** Some names on one line, such as `web, db and 3 more`. */
export const some = (names, most = 5) => {
  const shown = names.slice(0, most).join(", ");
  return names.length > most ? `${shown} and ${names.length - most} more` : shown;
};

export const report = (error) => vscode.window.showErrorMessage(error.message);

/** A message with buttons. The command is done by then and does not wait for them. */
export const offer = (message, actions) => {
  const answer = vscode.window.showInformationMessage(message, ...Object.keys(actions));
  answer.then((button) => actions[button]?.()).then(undefined, report);
};

/** The part of the names whose first folder or file is there. */
export const share = (names, there) => names.filter((name) => there.has(name.split("/")[0])).length / names.length;

export const documentOf = async (uri) => {
  const document = uri ? await vscode.workspace.openTextDocument(uri) : vscode.window.activeTextEditor?.document;
  if (!document) throw new Error("Open a YAML file first.");
  return document;
};

/** Without the ending, or `parts` for a file that has none. */
const stemOf = (name) => {
  const stem = name.replace(/^\.+/, "").replace(/\.[^.]*$/, "");
  return stem && stem !== name ? stem : "parts";
};

const short = (name) => name.replace(/\.ya?ml$/, "");

/** The question where to split, or the only place. */
export const choosePlace = async (places, placeHolder) => {
  if (places.length < 2) return places[0];
  const choices = places.map((place) => ({
    label: place.shown || "the whole file",
    description: `${plural(place.names.length, "file")} (${some(place.names.map(short), 3)})`,
    place,
  }));
  return (await vscode.window.showQuickPick(choices, { placeHolder }))?.place;
};

/** The folder beside the file. If there is one with other things in it, the name of the file goes in front. */
const folderFor = async (file, { folder, names }) => {
  const stem = stemOf(nameOf(file));
  const usual = below(folderOf(file), folder ?? stem);
  const there = await namesIn(usual);
  const isFree = !there.size || share(names, there) > 0;
  return isFree ? usual : below(folderOf(file), folder ? `${stem}-${folder}` : `${stem}-parts`);
};

export const split = async ({ library, memory }, uri) => {
  const document = await documentOf(uri);
  if (document.isUntitled) throw new Error("Save the file first, the parts go into a folder beside it.");
  const [file, text, name] = [document.uri, document.getText(), nameOf(document.uri)];
  const { places, refused } = await library.ask("places", text);
  if (refused) throw new Error(`${name} cannot be split: ${refused}`);
  const place = await choosePlace(places, `Split ${name} at`);
  if (!place) return;
  const { files, notes, refused: reason } = await library.ask("split", text, place.at);
  if (reason) throw new Error(`${name} cannot be split: ${reason}`);

  const folder = await folderFor(file, place);
  const plan = await compare(folder, files);
  const others = plan.targets.filter((target) => target.before && !target.isSame).map((target) => target.name);
  const unsaved = vscode.workspace.textDocuments.filter((one) => one.isDirty).map((one) => String(one.uri));
  const changed = others.find((name) => unsaved.includes(String(below(folder, name))));
  if (changed) throw new Error(`${changed} has changes that are not saved. Save or undo them first.`);
  if (others.length) {
    const yes = `Overwrite ${plural(others.length, "File")}`;
    const question = `The folder ${nameOf(folder)} has other content in ${some(others)}.`;
    if ((await vscode.window.showWarningMessage(question, { modal: true }, yes)) !== yes) return;
  }
  const written = await write(plan, await modeFor(file));
  const done = { file, folder, at: place.at };
  const earlier = memory.latest(done);
  await memory.keep({ ...done, parts: printsOf(files) });

  const count = plural(plan.targets.length, "file");
  const [first] = plan.targets;
  const isNew = written.files.length > 0;
  const what = isNew ? `${name} is split into ${count} in` : `${name} was split before, and nothing has changed in the ${count} in`;
  const message = [`${what} the folder ${nameOf(folder)}.`, ...explain(notes, name)].join(" ");
  const open = () => vscode.window.showTextDocument(below(folder, first.name));
  const takeBack = async () => {
    const kept = await undo(written);
    await (earlier.parts ? memory.keep(earlier) : memory.forget(done));
    if (kept.length) offer(`${some(kept)} stayed, because of the changes since the split.`, {});
  };
  offer(message, { ...(first && { Open: open }), ...(isNew && { Undo: takeBack }) });
};

const explain = (notes, name) => {
  const others = notes.filter((note) => !note.includes("is written out in full"));
  const hasAliases = others.length < notes.length;
  return [
    ...(hasAliases ? [`Aliases are written out in full there ([what that means](${aboutAliases})).`] : []),
    ...(others.length ? [`${name}, ${some(others, 2)}.`] : []),
  ];
};
