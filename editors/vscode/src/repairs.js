// Offers the repairs of mistakes and traps. A repair is a guess, so nothing is ever changed without a click.
import * as vscode from "vscode";
import { at, isSyntaxError } from "./findings.js";
import { are, offer, plural, warn } from "./messages.js";

const { QuickFix } = vscode.CodeActionKind;
/** More than that are only asked for if everything is selected. */
const mostTraps = 10;

const changeOf = (document, edits) => {
  const change = new vscode.WorkspaceEdit();
  for (const [start, end, text] of edits) change.replace(document.uri, at(document, [start, end]), text);
  return change;
};

const lineOf = (document, finding) => document.positionAt(finding.start).line + 1;

/** Such as `Repair: write a colon after the key`. A line is only named if it is not the marked one. */
const titleOf = (repair, marked) => {
  const steps = repair.steps.map(({ line, hint }, index) => {
    const [word, colon] = index ? ["then", ""] : ["Repair", ":"];
    return line === marked ? `${word}${colon} ${hint}` : `${word} line ${line}: ${hint}`;
  });
  return steps.join(", ");
};

export class Repairs {
  static kinds = { providedCodeActionKinds: [QuickFix] };
  #library;
  #findings;
  #last = {};

  constructor(library, findings) {
    this.#library = library;
    this.#findings = findings;
  }

  async provideCodeActions(document, range, context) {
    const all = this.#findings.on(document, range);
    const mistake = all.find(({ finding }) => finding.rule === "syntax");
    // also at the mark of another extension
    const isHere =
      mistake && (lineOf(document, mistake.finding) === range.start.line + 1 || context.diagnostics.some(isSyntaxError));
    const isTrap = ({ finding: { rule, start, end } }) =>
      rule && rule !== "syntax" && at(document, [start, end]).intersection(range);
    const actions = await Promise.all([
      isHere ? this.#ofMistake(document, mistake) : [],
      ...all.filter(isTrap).slice(0, mostTraps).map((trap) => this.#ofTrap(document, trap)),
    ]);
    return actions.flat();
  }

  async #ofMistake(document, { finding, mark }) {
    const repairs = await this.#repairs(document);
    const marked = lineOf(document, finding);
    return repairs.map((repair) => action(document, titleOf(repair, marked), repair.edits, mark));
  }

  async #ofTrap(document, { finding, mark }) {
    const { version } = document;
    const { rule, start } = finding;
    const { fixes, allow } = await this.#library.ask("fixes", document.getText(), rule, String(start));
    if (document.version !== version) return [];
    const actions = fixes.map(({ title, edits }) => action(document, title, edits, mark));
    if (allow) actions.push(action(document, `Allow it here with the comment "ymlio: ignore ${rule}"`, allow, mark));
    return actions;
  }

  /** Looking for them can take a second in a large file, so the last answer is kept. */
  async #repairs(document) {
    const { uri, version } = document;
    if (this.#last.uri !== uri || this.#last.version !== version) {
      this.#last = { uri, version, repairs: this.#library.ask("repairs", document.getText()) };
      this.#last.repairs.catch(() => (this.#last = {}));
    }
    const repairs = await this.#last.repairs;
    return document.version === version ? repairs : [];
  }

  /** The command: the first mistake of the file in the editor. */
  async repairFile() {
    const editor = vscode.window.activeTextEditor;
    if (!editor) return;
    const { document } = editor;
    const found = await this.#findings.now(document);
    if (!found) return;
    const mistake = found.findings.find((finding) => finding.rule === "syntax");
    const show = (start) => {
      const place = document.positionAt(start);
      editor.selection = new vscode.Selection(place, place);
      editor.revealRange(new vscode.Range(place, place), vscode.TextEditorRevealType.InCenterIfOutsideViewport);
    };
    if (!mistake) {
      const { template, findings } = found;
      if (template) return offer("This is a template, so it is not checked.");
      if (!findings.length) return offer("There is no mistake in this file.");
      show(findings[0].start);
      const places = `${plural(findings.length, "place")} ${are(findings)}`;
      return offer(`There is no syntax mistake. ${places} marked, and the light bulb there shows what can be done.`);
    }
    const line = lineOf(document, mistake);
    const repairs = await this.#repairs(document);
    if (!repairs.length) {
      warn(`No repair was found for line ${line}. ${mistake.message}`);
      return;
    }
    const choices = repairs.map((repair) => ({ label: titleOf(repair, line), repair }));
    const placeHolder = `Line ${line}: ${mistake.message}`;
    const choice = choices.length === 1 ? choices[0] : await vscode.window.showQuickPick(choices, { placeHolder });
    if (!choice || document.version !== found.version) return;
    const [[start]] = choice.repair.edits;
    await vscode.workspace.applyEdit(changeOf(document, choice.repair.edits));
    show(start);
  }
}

const action = (document, title, edits, mark) => {
  const action = new vscode.CodeAction(title, QuickFix);
  action.edit = changeOf(document, edits);
  if (mark) action.diagnostics = [mark];
  return action;
};
