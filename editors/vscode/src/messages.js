// Everything that is said to a person.
import * as vscode from "vscode";

const { window } = vscode;

/** VS Code makes a link of `[name](command:…)`, also if it comes from the text of a file. */
const plain = (text) => text.replaceAll("](", "] (");

export const plural = (count, word) => `${count} ${word}${count === 1 ? "" : "s"}`;

/** Some names on one line, such as `web, db and 3 more`. */
export const some = (names, most = 5) => {
  const shown = names.slice(0, most).join(", ");
  return names.length > most ? `${shown} and ${names.length - most} more` : shown;
};

/** A note of the library, which can start with the number of a line. */
export const about = (name, note) => `${name}${/^line \d/.test(note) ? "," : ":"} ${note}.`;

export const are = (list) => (list.length === 1 ? "is" : "are");

export const report = (error, ...buttons) => window.showErrorMessage(plain(error.message), ...buttons);

export const warn = (message) => window.showWarningMessage(plain(message));

/** A message with buttons. The command is done by then and does not wait for them. */
export const offer = (message, actions = {}) => {
  const answer = window.showInformationMessage(plain(message), ...Object.keys(actions));
  answer.then((button) => actions[button]?.()).then(undefined, report);
};

/** A question that has to be answered. Returns the button, `undefined` for none. */
export const ask = (question, ...buttons) => window.showWarningMessage(plain(question), { modal: true }, ...buttons);

/** The same without a window in front of the texts. Only errors stay there until somebody answers. */
export const askBeside = (question, ...buttons) => window.showErrorMessage(plain(question), ...buttons);
