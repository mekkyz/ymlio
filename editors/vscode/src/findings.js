// Checks a text after a pause while typing and marks what was found.
import * as vscode from "vscode";
import { surprising } from "./kinds.js";

export const source = "ymlio";
export const languages = [
  "yaml",
  "dockercompose",
  "github-actions-workflow",
  "azure-pipelines",
  "ansible",
  "home-assistant",
  "manifest-yaml",
  "spring-boot-properties-yaml",
];

const pause = 500;
/** A line that somebody is still writing gets no red mark before that. */
const pauseInLine = 2000;
const largest = 8 << 20;
const linesForButton = 100;

export const at = (document, [start, end]) => new vscode.Range(document.positionAt(start), document.positionAt(end));

/** False for old versions from git and other texts that nobody can change. */
const canChange = ({ uri }) => uri.scheme === "untitled" || vscode.workspace.fs.isWritableFileSystem(uri.scheme) === true;

const isYaml = (document) => languages.includes(document.languageId) && canChange(document);

export class Findings {
  #library;
  #marks = vscode.languages.createDiagnosticCollection(source);
  #timers = new Map();
  #found = new Map();
  #changed = new Map();
  #listeners;

  constructor(library) {
    this.#library = library;
    const { workspace, languages, window } = vscode;
    this.#listeners = [
      this.#marks,
      workspace.onDidOpenTextDocument((document) => this.#plan(document, 0)),
      workspace.onDidChangeTextDocument((event) => this.#change(event)),
      workspace.onDidCloseTextDocument((document) => this.#forget(document)),
      workspace.onDidChangeConfiguration((event) => {
        if (event.affectsConfiguration("ymlio")) this.checkAll();
      }),
      languages.onDidChangeDiagnostics(({ uris }) => this.#look(uris)),
      window.onDidChangeActiveTextEditor(() => this.#offerSplit()),
      window.onDidChangeTextEditorSelection(({ textEditor }) => this.#leave(textEditor.document)),
    ];
    this.checkAll();
  }

  dispose() {
    this.#timers.forEach(clearTimeout);
    for (const listener of this.#listeners) listener.dispose();
  }

  checkAll() {
    for (const document of vscode.workspace.textDocuments) this.#plan(document, 0);
  }

  /** What was found in this version of the text, `undefined` if it is not checked. */
  of(document) {
    const found = this.#found.get(String(document.uri));
    return found?.version === document.version ? found : undefined;
  }

  /** The findings on these lines, and the mistake of the file wherever it is, each with its mark. */
  on(document, { start, end }) {
    const found = this.of(document);
    if (!found) return [];
    const from = document.offsetAt(start.with({ character: 0 }));
    const to = document.offsetAt(document.lineAt(end).range.end);
    const isHere = ({ finding }) => finding.rule === "syntax" || (finding.start <= to && finding.end >= from);
    return found.findings.map((finding, index) => ({ finding, mark: found.marks[index] })).filter(isHere);
  }

  async now(document) {
    const key = String(document.uri);
    clearTimeout(this.#timers.get(key));
    this.#timers.delete(key);
    await this.#check(document);
    return this.of(document);
  }

  #plan(document, time) {
    if (!isYaml(document)) return;
    this.#later(document, time, () => this.#check(document).catch(() => {}));
  }

  #later(document, time, run) {
    const key = String(document.uri);
    clearTimeout(this.#timers.get(key));
    const start = () => {
      this.#timers.delete(key);
      run();
    };
    this.#timers.set(key, setTimeout(start, time));
  }

  /** A mark on the changed line may be wrong now, so there the pause is as short as the check. */
  #change({ document, contentChanges }) {
    if (!contentChanges.length || !isYaml(document)) return;
    const key = String(document.uri);
    this.#changed.set(key, Date.now());
    const isTouched = ({ range }) =>
      contentChanges.some(({ range: { start, end } }) => start.line <= range.end.line && end.line >= range.start.line);
    const { marks = [], time } = this.#found.get(key) ?? {};
    this.#plan(document, marks.some((mark) => mark && isTouched(mark)) ? Math.min(pause, 4 * time) : pause);
  }

  #leave(document) {
    if (this.of(document)?.isWaiting) this.#show(document);
  }

  async #check(document) {
    const { version, uri } = document;
    const text = document.getText();
    if (text.length > largest) throw new Error("This file is too large to be checked.");
    const ignored = vscode.workspace.getConfiguration("ymlio", document).get("ignore");
    const rules = Array.isArray(ignored) ? ignored.join(" ") : "";
    const start = Date.now();
    const answer = await this.#library.ask("check", text, rules);
    if (document.isClosed || document.version !== version) return;
    const findings = surprising(answer.findings, document, text);
    this.#found.set(String(uri), { ...answer, findings, version, time: Date.now() - start });
    this.#show(document);
    this.#offerSplit();
  }

  #forget(document) {
    const key = String(document.uri);
    clearTimeout(this.#timers.get(key));
    for (const map of [this.#timers, this.#found, this.#changed]) map.delete(key);
    this.#marks.delete(document.uri);
  }

  #look(uris) {
    const keys = new Set(uris.map(String));
    for (const document of vscode.workspace.textDocuments) {
      if (keys.has(String(document.uri)) && this.of(document)) this.#show(document);
    }
  }

  #show(document) {
    const key = String(document.uri);
    const found = this.of(document);
    const all = vscode.languages.getDiagnostics(document.uri).filter((one) => one.source !== source);
    const hasError = all.some(isSyntaxError);
    const others = new Map(all.map(({ range }) => [range.start.line, []]));
    for (const other of all) others.get(other.range.start.line).push(other);
    found.marks = found.findings.map((finding) => mark(document, finding, others, hasError));

    const rest = (this.#changed.get(key) ?? 0) + pauseInLine - Date.now();
    const mistake = found.findings.findIndex(({ rule }) => rule === "syntax");
    found.isWaiting = rest > 0 && mistake >= 0 && lineOfCursor(document) === found.marks[mistake].range.start.line;
    if (found.isWaiting) found.marks[mistake] = undefined;
    if (found.isWaiting && !this.#timers.has(key)) this.#later(document, rest, () => this.#look([document.uri]));

    const marks = found.marks.filter(Boolean);
    const known = this.#marks.get(document.uri) ?? [];
    // setting them again would call this again
    if (JSON.stringify(marks) !== JSON.stringify(known)) this.#marks.set(document.uri, marks);
  }

  #offerSplit() {
    const document = vscode.window.activeTextEditor?.document;
    const found = document && this.of(document);
    const canSplit = Boolean(found) && found.parts > 1 && document.lineCount >= linesForButton;
    vscode.commands.executeCommand("setContext", "ymlio.canSplit", canSplit);
  }
}

const lineOfCursor = (document) => {
  const editor = vscode.window.activeTextEditor;
  return editor?.document === document ? editor.selection.active.line : undefined;
};

const mark = (document, finding, others, hasError) => {
  const range = at(document, [finding.start, finding.end]);
  const sameLine = others.get(range.start.line) ?? [];
  const mark = new vscode.Diagnostic(range, finding.message, severity(finding, range, sameLine, hasError));
  mark.source = source;
  if (finding.rule) {
    mark.code = { value: finding.rule, target: vscode.Uri.parse(`https://ymlio.com/docs/lint/#${finding.rule}`) };
  }
  if (finding.first) {
    const first = new vscode.Location(document.uri, at(document, finding.first));
    mark.relatedInformation = [new vscode.DiagnosticRelatedInformation(first, "The first one is here.")];
  }
  return mark;
};

/** A mark of another extension at the same place is enough, so ours becomes a hint. */
const severity = (finding, range, others, hasError) => {
  const { Error, Warning, Information, Hint } = vscode.DiagnosticSeverity;
  if (finding.rule === "syntax") {
    if (others.some(isSyntaxError)) return Hint;
    return hasError ? Information : Error;
  }
  const isSame = (other) => other.severity <= Warning && other.range.isSingleLine && other.range.intersection(range);
  if (others.some(isSame)) return Hint;
  return finding.error ? Error : Warning;
};

/** An error of a schema says nothing about the syntax. */
export const isSyntaxError = ({ severity, source }) =>
  severity === vscode.DiagnosticSeverity.Error && !/schema|ymlio/i.test(source ?? "");
