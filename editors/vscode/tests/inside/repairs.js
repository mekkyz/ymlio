const assert = require("node:assert/strict");
const vscode = require("vscode");
const { actionsAt, expectMarks, open, run, use } = require("./tools.js");

const titles = async (document, line) => (await actionsAt(document, line)).map(({ title }) => title);

module.exports = {
  "a repair makes a broken file readable": async () => {
    const { document } = await open("web:\n  image nginx\n  port: 80\n");
    await expectMarks(document, ["2:3 image nginx syntax error"]);
    const [first, second] = await titles(document, 2);
    assert.deepEqual([first, second], ["Repair: write a colon after the key", "Repair line 3: remove all spaces before it"]);
    await use(document, 2, first);
    assert.equal(document.getText(), "web:\n  image: nginx\n  port: 80\n");
    await expectMarks(document, []);
  },

  "the repair is also offered at the mark of another extension": async () => {
    const { document } = await open('a: "x\nb: 1\nc: 2\n');
    await expectMarks(document, ['1:4 "x syntax error']);
    assert.deepEqual(await titles(document, 3), []);
    const { Error } = vscode.DiagnosticSeverity;
    await vscode.commands.executeCommand("neighbour.mark", document.uri, [{ line: 2, from: 0, to: 4, severity: Error }]);
    await expectMarks(document, ['1:4 "x syntax note']);
    assert.deepEqual(await titles(document, 3), ['Repair: write " at the end of the value']);
    await vscode.commands.executeCommand("neighbour.mark", document.uri, []);
  },

  "a trap has edits and a comment that allows it": async () => {
    const { document } = await open("country: no\r\nversion: 3.10\r\n");
    await expectMarks(document, ["1:10 no boolean-word warning", "2:10 3.10 lost-zero warning"]);
    assert.deepEqual(await titles(document, 1), [
      'Write "no" in quotes',
      "Write false",
      'Allow it here with the comment "ymlio: ignore boolean-word"',
    ]);
    await use(document, 1, 'Write "no" in quotes');
    await expectMarks(document, ["2:10 3.10 lost-zero warning"]);
    await use(document, 2, 'Allow it here with the comment "ymlio: ignore lost-zero"');
    await expectMarks(document, []);
    assert.equal(document.getText(), 'country: "no"\r\nversion: 3.10 # ymlio: ignore lost-zero\r\n');
  },

  "a double key has no repair, only the comment": async () => {
    const { document } = await open("a: 1\na: 2\n");
    await expectMarks(document, ["2:1 a duplicate-key warning"]);
    assert.deepEqual(await titles(document, 2), ['Allow it here with the comment "ymlio: ignore duplicate-key"']);
  },

  "the command repairs the first mistake and can be undone": async () => {
    const text = "a: [1, 2\nb: 1\n";
    const { document } = await open(text);
    const messages = await run("repair", undefined, "Repair: write ] at the end of this line");
    assert.deepEqual(messages, [["Repair: write ] at the end of this line", "Repair: put quotes around the whole value"]]);
    assert.equal(document.getText(), "a: [1, 2]\nb: 1\n");
    await vscode.commands.executeCommand("undo");
    assert.equal(document.getText(), text);
    await open("a: 1\n");
    assert.deepEqual(await run("repair"), ["There is no mistake in this file."]);
    await open("a: 1\n{{ if x }}\nb: 1\n{{ end }}\n");
    assert.deepEqual(await run("repair"), ["This is a template, so it is not checked."]);
  },

  "nothing is repaired on save": async () => {
    const { document } = await open("a: no\nb 1\n");
    const setting = vscode.workspace.getConfiguration("editor", document);
    const actions = { "source.fixAll": "always", "source.fixAll.ymlio": "always" };
    await setting.update("codeActionsOnSave", actions, vscode.ConfigurationTarget.Workspace);
    const change = new vscode.WorkspaceEdit();
    change.insert(document.uri, new vscode.Position(0, 0), "# x\n");
    await vscode.workspace.applyEdit(change);
    await document.save();
    assert.equal(document.getText(), "# x\na: no\nb 1\n");
    await setting.update("codeActionsOnSave", undefined, vscode.ConfigurationTarget.Workspace);
  },
};
