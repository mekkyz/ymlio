const vscode = require("vscode");

exports.activate = (context) => {
  const marks = vscode.languages.createDiagnosticCollection("neighbour");
  const mark = (uri, places) => {
    const all = places.map(({ line, from, to, severity, source = "YAML" }) => {
      const one = new vscode.Diagnostic(new vscode.Range(line, from, line, to), "wrong", severity);
      one.source = source;
      return one;
    });
    marks.set(uri, all);
  };
  context.subscriptions.push(marks, vscode.commands.registerCommand("neighbour.mark", mark));
};
