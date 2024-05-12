const assert = require("node:assert/strict");
const { symlink } = require("node:fs/promises");
const vscode = require("vscode");
const { isThere, load, names, open, run, save, type, until } = require("./tools.js");

const { joinPath } = vscode.Uri;
const isWindows = process.platform === "win32";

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

const object = (kind, name) => `apiVersion: v1\nkind: ${kind}\nmetadata:\n  name: ${name}\n`;
const objects = `${object("Service", "web")}---\n${object("ConfigMap", "web")}`;

const splitObjects = async () => {
  const opened = await open(objects, "all.yml");
  await run("split", opened.document.uri);
  return opened;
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
    const isDeleted = "db.yml is deleted from compose.yml, which is not saved yet.";
    assert.deepEqual(await run("putBack", document.uri, "Delete from compose.yml"), [question, isDeleted]);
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

  "a deleted part and a changed one are both named": async () => {
    const { document, part, change } = await splitShop();
    await vscode.workspace.fs.delete(part("db.yml"));
    await change("web.yml", "1.27", "1.29");
    const messages = await run("putBack", document.uri, "Delete from compose.yml");
    const both = "web.yml is back in compose.yml, and db.yml is deleted from compose.yml. The file is not saved yet.";
    assert.equal(messages.at(-1), both);
    await document.save();
  },

  "both texts can be compared before the answer": async () => {
    const { document, change, edit } = await splitShop();
    await edit("1.27", "1.30");
    await change("web.yml", "1.27", "1.28");
    const messages = await run("putBack", document.uri, "Compare", "Take the Part");
    const question = "On the left is web.yml in compose.yml, on the right is the part. Which one is right?";
    assert.deepEqual(messages.slice(1), [question, isBack("web.yml")]);
    const tabs = vscode.window.tabGroups.all.flatMap(({ tabs }) => tabs).map(({ input }) => input);
    const { original, modified } = tabs.find((input) => input instanceof vscode.TabInputTextDiff);
    assert.match((await vscode.workspace.openTextDocument(original)).getText(), /1\.30/);
    assert.match((await vscode.workspace.openTextDocument(modified)).getText(), /1\.28/);
    assert.match(document.getText(), /1\.28/);
    await document.save();
  },

  "each of several parts gets its own answer": async () => {
    const { document, change, edit } = await splitShop();
    await edit("1.27", "1.30");
    await edit(":17", ":19");
    await change("web.yml", "1.27", "1.28");
    await change("db.yml", ":17", ":18");
    const messages = await run("putBack", document.uri, "Compare Each", "Keep compose.yml", "Take the Part");
    assert.equal(messages[0], "web.yml, db.yml and compose.yml have both changed since the split.");
    assert.match(messages[2], /^On the left is db\.yml in compose\.yml, .* \(2 of 2\)$/);
    assert.equal(messages.at(-1), `${isBack("db.yml")} web.yml is older than compose.yml and stayed out.`);
    assert.equal(document.getText(), shop.replace("1.27", "1.30").replace(":17", ":18"));
    await document.save();
  },

  "a part with a new file name keeps its place under a new key": async () => {
    const { document, part, change } = await splitShop();
    await vscode.workspace.fs.rename(part("web.yml"), part("front.yml"));
    const message = "web.yml is called front.yml in compose.yml, which is not saved yet.";
    assert.deepEqual(await run("putBack", document.uri, "Save"), [message]);
    assert.equal(document.getText(), shop.replace("  web:", "  front:"));
    await change("front.yml", "1.27", "1.28");
    assert.deepEqual(await run("putBack", document.uri), [isBack("front.yml")]);
    await document.save();
  },

  "an object with a new name still belongs to its file, and a button renames it": async () => {
    const { folder, document } = await splitObjects();
    await save(folder, "all/service-web.yml", object("Service", "page"));
    const isBack = "service-web.yml is back in all.yml, which is not saved yet. The part service-web.yml should now be called service-page.yml.";
    assert.deepEqual(await run("putBack", document.uri, "Save"), [isBack]);
    assert.equal(document.getText(), objects.replace("name: web", "name: page"));
    const nothing = "all.yml and its parts are the same, there is nothing to put back.";
    const hint = "The name of service-web.yml does not count, a split would call it service-page.yml.";
    assert.deepEqual(await run("putBack", document.uri), [`${nothing} ${hint}`]);
    await save(folder, "all/service-web.yml", object("Service", "front"));
    await run("putBack", document.uri, "Save");
    assert.equal(document.getText(), objects.replace("name: web", "name: front"));
    await run("putBack", document.uri, "Rename");
    assert.deepEqual(await names(folder), ["all.yml", "all/configmap-web.yml", "all/service-front.yml"]);
    assert.deepEqual(await run("putBack", document.uri), [nothing]);
    await save(folder, "all/service-front.yml", `${object("Service", "front")}spec: {}\n`);
    assert.deepEqual(await run("putBack", document.uri), ["service-front.yml is back in all.yml, which is not saved yet."]);
    await document.save();
  },

  "another name of the file changes nothing for an object": async () => {
    const { folder, document } = await splitObjects();
    const [from, to] = ["service-web", "mine"].map((name) => joinPath(folder, `all/${name}.yml`));
    await vscode.workspace.fs.rename(from, to);
    const [message] = await run("putBack", document.uri);
    assert.match(message, /nothing to put back\. The name of mine\.yml does not count, a split would call it service-web\.yml\.$/);
    await save(folder, "all/mine.yml", `${object("Service", "web")}spec: {}\n`);
    assert.match((await run("putBack", document.uri, "Save"))[0], /^mine\.yml is back in all\.yml, which is not saved yet\./);
    assert.equal(document.getText(), objects.replace("name: web\n---", "name: web\nspec: {}\n---"));
    await vscode.workspace.fs.delete(to);
    const [question, isDeleted] = await run("putBack", document.uri, "Delete from all.yml", "Save");
    assert.equal(question, "mine.yml is gone. Delete it from all.yml too?");
    assert.equal(isDeleted, "mine.yml is deleted from all.yml, which is not saved yet. all.yml: only one document is left.");
    // a file with one object would be split at its keys
    assert.deepEqual(await run("putBack", document.uri), ["No part in all belongs to all.yml any more. Split it again."]);
  },

  "parts with numbers get their new numbers": async () => {
    const { folder, document } = await open("a: 1\n---\nb: 2\n---\nc: 3\n", "all.yml");
    await run("split", document.uri);
    await vscode.workspace.fs.delete(joinPath(folder, "all/document-1.yml"));
    await run("putBack", document.uri, "Delete from all.yml", "Save");
    assert.equal(document.getText(), "b: 2\n---\nc: 3\n");
    await save(folder, "all/document-3.yml", "c: 4\n");
    await run("putBack", document.uri, "Rename 2 Parts");
    assert.equal(document.getText(), "b: 2\n---\nc: 4\n");
    await document.save();
    assert.deepEqual(await names(folder), ["all.yml", "all/document-1.yml", "all/document-2.yml"]);
    assert.equal(await load(folder, "all/document-2.yml"), "c: 4\n");
  },

  "a change of the file while a question is open is kept": async () => {
    const { document, part, change } = await splitShop();
    await vscode.workspace.fs.delete(part("db.yml"));
    await change("web.yml", "1.27", "1.28");
    const changeAndDelete = async () => {
      await type(document, 1, 1, "# mine\n");
      return "Delete from compose.yml";
    };
    const messages = await run("putBack", document.uri, changeAndDelete);
    assert.equal(messages.at(-1), "compose.yml was changed in the meantime. Try it again.");
    assert.equal(document.getText(), `# mine\n${shop}`);
    await document.save();
  },

  "a part that somebody has changed since is not written again": async () => {
    const { folder, document, edit } = await splitShop();
    await edit("1.27", "1.30");
    const changeAndWrite = async () => {
      await save(folder, "services/web.yml", "mine: 1\n");
      return "Write web.yml Again";
    };
    const messages = await run("putBack", document.uri, changeAndWrite);
    assert.equal(messages.at(-1), "web.yml was changed in the meantime. Try it again.");
    assert.equal(await load(folder, "services/web.yml"), "mine: 1\n");
  },

  "a part that is a link is neither read nor gone": async () => {
    if (isWindows) return "not on Windows, links need special rights there";
    for (const [name, step] of [["web", "web.yml"], ["sub/web", "sub"]]) {
      const text = shop.replace("web:", `${name}:`);
      const { folder, document, part } = await splitShop(text);
      await save(folder, "other/web.yml", "mine: 1\n");
      await vscode.workspace.fs.delete(part(step), { recursive: true });
      const target = step === "sub" ? "other" : "other/web.yml";
      await symlink(joinPath(folder, target).fsPath, part(step).fsPath);
      const message = `${step} is a symbolic link, and nothing is read through links.`;
      assert.deepEqual(await run("putBack", document.uri), [message]);
      assert.equal(document.getText(), text);
    }
  },

  "files of the system and of other programs are no parts": async () => {
    const { folder, document } = await open("data:\n  a.txt: {__RAW: one}\n  b.txt: {__RAW: two}\n", "texts.yml");
    await run("split", document.uri);
    for (const name of [".DS_Store", "a.txt~", ".a.txt.swp"]) await save(folder, `data/${name}`, "x");
    const nothing = "texts.yml and its parts are the same, there is nothing to put back.";
    assert.deepEqual(await run("putBack", document.uri), [nothing]);
  },

  "without its folder a split has no button, and with it the button is back": async () => {
    const { folder, document } = await splitShop();
    const { executeCommand } = vscode.commands;
    let files;
    vscode.commands.executeCommand = (command, ...rest) => {
      if (rest[0] === "ymlio.files") files = rest[1];
      return executeCommand(command, ...rest);
    };
    const [there, away] = ["services", "gone/services"].map((name) => joinPath(folder, name));
    const hasButton = () => files?.includes(String(document.uri));
    try {
      await vscode.workspace.fs.rename(there, away);
      assert.deepEqual(await run("putBack", document.uri), ["There are no parts of compose.yml. Split it first."]);
      await until("no button", () => files && !hasButton());
      await vscode.workspace.fs.rename(away, there);
      await open("a: 1\n");
      await vscode.window.showTextDocument(document);
      await until("the button", hasButton);
      assert.deepEqual(await run("putBack", document.uri), [nothingToDo]);
    } finally {
      vscode.commands.executeCommand = executeCommand;
    }
  },

  "a file that was never saved has no parts": async () => {
    const document = await vscode.workspace.openTextDocument({ language: "yaml", content: "a: 1\nb: 1\n" });
    await vscode.window.showTextDocument(document);
    const message = "Save the file first, the parts go into a folder beside it.";
    assert.deepEqual(await run("putBack"), [message]);
    assert.deepEqual(await run("putBack", document.uri), [message]);
  },

  "without any parts there is one sentence": async () => {
    const { document } = await open("a: 1\nb: 2\n", "lonely.yml");
    assert.deepEqual(await run("putBack", document.uri), ["There are no parts of lonely.yml. Split it first."]);
    assert.equal(await isThere(joinPath(document.uri, "..", "lonely")), false);
  },
};
