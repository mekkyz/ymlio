import * as vscode from "vscode";
import { provider } from "./difference.js";
import { Findings, languages } from "./findings.js";
import { Library } from "./library.js";
import { Memory } from "./memory.js";
import { report } from "./messages.js";
import { putBack, saved } from "./put-back.js";
import { Repairs } from "./repairs.js";
import { split } from "./split.js";

export const activate = (context) => {
  const library = new Library(context.extensionUri);
  const findings = new Findings(library);
  const repairs = new Repairs(library, findings);
  const tools = { library, memory: new Memory(context.workspaceState), waiting: new Map() };

  const lookForFolder = () => {
    const document = vscode.window.activeTextEditor?.document;
    if (document) tools.memory.look(document.uri).catch(() => {});
  };
  lookForFolder();

  const command = (name, run) =>
    vscode.commands.registerCommand(`ymlio.${name}`, async (uri) => {
      try {
        await run(uri instanceof vscode.Uri ? uri : undefined);
      } catch (error) {
        report(error);
      }
    });
  // a command waits until the memory knows about the last saved file
  let last = Promise.resolve();
  const afterSaving = (document) => {
    last = last.then(() => saved(tools, document)).catch(() => {});
  };
  const writes = (run) => async (uri) => {
    if (!vscode.workspace.isTrusted) throw new Error("This writes files, so the folder has to be trusted first.");
    await last;
    await run(tools, uri).finally(lookForFolder);
  };
  const selector = languages.map((language) => ({ language }));
  context.subscriptions.push(
    library,
    findings,
    vscode.languages.registerCodeActionsProvider(selector, repairs, Repairs.kinds),
    vscode.workspace.onDidSaveTextDocument(afterSaving),
    vscode.workspace.registerTextDocumentContentProvider(...provider),
    vscode.workspace.onDidDeleteFiles(lookForFolder),
    vscode.window.onDidChangeActiveTextEditor(lookForFolder),
    command("repair", () => repairs.repairFile()),
    command("split", writes(split)),
    command("putBack", writes(putBack)),
  );
};
