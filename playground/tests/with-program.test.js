// The commands that the page shows, with the real program named in CONFQ.
import assert from "node:assert/strict";
import { execFileSync, spawnSync } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { folder, script } from "./browser.js";

const { Library } = await script("library.js");

const { CONFQ } = process.env;

test("the commands on the page really do the same", { skip: !CONFQ && "CONFQ is not set" }, async () => {
  const library = await Library.from(await readFile(join(folder, "confq.wasm")));
  for (const [example, at, part, old, now] of [
    ["compose", undefined, 0, "1.27", "1.29"],
    ["compose", "", 1, "postgres:17", "postgres:18"],
    ["kubernetes", undefined, 1, "replicas: 2", "replicas: 3"],
  ]) {
    const here = await mkdtemp(join(process.env.PROFILES ?? tmpdir(), "with-program-"));
    try {
      const text = await readFile(join(folder, "examples", `${example}.yml`), "utf8");
      await writeFile(join(here, "file.yml"), text);
      const answer = library.look(text, "file.yml", text, at);
      const run = (command) => execFileSync(CONFQ, command.split(" ").slice(1), { cwd: here, stdio: ["ignore", "pipe", "pipe"], env: { HOME: here } });
      run(answer.apart);
      for (const { name, text } of answer.files) assert.equal(await readFile(join(here, answer.folder, name), "utf8"), text);
      const changed = answer.files[part];
      assert.ok(changed.text.includes(old));
      changed.text = changed.text.replace(old, now);
      await writeFile(join(here, answer.folder, changed.name), changed.text);
      run(answer.back);
      const back = library.putBack(text, text, answer.at, answer.files);
      assert.equal(await readFile(join(here, "file.yml"), "utf8"), back.text);
      assert.match(back.change.summary, /^1 line changed/);
    } finally {
      await rm(here, { recursive: true });
    }
  }
});

test("the page refuses the same names of parts as the program", { skip: !CONFQ && "CONFQ is not set" }, async () => {
  const library = await Library.from(await readFile(join(folder, "confq.wasm")));
  const here = await mkdtemp(join(process.env.PROFILES ?? tmpdir(), "with-program-"));
  const names = ["a\\b", "c:x", "a./b", "a /b", "nul", "Com1.a", "lpt¹", "x/aux", ".git/a", "GIT~1/a", "é".repeat(130), "a\nb", "..", "/", "a.", "a:b", "common", "-a", "a//b", "system:node", ".github/a", "größe"];
  const refused = [];
  try {
    for (const name of names) {
      const text = `${JSON.stringify(name)}: 1\nother: 2\n`;
      await writeFile(join(here, "file.yml"), text);
      const { status, stderr } = spawnSync(CONFQ, ["split", "file.yml", "-o", "parts", "--dry-run"], { cwd: here, env: { HOME: here }, encoding: "utf8" });
      const { files, refused: problem } = library.look(text, "file.yml", text);
      assert.equal(files === null, status !== 0, `${name}: ${stderr}`);
      if (!files) refused.push(name);
      if (!files) assert.ok(stderr.includes(problem.message), `${problem.message} is not in ${stderr}`);
    }
    assert.equal(refused.length, 15);
  } finally {
    await rm(here, { recursive: true });
  }
});
