const assert = require("node:assert/strict");
const { chmod, stat, symlink } = require("node:fs/promises");
const vscode = require("vscode");
const { expectMarks, isThere, load, names, open, run, save, until } = require("./tools.js");

const { joinPath } = vscode.Uri;
const isWindows = process.platform === "win32";

const shop = `name: shop
services:
  # the page
  web:
    image: nginx # ü
    ports: ["80:80"]
  db:
    image: postgres
`;
const whole = "the whole file";

module.exports = {
  "a file is split at the place that somebody chooses": async () => {
    const { folder, document } = await open(shop, "compose.yml");
    const messages = await run("split", undefined, "services", "Open");
    assert.deepEqual(messages, [
      ["services: 2 files (web, db)", `${whole}: 2 files (name, services)`],
      "compose.yml is split into 2 files in the folder services.",
    ]);
    assert.deepEqual(await names(folder), ["compose.yml", "services/db.yml", "services/web.yml"]);
    assert.equal(await load(folder, "services/web.yml"), '# the page\nimage: nginx # ü\nports: ["80:80"]\n');
    assert.equal(await load(folder, "compose.yml"), shop);
    assert.equal(document.isDirty, false);
    await until("the first part", () => vscode.window.activeTextEditor?.document.uri.path.endsWith("/services/web.yml"));
  },

  "the same split again writes nothing, and other content is only overwritten after a question": async () => {
    const { folder, document } = await open(shop, "compose.yml");
    await run("split", document.uri, "services");
    assert.match((await run("split", document.uri, "services"))[1], /was split before, and nothing has changed in the 2 files/);
    await save(folder, "services/web.yml", "mine: 1\n");
    const messages = await run("split", document.uri, "services", "Overwrite 1 File", "Undo");
    assert.equal(messages[1], "The folder services has other content in web.yml.");
    assert.equal(await load(folder, "services/web.yml"), "mine: 1\n");
  },

  "undo removes only what nobody has changed": async () => {
    const { folder, document } = await open(shop, "compose.yml");
    await run("split", document.uri, "services", "Undo");
    assert.deepEqual(await names(folder), ["compose.yml"]);
    assert.equal(await isThere(joinPath(folder, "services")), false);
  },

  "an unsaved file is split as it is on the screen": async () => {
    const { folder, document } = await open("a: 1\nb: 2\n", "x.yml");
    const change = new vscode.WorkspaceEdit();
    change.replace(document.uri, new vscode.Range(0, 3, 0, 4), "5");
    await vscode.workspace.applyEdit(change);
    await run("split");
    assert.equal(await load(folder, "x/a.yml"), "5\n");
    assert.equal(await load(folder, "x.yml"), "a: 1\nb: 2\n");
  },

  "a folder with other things in it is left alone": async () => {
    const { folder, document } = await open(shop, "compose.yml");
    await save(folder, "services/api/main.py", "print()\n");
    await run("split", document.uri, "services");
    assert.deepEqual(await names(folder), [
      "compose-services/db.yml",
      "compose-services/web.yml",
      "compose.yml",
      "services/api/main.py",
    ]);
  },

  "Kubernetes objects get their names without a question": async () => {
    const object = (kind, name) => `apiVersion: v1\nkind: ${kind}\nmetadata:\n  name: ${name}\n`;
    const { folder } = await open(`${object("Service", "web")}---\n${object("ConfigMap", "web")}`, "k8s.yml");
    assert.deepEqual(await run("split"), ["k8s.yml is split into 2 files in the folder k8s."]);
    assert.deepEqual(await names(folder), ["k8s.yml", "k8s/configmap-web.yml", "k8s/service-web.yml"]);
  },

  "aliases that are written out are named": async () => {
    const { document } = await open("base: &base\n  a: 1\nservices:\n  web:\n    <<: *base\n  db:\n    <<: *base\n");
    const messages = await run("split", document.uri, "services");
    assert.match(messages.at(-1), /in the folder services\. Aliases are written out in full there\.$/);
  },

  "no message makes a link of a text from a file": async () => {
    const { document } = await open("'[x](command:workbench.action.closeWindow)': {__IMPORT: b.txt}\nc: 1\n");
    const [message] = await run("split", document.uri);
    assert.ok(message.includes("[x] (command:"), message);
  },

  "names that lead somewhere else or into the data of git are refused": async () => {
    for (const [text, reason] of [
      ["../x: {a: 1}\nb: {a: 1}\n", /cannot be split/],
      ["a/../../x: {a: 1}\nb: {a: 1}\n", /cannot be split/],
      [".git/: {hooks: {a: 1}}\nb: {a: 1}\n", /leads into the data of git/],
      ["HEAD: {__RAW: x}\nconfig: {__RAW: x}\nobjects/: {a: 1}\nrefs/: {a: 1}\n", /would be a repository of git/],
      ["a: {__IMPORT: b.txt}\nc: 1\n", /__IMPORT cannot be read here/],
      ["a: [1\nb: 1\n", /cannot be split: the \[ is not closed/],
      ["just a text\n", /there is nothing to take apart/],
    ]) {
      const { folder, document } = await open(text, "a.yml");
      const messages = await run("split", document.uri);
      assert.match(messages.at(-1), reason);
      assert.deepEqual(await names(folder), ["a.yml"], text);
    }
  },

  "files that are there count for a repository of git": async () => {
    const { folder, document } = await open("HEAD: {__RAW: x}\nother: 1\n", "a.yml");
    await save(folder, "a/HEAD", "old");
    await save(folder, "a/objects/x", "");
    await save(folder, "a/refs/x", "");
    const messages = await run("split", document.uri);
    assert.match(messages.at(-1), /would be a repository of git/);
    assert.equal(await load(folder, "a/HEAD"), "old");
  },

  "nothing is written through a link": async () => {
    if (isWindows) return "not on Windows, links need special rights there";
    const { folder, document } = await open(shop, "compose.yml");
    await save(folder, "other/web.yml", "mine: 1\n");
    await symlink(joinPath(folder, "other").fsPath, joinPath(folder, "services").fsPath);
    assert.match((await run("split", document.uri, "services")).at(-1), /services is a symbolic link/);
    const second = await open(shop, "compose.yml");
    await save(second.folder, "other.yml", "mine: 1\n");
    await save(second.folder, "services/db.yml", "image: postgres\n");
    await symlink(joinPath(second.folder, "other.yml").fsPath, joinPath(second.folder, "services/web.yml").fsPath);
    assert.match((await run("split", second.document.uri, "services")).at(-1), /web\.yml is a symbolic link/);
    assert.equal(await load(second.folder, "other.yml"), "mine: 1\n");
  },

  "the parts of a private file are private": async () => {
    if (isWindows) return "not on Windows";
    const { folder, document } = await open(shop, "secret.yml");
    await chmod(document.uri.fsPath, 0o600);
    await run("split", document.uri, "services");
    const mode = async (name) => ((await stat(joinPath(folder, name).fsPath)).mode & 0o777).toString(8);
    assert.deepEqual([await mode("services"), await mode("services/web.yml")], ["700", "600"]);
  },

  "a text without a name has to be saved first": async () => {
    const document = await vscode.workspace.openTextDocument({ language: "yaml", content: "a: no\nb: 1\n" });
    await vscode.window.showTextDocument(document);
    await expectMarks(document, ["1:4 no boolean-word warning"]);
    assert.deepEqual(await run("split"), ["Save the file first, the parts go into a folder beside it."]);
  },
};
