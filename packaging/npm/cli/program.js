// Finds the program in the package for this system. Nothing is downloaded here.
"use strict";

const name = `@ymlio/${process.platform}-${process.arch}`;

exports.find = () => {
  try {
    return require.resolve(`${name}/ymlio${process.platform === "win32" ? ".exe" : ""}`);
  } catch {
    return null;
  }
};

exports.missing =
  `the package ${name} is missing.\n` +
  "Either there is no program for this system, or it was installed without optional packages.\n" +
  "A bundler such as esbuild has to leave @ymlio/cli out as external.\n" +
  "Other ways to install: https://github.com/mekkyz/ymlio#install";
