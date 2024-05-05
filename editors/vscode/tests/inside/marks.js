const assert = require("node:assert/strict");
const vscode = require("vscode");
const { expectMarks, marksOf, open, type, until, wait } = require("./tools.js");

const { executeCommand } = vscode.commands;
const write = (text) => executeCommand("type", { text });
const moveTo = (line, column) => {
  const place = new vscode.Position(line - 1, column - 1);
  vscode.window.activeTextEditor.selection = new vscode.Selection(place, place);
};
/** The file has no mark for this time. */
const staysQuiet = async (document, time) => {
  const end = Date.now() + time;
  while (Date.now() < end) {
    assert.deepEqual(marksOf(document).map(({ message }) => message), [], document.getText());
    await wait(20);
  }
};

const { Error, Warning } = vscode.DiagnosticSeverity;
const neighbour = (document, ...places) => vscode.commands.executeCommand("neighbour.mark", document.uri, places);

module.exports = {
  "a broken file has one mark at the right place": async () => {
    const { document } = await open("services:\n  web:\n    image nginx\n    ports: [80\n  db: }\n");
    await expectMarks(document, ["3:5 image nginx syntax error"]);
    const [mark] = marksOf(document);
    assert.match(mark.message, /has no colon/);
    assert.equal(String(mark.code.target), "https://ymlio.com/docs/lint/#syntax");
  },

  "every trap is marked once, and the rest is quiet": async () => {
    const { document } = await open('country: no\nversion: 3.10\nzip: 01234\nport: 22:22\ncolor: #ff8800\nfine: "no"\n# no\n');
    await expectMarks(document, [
      "1:10 no boolean-word warning",
      "2:10 3.10 lost-zero warning",
      "3:6 01234 leading-zero warning",
      "4:7 22:22 base-60 warning",
      "5:8 #ff8800 lost-color warning",
    ]);
  },

  "marks follow the text and go away": async () => {
    const { document } = await open("a: no\n");
    await expectMarks(document, ["1:4 no boolean-word warning"]);
    await type(document, 1, 1, "b: 1\n");
    await expectMarks(document, ["2:4 no boolean-word warning"]);
    await type(document, 2, 4, "false", 2);
    await expectMarks(document, []);
    await vscode.commands.executeCommand("workbench.action.revertAndCloseActiveEditor");
  },

  "places are right behind emoji and with CRLF": async () => {
    const { document } = await open("# 🎉 ü\r\nname: 🎉\r\na: 1.10\r\n");
    await expectMarks(document, ["3:4 1.10 lost-zero warning"]);
  },

  "a comment allows a trap, and a wrong rule in it is marked": async () => {
    const { document } = await open("a: no # ymlio: ignore boolean-word\n# ymlio: ignore lost-zero\nversion: 3.10\nb: yes\n");
    await expectMarks(document, ["4:4 yes boolean-word warning"]);
    const wrong = await open("a: no # ymlio: ignore nonsense\n");
    await expectMarks(wrong.document, ["1:7 # ymlio: ignore nonsense - warning"]);
  },

  "the setting leaves rules out, and for Ansible one is always left out": async () => {
    const { document } = await open("a: no\nversion: 3.10\n");
    const setting = vscode.workspace.getConfiguration("ymlio");
    await setting.update("ignore", ["lost-zero"], vscode.ConfigurationTarget.Workspace);
    await expectMarks(document, ["1:4 no boolean-word warning"]);
    await setting.update("ignore", undefined, vscode.ConfigurationTarget.Workspace);
    await expectMarks(document, ["1:4 no boolean-word warning", "2:10 3.10 lost-zero warning"]);
    await vscode.languages.setTextDocumentLanguage(document, "ansible");
    await expectMarks(document, ["2:10 3.10 lost-zero warning"]);
  },

  "a line that somebody still writes has no red mark": async () => {
    const { document } = await open("web:\n  image: a\n");
    moveTo(3, 1);
    await write("  envi");
    await staysQuiet(document, 1200);
    await expectMarks(document, ["3:3 envi syntax error"]);
    // it goes away at once, not only after the next pause
    for (const letter of "ronment") {
      await write(letter);
      await wait(150);
    }
    assert.equal(marksOf(document).length, 0);
    await write(":\nport 80");
    await staysQuiet(document, 1000);
    moveTo(1, 1);
    await until("the mark", () => marksOf(document).length === 1, 400);
  },

  "yes and no are normal in Ansible, also without its extension": async () => {
    const playbook = "- name: a\n  hosts: all\n  become: yes\n  tasks:\n    - apt: { update_cache: yes }\n      version: 3.10\n";
    const { document } = await open(playbook);
    await expectMarks(document, ["6:16 3.10 lost-zero warning"]);
    const tasks = await open("- service:\n    enabled: yes\n    version: 3.10\n", "tasks/main.yml");
    await expectMarks(tasks.document, ["3:14 3.10 lost-zero warning"]);
    const variables = await open("enabled: yes\nversion: 3.10\n", "roles/web/defaults/main.yml");
    await expectMarks(variables.document, ["2:10 3.10 lost-zero warning"]);
    const list = await open("- hosts: all\n  become: yes\n");
    await expectMarks(list.document, ["2:11 yes boolean-word warning"]);
  },

  "the key on is normal in a workflow, also before its first job": async () => {
    const { document } = await open("name: CI\non:\n  push:\n    paths: [no]\n");
    await expectMarks(document, ["4:13 no boolean-word warning"]);
    const inFolder = await open("on: push\nother: no\n", ".github/workflows/new.yml");
    await expectMarks(inFolder.document, ["2:8 no boolean-word warning"]);
    const other = await open("on: 1\nother: 2\n");
    await expectMarks(other.document, ["1:1 on boolean-word warning"]);
  },

  "a value that a program fills in needs no quotes": async () => {
    const { document } = await open("name: etcd-{{cell}}\nreplicas: {{replicas}}\non: no\n");
    await expectMarks(document, ["3:1 on boolean-word warning", "3:5 no boolean-word warning"]);
    const named = await open("replicas: {{replicas}}\nversion: 3.10\n", "service-template.yml");
    await expectMarks(named.document, ["2:10 3.10 lost-zero warning"]);
    const forgotten = await open('name: "etcd-{{ cell }}"\nimage: {{ image }}\n');
    await expectMarks(forgotten.document, ["2:8 {{ image }} template-braces warning"]);
  },

  "a double key leads to the first one": async () => {
    const { document } = await open("port: 1\nname: a\nport: 2\n");
    await expectMarks(document, ["3:1 port duplicate-key warning"]);
    const [{ location }] = marksOf(document)[0].relatedInformation;
    assert.deepEqual([location.range.start.line, location.range.end.character], [0, 4]);
  },

  "templates have no false mistakes": async () => {
    const helm = "{{- if .Values.on }}\napiVersion: v1\nkind: Service\nmetadata:\n  name: {{ .Release.Name }}\n  labels:\n    {{- include \"a.labels\" . | nindent 4 }}\n{{- end }}\n";
    const jinja = "{% for one in all %}\n{{ one }}:\n  size: {{ size[one] }}\n{% endfor %}\nenabled: no\n";
    const playbook = "- hosts: all\n  tasks:\n    - name: \"{{ item }}\"\n      when: item is defined\n";
    for (const text of [helm, jinja, playbook]) {
      const { document } = await open(text);
      await wait(700);
      assert.deepEqual(marksOf(document), [], text);
    }
    const { document } = await open(`a: no\n${helm}`);
    await vscode.languages.setTextDocumentLanguage(document, "helm");
    await wait(700);
    assert.deepEqual(marksOf(document), []);
  },

  "next to the mark of another extension there is no second red line": async () => {
    const { document } = await open("a: 1\nb 2\nc: 3\n");
    await expectMarks(document, ["2:3 2 syntax error"]);
    await neighbour(document, { line: 1, from: 0, to: 3, severity: Error });
    await expectMarks(document, ["2:3 2 syntax hint"]);
    await neighbour(document, { line: 2, from: 0, to: 1, severity: Error });
    await expectMarks(document, ["2:3 2 syntax note"]);
    await neighbour(document, { line: 2, from: 0, to: 1, severity: Error, source: "yaml-schema: compose" });
    await expectMarks(document, ["2:3 2 syntax error"]);
    await neighbour(document);
    await expectMarks(document, ["2:3 2 syntax error"]);
  },

  "a trap that another extension marks too becomes a hint": async () => {
    const { document } = await open("a: no\nb: yes\n");
    await expectMarks(document, ["1:4 no boolean-word warning", "2:4 yes boolean-word warning"]);
    await neighbour(document, { line: 0, from: 3, to: 5, severity: Warning });
    await expectMarks(document, ["1:4 no boolean-word hint", "2:4 yes boolean-word warning"]);
    await neighbour(document);
  },

  "an old version from git is left alone": async () => {
    const listener = vscode.workspace.registerFileSystemProvider("old", readOnly("a: no\n"), { isReadonly: true });
    const document = await vscode.workspace.openTextDocument(vscode.Uri.parse("old:/a.yml"));
    await wait(700);
    assert.equal(document.languageId, "yaml");
    assert.deepEqual(marksOf(document), []);
    listener.dispose();
  },

  "a closed file has no marks": async () => {
    const { document } = await open("a: no\n");
    await expectMarks(document, ["1:4 no boolean-word warning"]);
    await vscode.commands.executeCommand("workbench.action.closeActiveEditor");
    // VS Code keeps a closed text for some minutes, so another language closes it here
    await vscode.languages.setTextDocumentLanguage(document, "plaintext");
    await until("no marks", () => marksOf(document).length === 0);
  },
};

const readOnly = (text) => ({
  onDidChangeFile: new vscode.EventEmitter().event,
  watch: () => ({ dispose() {} }),
  stat: () => ({ type: vscode.FileType.File, ctime: 0, mtime: 0, size: text.length }),
  readFile: () => new TextEncoder().encode(text),
  readDirectory: () => [],
  createDirectory() {},
  writeFile() {},
  delete() {},
  rename() {},
});
