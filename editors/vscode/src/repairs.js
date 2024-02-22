// Offers the repairs of mistakes and traps. A repair is a guess, so nothing is ever changed without a click.
import * as vscode from "vscode";
import { at, isSyntaxError, source } from "./findings.js";
import { offer, warn } from "./messages.js";

const { QuickFix } = vscode.CodeActionKind;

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
    const found = this.#findings.of(document);
    if (!found) return [];
    const marks = vscode.languages.getDiagnostics(document.uri).filter((mark) => mark.source === source);
    const actions = found.findings.map((finding) => {
      const place = at(document, [finding.start, finding.end]);
      const mark = marks.find((mark) => mark.range.isEqual(place));
      if (finding.rule === "syntax") {
        // also at the mark of another extension
        const isHere = place.start.line === range.start.line || context.diagnostics.some(isSyntaxError);
        return isHere ? this.#ofMistake(document, finding, mark) : [];
      }
      return finding.rule && place.intersection(range) ? this.#ofTrap(document, finding, mark) : [];
    });
    return (await Promise.all(actions)).flat();
  }

  async #ofMistake(document, finding, mark) {
    const repairs = await this.#repairs(document);
    const marked = lineOf(document, finding);
    return repairs.map((repair) => action(document, titleOf(repair, marked), repair.edits, mark));
  }

  async #ofTrap(document, finding, mark) {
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
    if (!mistake) {
      offer(found.template ? "This is a template, so it is not checked." : "There is no mistake in this file.");
      return;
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
    const [start] = choice.repair.edits[0];
    const place = document.positionAt(start);
    await vscode.workspace.applyEdit(changeOf(document, choice.repair.edits));
    editor.selection = new vscode.Selection(place, place);
    editor.revealRange(new vscode.Range(place, place), vscode.TextEditorRevealType.InCenterIfOutsideViewport);
  }
}

const action = (document, title, edits, mark) => {
  const action = new vscode.CodeAction(title, QuickFix);
  action.edit = changeOf(document, edits);
  if (mark) action.diagnostics = [mark];
  return action;
};
