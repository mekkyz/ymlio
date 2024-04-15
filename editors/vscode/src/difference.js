// Shows a part beside its text in the large file.
import * as vscode from "vscode";
import { below, nameOf } from "./files.js";

const scheme = "ymlio-part";
const texts = new Map();

export const provider = [scheme, { provideTextDocumentContent: (uri) => texts.get(String(uri)) }];

export const showDifference = async (file, folder, { shown, part }) => {
  // another text needs another address, because VS Code keeps the old one
  const uri = vscode.Uri.from({ scheme, path: `/${shown}`, query: part?.print });
  texts.set(String(uri), part?.text ?? "");
  const title = `${shown} (${nameOf(file)} ↔ part)`;
  await vscode.commands.executeCommand("vscode.diff", uri, below(folder, shown), title, { preview: true });
};
