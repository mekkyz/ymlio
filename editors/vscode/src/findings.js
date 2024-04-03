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
const largest = 8 << 20;
const linesForButton = 100;

export const at = (document, [start, end]) => new vscode.Range(document.positionAt(start), document.positionAt(end));

/** False for old versions from git and other texts that nobody can change. */
const canChange = ({ uri }) => uri.scheme === "untitled" || vscode.workspace.fs.isWritableFileSystem(uri.scheme) === true;

export const isYaml = (document) => languages.includes(document.languageId) && canChange(document);

export class Findings {
  #library;
  #marks = vscode.languages.createDiagnosticCollection(source);
  #timers = new Map();
  #found = new Map();
  #listeners;

  constructor(library) {
    this.#library = library;
    const { workspace, languages, window } = vscode;
    this.#listeners = [
      this.#marks,
      workspace.onDidOpenTextDocument((document) => this.#plan(document, 0)),
      workspace.onDidChangeTextDocument(({ document }) => this.#plan(document, pause)),
      workspace.onDidCloseTextDocument((document) => this.#forget(document)),
      workspace.onDidChangeConfiguration((event) => {
        if (event.affectsConfiguration("ymlio")) this.checkAll();
      }),
      languages.onDidChangeDiagnostics(({ uris }) => this.#look(uris)),
      window.onDidChangeActiveTextEditor(() => this.#offerSplit()),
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

  async now(document) {
    clearTimeout(this.#timers.get(String(document.uri)));
    await this.#check(document);
    return this.of(document);
  }

  #plan(document, time) {
    if (!isYaml(document)) return;
    const key = String(document.uri);
    clearTimeout(this.#timers.get(key));
    this.#timers.set(key, setTimeout(() => this.#check(document).catch(() => {}), time));
  }

  async #check(document) {
    const { version, uri } = document;
    const text = document.getText();
    if (text.length > largest) throw new Error("This file is too large to be checked.");
    const ignored = vscode.workspace.getConfiguration("ymlio", document).get("ignore");
    const rules = Array.isArray(ignored) ? ignored.join(" ") : "";
    const answer = await this.#library.ask("check", text, rules);
    if (document.isClosed || document.version !== version) return;
    this.#found.set(String(uri), { ...answer, findings: surprising(answer.findings, document, text), version });
    this.#show(document);
    this.#offerSplit();
  }

  #forget(document) {
    const key = String(document.uri);
    clearTimeout(this.#timers.get(key));
    this.#timers.delete(key);
    this.#found.delete(key);
    this.#marks.delete(document.uri);
  }

  #look(uris) {
    const keys = new Set(uris.map(String));
    for (const document of vscode.workspace.textDocuments) {
      if (keys.has(String(document.uri)) && this.of(document)) this.#show(document);
    }
  }

  #show(document) {
    const others = vscode.languages.getDiagnostics(document.uri).filter((one) => one.source !== source);
    const marks = this.of(document).findings.map((finding) => mark(document, finding, others));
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

const mark = (document, finding, others) => {
  const range = at(document, [finding.start, finding.end]);
  const mark = new vscode.Diagnostic(range, finding.message, severity(finding, range, others));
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
const severity = (finding, range, others) => {
  const { Error, Warning, Information, Hint } = vscode.DiagnosticSeverity;
  if (finding.rule === "syntax") {
    const errors = others.filter(isSyntaxError);
    if (errors.some((other) => other.range.start.line === range.start.line)) return Hint;
    return errors.length ? Information : Error;
  }
  const isSame = (other) => other.severity <= Warning && other.range.isSingleLine && other.range.intersection(range);
  if (others.some(isSame)) return Hint;
  return finding.error ? Error : Warning;
};

/** An error of a schema says nothing about the syntax. */
export const isSyntaxError = ({ severity, source }) =>
  severity === vscode.DiagnosticSeverity.Error && !/schema|ymlio/i.test(source ?? "");
