const assert = require("node:assert/strict");
const { monitorEventLoopDelay } = require("node:perf_hooks");
const vscode = require("vscode");
const { actionsAt, marksOf, open, until, wait } = require("./tools.js");

const large = () => {
  const service = (number) =>
    `  service-${number}:\n    image: registry.example.com/team/service-${number}:1.${number} # ü\n    restart: always\n` +
    `    environment:\n      LOG_LEVEL: info\n      WORKERS: ${number}\n    ports:\n      - "${8000 + number}:80"\n    volumes:\n      - data:/data\n`;
  return `services:\n${Array.from({ length: 500 }, (_, index) => service(index)).join("")}`;
};

/** The computers of GitHub are too slow for a limit, so there it is only a number. */
const isQuick = (delay) => {
  const longest = delay.max / 1e6;
  assert.ok(longest < 250 || process.env.CI, `the extensions stood still for ${longest.toFixed(0)} ms`);
  return `longest pause of the extensions ${longest.toFixed(1)} ms`;
};

module.exports = {
  "typing in a file with 5,000 lines never waits": async () => {
    const { document } = await open(large(), "large.yml");
    assert.ok(document.lineCount > 5000);
    await wait(1500);
    const editor = vscode.window.activeTextEditor;
    const place = document.positionAt(document.getText().indexOf("LOG_LEVEL: info") + "LOG_LEVEL: ".length);
    editor.selection = new vscode.Selection(place, place);
    const delay = monitorEventLoopDelay({ resolution: 1 });
    const times = [];
    delay.enable();
    for (const letter of "nothing is ever slow in a file that is long".repeat(2)) {
      const start = performance.now();
      await vscode.commands.executeCommand("type", { text: letter });
      times.push(performance.now() - start);
      await wait(20);
    }
    // the check runs while the pause goes on
    await wait(1500);
    delay.disable();
    const start = performance.now();
    await vscode.commands.executeCommand("type", { text: '"' });
    await vscode.commands.executeCommand("type", { text: ": x" });
    // a line that is being written is marked later
    editor.selection = new vscode.Selection(0, 0, 0, 0);
    await until("the mark", () => marksOf(document).length === 1);
    const marked = performance.now() - start;
    times.sort((one, two) => one - two);
    const middle = times[times.length >> 1];
    await vscode.commands.executeCommand("workbench.action.revertAndCloseActiveEditor");
    const shown = [middle, times.at(-1), marked].map((time) => time.toFixed(1));
    return `one letter ${shown[0]} ms, at most ${shown[1]} ms, a mark after ${shown[2]} ms, ${isQuick(delay)}`;
  },

  "a file with 20,000 traps does not stop anybody": async () => {
    const text = Array.from({ length: 20_000 }, (_, index) => `key-${index}: no\n`).join("");
    const { document } = await open(text, "traps.yml");
    await until("the marks", () => marksOf(document).length > 0);
    const delay = monitorEventLoopDelay({ resolution: 1 });
    delay.enable();
    const editor = vscode.window.activeTextEditor;
    for (let line = 0; line < 10; line += 1) {
      editor.selection = new vscode.Selection(line, 0, line, 0);
      assert.equal((await actionsAt(document, line + 1)).length, 3);
    }
    editor.selection = new vscode.Selection(0, 0, 20_000, 0);
    await wait(500);
    delay.disable();
    assert.equal(marksOf(document).length, 1000);
    await vscode.commands.executeCommand("workbench.action.closeActiveEditor");
    return isQuick(delay);
  },
};
