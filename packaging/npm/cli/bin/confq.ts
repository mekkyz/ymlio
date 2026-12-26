#!/usr/bin/env node
import { spawnSync } from "node:child_process";
import { find, missing } from "../program.ts";

const program = find();
if (!program) {
  console.error(`confq: ${missing}`);
  process.exit(2);
}

const result = spawnSync(program, process.argv.slice(2), { stdio: "inherit", windowsHide: true });
if (result.error) {
  console.error(`confq: ${result.error.message}`);
  process.exit(2);
}
if (result.signal) {
  process.kill(process.pid, result.signal);
} else {
  process.exit(result.status ?? 2);
}
