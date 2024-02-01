const assert = require("node:assert/strict");
const vscode = require("vscode");
const { expectMarks, names, open, run, use } = require("./tools.js");

module.exports = {
  "an untrusted folder is checked and repaired, but no file is written": async () => {
    assert.equal(vscode.workspace.isTrusted, false);
    const { folder, document } = await open("a: no\nb: {c: 1}\n", "x.yml");
    await expectMarks(document, ["1:4 no boolean-word warning"]);
    await use(document, 1, "Write false");
    assert.equal(document.isDirty, true);
    for (const command of ["split", "putBack"]) {
      const messages = await run(command, document.uri);
      assert.deepEqual(messages, ["This writes files, so the folder has to be trusted first."]);
    }
    assert.deepEqual(await names(folder), ["x.yml"]);
  },
};
