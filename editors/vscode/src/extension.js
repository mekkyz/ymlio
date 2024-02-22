import * as vscode from "vscode";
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
    await run(tools, uri);
  };
  const selector = languages.map((language) => ({ language }));
  context.subscriptions.push(
    library,
    findings,
    vscode.languages.registerCodeActionsProvider(selector, repairs, Repairs.kinds),
    vscode.workspace.onDidSaveTextDocument(afterSaving),
    command("repair", () => repairs.repairFile()),
    command("split", writes(split)),
    command("putBack", writes(putBack)),
  );
};
