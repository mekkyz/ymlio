// What the tests inside of VS Code share.
const vscode = require("vscode");

const { workspace, window, languages, commands, Uri } = vscode;

const wait = (time) => new Promise((resolve) => setTimeout(resolve, time));

const until = async (what, get, longest = 20_000) => {
  const end = Date.now() + longest;
  for (;;) {
    const found = await get();
    if (found) return found;
    if (Date.now() > end) throw new Error(`waited too long for ${what}`);
    await wait(30);
  }
};

let number = 0;

/** A folder of its own for every test. */
const newFolder = () => Uri.joinPath(workspace.workspaceFolders[0].uri, `test-${++number}`);

const encode = (text) => new TextEncoder().encode(text);
const save = (folder, name, text) => workspace.fs.writeFile(Uri.joinPath(folder, name), encode(text));
const load = async (folder, name) => new TextDecoder().decode(await workspace.fs.readFile(Uri.joinPath(folder, name)));
const isThere = (uri) => workspace.fs.stat(uri).then(() => true, () => false);

const names = async (folder, before = "") => {
  const entries = await workspace.fs.readDirectory(Uri.joinPath(folder, before));
  const all = entries.map(([name, type]) => (type === vscode.FileType.Directory ? names(folder, `${before}${name}/`) : [before + name]));
  return (await Promise.all(all)).flat().sort();
};

/** Opens a new file in the editor. */
const open = async (text, name = "file.yml", folder = newFolder()) => {
  await save(folder, name, text);
  const document = await workspace.openTextDocument(Uri.joinPath(folder, name));
  await window.showTextDocument(document);
  return { folder, document };
};

const marksOf = (document) => languages.getDiagnostics(document.uri).filter(({ source }) => source === "ymlio");

/** The marks as `line:column text rule severity`, as soon as they are what is expected. */
const expectMarks = async (document, expected) => {
  const severities = ["error", "warning", "note", "hint"];
  const show = ({ range, code, severity }) =>
    `${range.start.line + 1}:${range.start.character + 1} ${document.getText(range)} ${code?.value ?? "-"} ${severities[severity]}`;
  let shown;
  const isExpected = () => {
    shown = JSON.stringify(marksOf(document).map(show));
    return shown === JSON.stringify(expected);
  };
  await until("marks", isExpected).catch(() => {
    throw new Error(`expected ${JSON.stringify(expected)}, but there is ${shown}`);
  });
};

const actionsAt = async (document, line) => {
  const range = document.lineAt(line - 1).range;
  const get = () => commands.executeCommand("vscode.executeCodeActionProvider", document.uri, range);
  // VS Code cancels it on a slow computer if something else has changed
  const all = await get().then(undefined, get);
  return all.filter(({ kind, edit }) => kind?.value === "quickfix" && edit);
};

const use = async (document, line, title) => {
  const actions = await actionsAt(document, line);
  const action = actions.find((action) => action.title === title);
  if (!action) throw new Error(`no "${title}" in ${JSON.stringify(actions.map(({ title }) => title))}`);
  await workspace.applyEdit(action.edit);
};

const original = {};
for (const name of ["showQuickPick", "showWarningMessage", "showInformationMessage", "showErrorMessage"]) {
  original[name] = window[name];
}

/** Runs a command and answers its questions in this order. Returns all messages. An answer can be a function that does something first. */
const run = async (command, uri, ...answers) => {
  const messages = [];
  const buttonsAtWork = [];
  /** A promise that also remembers what a button starts. */
  const reply = (answer) => ({
    then(run, fail) {
      const work = Promise.resolve(answer).then(run, fail);
      buttonsAtWork.push(work);
      return work;
    },
  });
  const take = (message, ...rest) => {
    messages.push(message);
    const isQuestion = rest[0]?.modal;
    const buttons = isQuestion ? rest.slice(1) : rest;
    if (typeof answers[0] === "function") return reply(answers.shift()());
    if (buttons.includes(answers[0])) return reply(answers.shift());
    if (isQuestion) throw new Error(`no answer for "${message}" ${JSON.stringify(buttons)}`);
    return reply(undefined);
  };
  window.showQuickPick = async (choices) => {
    messages.push(choices.map(({ label, description }) => (description ? `${label}: ${description}` : label)));
    const choice = choices.find(({ label }) => label === answers[0]);
    if (!choice) throw new Error(`no answer for ${JSON.stringify(messages.at(-1))}`);
    answers.shift();
    return choice;
  };
  for (const name of ["showWarningMessage", "showInformationMessage", "showErrorMessage"]) window[name] = take;
  try {
    await commands.executeCommand(`ymlio.${command}`, uri);
    // the extension reports an error itself
    while (buttonsAtWork.length) await buttonsAtWork.shift().catch(() => {});
  } finally {
    Object.assign(window, original);
  }
  if (answers.length) throw new Error(`not asked for ${answers}, messages: ${JSON.stringify(messages)}`);
  return messages;
};

const type = async (document, line, column, text, length = 0) => {
  const change = new vscode.WorkspaceEdit();
  change.replace(document.uri, new vscode.Range(line - 1, column - 1, line - 1, column - 1 + length), text);
  await workspace.applyEdit(change);
};

module.exports = { wait, until, newFolder, save, load, isThere, names, open, marksOf, expectMarks, actionsAt, use, run, type };
