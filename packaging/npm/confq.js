#!/usr/bin/env node
// Starts the program from the package for this system. Nothing is downloaded here.
"use strict";

const { spawnSync } = require("node:child_process");
const { basename } = require("node:path");

// The command before version 1.4 is the same program, which looks at its name.
const typed = basename(process.argv[1], ".js") === "ymlio" ? "ymlio" : "confq";

const name = `@confq/${process.platform}-${process.arch}`;
let program;
try {
  program = require.resolve(`${name}/confq${process.platform === "win32" ? ".exe" : ""}`);
} catch {
  console.error(
    `${typed}: the package ${name} is missing.\n` +
      "Either there is no program for this system, or it was installed without optional packages.\n" +
      "Other ways to install: https://github.com/mekkyz/confq#install",
  );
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
  process.exit(result.status);
}
