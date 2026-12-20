#!/usr/bin/env node
// Starts the program from the package for this system. Nothing is downloaded here.
"use strict";

const { spawnSync } = require("node:child_process");

const name = `@ymlio/${process.platform}-${process.arch}`;
let program;
try {
  program = require.resolve(`${name}/ymlio${process.platform === "win32" ? ".exe" : ""}`);
} catch {
  console.error(
    `ymlio: the package ${name} is missing.\n` +
      "Either there is no program for this system, or it was installed without optional packages.\n" +
      "Other ways to install: https://github.com/mekkyz/ymlio#install",
  );
  process.exit(2);
}

const result = spawnSync(program, process.argv.slice(2), { stdio: "inherit", windowsHide: true });
if (result.error) {
  console.error(`ymlio: ${result.error.message}`);
  process.exit(2);
}
if (result.signal) {
  process.kill(process.pid, result.signal);
} else {
  process.exit(result.status);
}
