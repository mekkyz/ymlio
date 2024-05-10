// Checks what happens if the library takes too long or crashes. Usage: node --test tests/library.js
const assert = require("node:assert/strict");
const { readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const { buildSync } = require("esbuild");

const extension = join(__dirname, "..");

/** The class of the extension with the files of the folder dist. `change` gets the code of the worker. */
const start = (longest, change = (code) => code) => {
  const { outputFiles } = buildSync({
    entryPoints: [join(extension, "src", "library.js")],
    bundle: true,
    write: false,
    format: "cjs",
    external: ["vscode"],
  });
  const readFile = async (path) => {
    const bytes = readFileSync(path);
    return path.endsWith(".js") ? Buffer.from(change(bytes.toString())) : bytes;
  };
  const vscode = { Uri: { joinPath: join }, workspace: { fs: { readFile } } };
  const module = {};
  new Function("require", "module", outputFiles[0].text)(() => vscode, module);
  return new module.exports.Library(extension, longest);
};

test("only the question that takes too long is given up", async (context) => {
  const library = start(3000);
  context.after(() => library.dispose());
  const slow = Array.from({ length: 200_000 }, (_, index) => `k${index}: &a${index} {b: *a${Math.max(0, index - 1)}}\n`).join("");
  const answers = await Promise.allSettled([library.ask("check", slow, ""), library.ask("check", "a: no\n", "")]);
  assert.equal(answers[0].reason?.message, "the check took too long");
  assert.equal(answers[1].value?.findings.length, 1);
});

test("after a crash the library is a new one", async (context) => {
  // a library that has crashed once never works again
  const crash = `const { instantiate } = WebAssembly;
    WebAssembly.instantiate = async (module) => {
      const { exports } = await instantiate(module);
      let isBroken = false;
      const ask = (question) => {
        isBroken ||= question === 12;
        if (isBroken) throw new Error("crash");
        return exports.ask(question);
      };
      return { exports: { ...exports, ask } };
    };`;
  const library = start(30_000, (code) => crash + code);
  context.after(() => library.dispose());
  await assert.rejects(library.ask("repairs", "a: 1\n"), /crash/);
  assert.equal((await library.ask("check", "a: no\n", "")).findings.length, 1);
});
