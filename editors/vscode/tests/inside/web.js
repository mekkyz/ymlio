// The most important steps once more in the browser version.
const vscode = require("vscode");
const { expectMarks, load, names, open, run, save, use } = require("./tools.js");

const expect = (found, expected) => {
  const [there, wanted] = [JSON.stringify(found), JSON.stringify(expected)];
  if (there !== wanted) throw new Error(`expected ${wanted}, but there is ${there}`);
};

const tests = {
  "marks and repairs": async () => {
    expect(vscode.env.uiKind, vscode.UIKind.Web);
    const { document } = await open("country: no\nport 80\n");
    await expectMarks(document, ["1:10 no boolean-word warning", "2:6 80 syntax error"]);
    await use(document, 2, "Repair: write a colon after the key");
    await expectMarks(document, ["1:10 no boolean-word warning"]);
    await use(document, 1, "Write false");
    await expectMarks(document, []);
    expect(document.getText(), "country: false\nport: 80\n");
  },

  "splitting and putting back": async () => {
    const text = "services:\n  web:\n    image: a # ü\n  db:\n    image: b\n";
    const { folder, document } = await open(text, "compose.yml");
    await run("split", document.uri);
    expect(await names(folder), ["compose.yml", "services/db.yml", "services/web.yml"]);
    await save(folder, "services/web.yml", (await load(folder, "services/web.yml")).replace("a #", "c #"));
    expect(await run("putBack", document.uri), ["web.yml is back in compose.yml, which is not saved yet."]);
    expect(document.getText(), text.replace("a #", "c #"));
  },

  "a name that some computers do not allow": async () => {
    const { folder, document } = await open("web:one: {a: 1}\nb: {a: 1}\n", "a.yml");
    const [message] = await run("split", document.uri);
    expect(message.includes("which Windows does not allow"), true);
    expect(await names(folder), ["a.yml"]);
  },
};

exports.run = async () => {
  const lines = [`VS Code ${vscode.version} in a browser`];
  for (const [title, test] of Object.entries(tests)) {
    try {
      await test();
      lines.push(`ok      ${title}`);
    } catch (error) {
      lines.push(`FAILED  ${title}\n${error.stack}`);
    }
  }
  lines.push(lines.some((line) => line.startsWith("FAILED")) ? "some failed" : "all passed");
  const { extensionUri } = vscode.extensions.getExtension("ymlio.ymlio");
  await fetch(new URL("/results", extensionUri.toString(true)), { method: "POST", body: lines.join("\n") });
};
