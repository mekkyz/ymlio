#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { basename } from "node:path";
import { find, missing } from "../program.ts";

// The command before version 1.4 is the same program, which looks at its name.
const typed = basename(process.argv[1] ?? "", ".js") === "ymlio" ? "ymlio" : "confq";
const program = find();
if (!program) {
  console.error(`${typed}: ${missing}`);
  process.exit(2);
}

const result = spawnSync(program, process.argv.slice(2), { argv0: typed, stdio: "inherit", windowsHide: true });
if (result.error) {
  console.error(`${typed}: ${result.error.message}`);
  process.exit(2);
}
if (result.signal) {
  process.kill(process.pid, result.signal);
} else {
  process.exit(result.status ?? 2);
}
