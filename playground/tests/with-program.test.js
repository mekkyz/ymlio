// The commands that the page shows, with the real program named in YMLIO.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { mkdtemp, readFile, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { test } from "node:test";
import { Library } from "../library.js";
import { folder } from "./browser.js";

const { YMLIO } = process.env;

test("the commands on the page really do the same", { skip: !YMLIO && "YMLIO is not set" }, async () => {
  const library = await Library.from(await readFile(join(folder, "ymlio.wasm")));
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
      const run = (command) => execFileSync(YMLIO, command.split(" ").slice(1), { cwd: here, stdio: ["ignore", "pipe", "pipe"], env: { HOME: here } });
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
