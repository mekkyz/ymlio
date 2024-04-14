// Splits a file into parts in a folder beside it.
import * as vscode from "vscode";
import { below, compare, folderOf, modeFor, nameOf, namesIn, undo, write } from "./files.js";
import { printsOf } from "./memory.js";
import { about, ask, offer, plural, some } from "./messages.js";

const aboutAliases = "https://ymlio.com/docs/way-back/#values-that-services-share-with-an-anchor";

/** The part of the names whose first folder or file is there. */
export const share = (names, there) => names.filter((name) => there.has(name.split("/")[0])).length / names.length;

export const documentOf = async (uri) => {
  const document = uri ? await vscode.workspace.openTextDocument(uri) : vscode.window.activeTextEditor?.document;
  if (!document) throw new Error("Open a YAML file first.");
  if (document.isUntitled) throw new Error("Save the file first, the parts go into a folder beside it.");
  return document;
};

/** Without the ending, or `parts` for a file that has none. */
const stemOf = (name) => {
  const stem = name.replace(/^\.+/, "").replace(/\.[^.]*$/, "");
  return stem && stem !== name ? stem : "parts";
};

const short = (name) => name.replace(/\.ya?ml$/, "");

/** The question where to split, or the only place. A single file is only an answer if there is nothing better. */
const choosePlace = async (places, placeHolder) => {
  const useful = places.filter(({ names }) => names.length > 1);
  if (useful.length < 2) return useful[0] ?? places[0];
  const choices = useful.map((place) => ({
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
    if ((await ask(question, yes)) !== yes) return;
  }
  const written = await write(plan, await modeFor(file));
  const done = { file, folder, at: place.at };
  const earlier = memory.latest(done);
  await memory.keep({ ...done, parts: printsOf(files) });

  const count = plural(plan.targets.length, "file");
  const [first] = plan.targets;
  const isNew = written.files.length > 0;
  const what = isNew ? `${name} is split into ${count} in` : `${name} was split before, and nothing has changed in the ${count} in`;
  const aliases = notes.filter((note) => note.includes("is written out in full"));
  const more = notes.filter((note) => !aliases.includes(note));
  const message = [
    `${what} the folder ${nameOf(folder)}.`,
    ...(aliases.length ? ["Aliases are written out in full there."] : []),
    ...more.slice(0, 2).map((note) => about(name, note)),
  ].join(" ");
  const open = () => vscode.window.showTextDocument(below(folder, first.name));
  const takeBack = async () => {
    const kept = await undo(written);
    await (earlier.parts ? memory.keep(earlier) : memory.forget(done));
    if (kept.length) offer(`${some(kept)} stayed, because of the changes since the split.`);
  };
  const explain = () => vscode.env.openExternal(vscode.Uri.parse(aboutAliases));
  offer(message, {
    ...(first && { Open: open }),
    ...(isNew && { Undo: takeBack }),
    ...(aliases.length && { "About Aliases": explain }),
  });
};
