const assert = require("node:assert/strict");
const { monitorEventLoopDelay } = require("node:perf_hooks");
const vscode = require("vscode");
const { marksOf, open, until, wait } = require("./tools.js");

const large = () => {
  const service = (number) =>
    `  service-${number}:\n    image: registry.example.com/team/service-${number}:1.${number} # ü\n    restart: always\n` +
    `    environment:\n      LOG_LEVEL: info\n      WORKERS: ${number}\n    ports:\n      - "${8000 + number}:80"\n    volumes:\n      - data:/data\n`;
  return `services:\n${Array.from({ length: 500 }, (_, index) => service(index)).join("")}`;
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
    await until("the mark", () => marksOf(document).length === 1);
    const marked = performance.now() - start;
    times.sort((one, two) => one - two);
    const middle = times[times.length >> 1];
    const longest = delay.max / 1e6;
    await vscode.commands.executeCommand("workbench.action.revertAndCloseActiveEditor");
    assert.ok(longest < 250, `the extensions stood still for ${longest.toFixed(0)} ms`);
    const shown = [middle, times.at(-1), longest, marked].map((time) => time.toFixed(1));
    return `one letter ${shown[0]} ms, at most ${shown[1]} ms, longest pause of the extensions ${shown[2]} ms, a mark after ${shown[3]} ms`;
  },
};
