const assert = require("node:assert/strict");
const vscode = require("vscode");
const { isThere, load, names, open, run, save, until } = require("./tools.js");

const { joinPath } = vscode.Uri;

const shop = `name: shop
services:

  # the page
  web:
    image: nginx:1.27   # pinned
    ports: ["80:80"]

  db:
    image: "postgres:17"

volumes: {}
`;

const splitShop = async (text = shop) => {
  const { folder, document } = await open(text, "compose.yml");
  await run("split", document.uri, "services");
  const part = (name) => joinPath(folder, "services", name);
  const change = async (name, from, to) => save(folder, `services/${name}`, (await load(folder, `services/${name}`)).replace(from, to));
  const edit = async (from, to) => {
    const start = document.getText().indexOf(from);
    const edit = new vscode.WorkspaceEdit();
    const range = new vscode.Range(document.positionAt(start), document.positionAt(start + from.length));
    edit.replace(document.uri, range, to);
    await vscode.workspace.applyEdit(edit);
    await document.save();
  };
  return { folder, document, part, change, edit };
};

const nothingToDo = "compose.yml and its parts are the same, there is nothing to put back.";
const isBack = (name) => `${name} is back in compose.yml, which is not saved yet.`;

/** Somebody who never split this file here. */
const forgetAll = async (folder) => {
  const other = joinPath(folder, "..", `${folder.path.split("/").at(-1)}-copy`);
  await vscode.workspace.fs.copy(folder, other);
  const document = await vscode.workspace.openTextDocument(joinPath(other, "compose.yml"));
  return { folder: other, document };
};

module.exports = {
  "splitting and putting back leaves the same bytes": async () => {
    for (const text of [shop, shop.replaceAll("\n", "\r\n"), shop.trimEnd()]) {
      const { folder, document, part } = await splitShop(text);
      for (const uri of [document.uri, part("web.yml"), joinPath(folder, "services")]) {
        assert.deepEqual(await run("putBack", uri), [nothingToDo]);
      }
      assert.equal(document.isDirty, false);
      assert.equal(await load(folder, "compose.yml"), text);
    }
  },

  "a changed part changes its line, unsaved, and one undo takes it back": async () => {
    for (const text of [shop, shop.replaceAll("\n", "\r\n")]) {
      const { folder, document, part, change } = await splitShop(text);
      await change("web.yml", "1.27", "1.29");
      assert.deepEqual(await run("putBack", part("web.yml")), [isBack("web.yml")]);
      assert.equal(document.getText(), text.replace("1.27", "1.29"));
      assert.equal(document.isDirty, true);
      assert.equal(await load(folder, "compose.yml"), text);
      await vscode.commands.executeCommand("undo");
      assert.equal(document.getText(), text);
      assert.deepEqual(await run("putBack", document.uri, "Save"), [isBack("web.yml")]);
      await until("the saved file", async () => (await load(folder, "compose.yml")) === text.replace("1.27", "1.29"));
    }
  },

  "the first changed line is on the screen": async () => {
    const fillers = Array.from({ length: 300 }, (_, index) => `  extra-${index}:\n    image: busybox\n`).join("");
    const { document, change } = await splitShop(shop.replace("volumes: {}", `${fillers}  last:\n    image: mine:1\n`));
    await change("last.yml", "mine:1", "mine:2");
    await run("putBack", document.uri);
    const line = document.positionAt(document.getText().indexOf("mine:2")).line;
    const isShown = () => vscode.window.activeTextEditor.visibleRanges.some(({ start, end }) => start.line <= line && line <= end.line);
    await until("the changed line", isShown);
  },

  "the changes can be compared with the saved file": async () => {
    const { document, change } = await splitShop();
    await change("db.yml", "17", "18");
    await run("putBack", document.uri, "Show Changes");
    const tab = await until("the comparison", () => {
      const { input } = vscode.window.tabGroups.activeTabGroup.activeTab;
      return input instanceof vscode.TabInputTextDiff && input;
    });
    assert.equal(String(tab.modified), String(document.uri));
    await vscode.commands.executeCommand("workbench.action.closeActiveEditor");
  },

  "a second change of the same part needs no question": async () => {
    const { document, change } = await splitShop();
    await change("web.yml", "1.27", "1.28");
    await run("putBack", document.uri, "Save");
    await change("web.yml", "1.28", "1.29");
    assert.deepEqual(await run("putBack", document.uri), [isBack("web.yml")]);
    assert.match(document.getText(), /nginx:1\.29/);
    await document.save();
  },

  "if only the big file has changed, it stays, and the part can be written again": async () => {
    const { folder, document, edit } = await splitShop();
    await edit("1.27", "1.30");
    const messages = await run("putBack", document.uri, "Write web.yml Again");
    assert.deepEqual(messages, ["compose.yml is newer than web.yml, so it stays as it is."]);
    assert.match(document.getText(), /1\.30/);
    assert.match(await load(folder, "services/web.yml"), /1\.30/);
    assert.deepEqual(await run("putBack", document.uri), [nothingToDo]);
  },

  "one part is newer and the other one older": async () => {
    const { document, change, edit } = await splitShop();
    await edit("1.27", "1.30");
    await change("db.yml", "17", "18");
    const messages = await run("putBack", document.uri);
    assert.deepEqual(messages, [`${isBack("db.yml")} web.yml is older than compose.yml and stayed out.`]);
    assert.equal(document.getText(), shop.replace("1.27", "1.30").replace("17", "18"));
    await document.save();
  },

  "if both have changed, there is a question": async () => {
    for (const [answer, expected] of [["Take the Part", "1.28"], ["Keep compose.yml", "1.30"]]) {
      const { document, change, edit } = await splitShop();
      await edit("1.27", "1.30");
      await change("web.yml", "1.27", "1.28");
      const messages = await run("putBack", document.uri, answer);
      assert.equal(messages[0], "web.yml and compose.yml have both changed since the split.");
      assert.ok(document.getText().includes(`nginx:${expected}`));
      await document.save();
    }
  },

  "on another computer the parts are found by their names, and there is a question": async () => {
    const { folder, change } = await splitShop();
    await change("web.yml", "1.27", "1.28");
    const copy = await forgetAll(folder);
    const messages = await run("putBack", joinPath(copy.folder, "services/db.yml"), "Take the Part");
    assert.deepEqual(messages, [
      "web.yml and compose.yml are different, and it is not known which one is newer.",
      isBack("web.yml"),
    ]);
    assert.equal(copy.document.getText(), shop.replace("1.27", "1.28"));
    await copy.document.save();
  },

  "an entry only goes after a question": async () => {
    const { folder, document, part } = await splitShop();
    await vscode.workspace.fs.delete(part("db.yml"));
    const question = "db.yml is gone. Delete it from compose.yml too?";
    const kept = await run("putBack", document.uri, "Keep", "Write db.yml Again");
    assert.deepEqual(kept, [question, "compose.yml is newer than db.yml, so it stays as it is."]);
    assert.deepEqual(await names(folder), ["compose.yml", "services/db.yml", "services/web.yml"]);
    await vscode.workspace.fs.delete(part("db.yml"));
    assert.deepEqual(await run("putBack", document.uri, "Delete from compose.yml"), [question, isBack("db.yml")]);
    assert.equal(document.getText(), shop.replace('  db:\n    image: "postgres:17"\n\n', ""));
    await document.save();
  },

  "a new file becomes a new entry, and a deleted entry does not come back": async () => {
    const { folder, document, edit } = await splitShop();
    await save(folder, "services/cache.yml", "image: redis\n");
    assert.deepEqual(await run("putBack", document.uri, "Save"), [isBack("cache.yml")]);
    assert.match(document.getText(), / {2}cache\.yml:\n {4}image: redis\n| {2}cache:\n {4}image: redis\n/);
    await edit('  db:\n    image: "postgres:17"\n', "");
    assert.deepEqual(await run("putBack", document.uri), [nothingToDo]);
  },

  "unsaved parts are saved first": async () => {
    const { document, part } = await splitShop();
    const web = await vscode.workspace.openTextDocument(part("web.yml"));
    const change = new vscode.WorkspaceEdit();
    change.insert(web.uri, new vscode.Position(web.lineCount - 1, 0), "init: true\n");
    await vscode.workspace.applyEdit(change);
    const messages = await run("putBack", document.uri, "Save and Go On");
    assert.deepEqual(messages, ["web.yml is not saved.", isBack("web.yml")]);
    assert.match(document.getText(), / {4}init: true\n/);
    await document.save();
  },

  "a broken part changes nothing and leads to the mistake": async () => {
    const { document, change } = await splitShop();
    await change("db.yml", '17"', "17");
    const messages = await run("putBack", document.uri, "Open");
    assert.match(messages[0], /^Nothing is put back\. db\.yml, line 1: the quote " is never closed\./);
    assert.equal(document.isDirty, false);
    await until("the broken part", () => vscode.window.activeTextEditor?.document.uri.path.endsWith("/services/db.yml"));
  },

  "without any parts there is one sentence": async () => {
    const { document } = await open("a: 1\nb: 2\n", "lonely.yml");
    assert.match((await run("putBack", document.uri))[0], /^No file and folder were found that lonely\.yml belongs to\./);
    assert.equal(await isThere(joinPath(document.uri, "..", "lonely")), false);
  },
};
