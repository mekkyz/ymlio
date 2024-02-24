// Checks that the extension fits to the pages of ymlio. Usage: node --test tests/links.js
const assert = require("node:assert/strict");
const { existsSync, readdirSync, readFileSync } = require("node:fs");
const { join } = require("node:path");
const { test } = require("node:test");
const extension = require("../package.json");

const read = (...names) => readFileSync(join(__dirname, "..", ...names), "utf8");
const page = (name) => read("..", "..", "docs", `${name || "README"}.md`);
const headings = (text) =>
  [...text.matchAll(/^#+ (.+)$/gm)].map(([, heading]) => heading.toLowerCase().replace(/[^\p{L}\p{N} _-]/gu, "").replaceAll(" ", "-"));

const sources = readdirSync(join(__dirname, "..", "src")).map((name) => read("src", name));
const texts = [...sources, read("package.json"), read("README.md"), read("CHANGELOG.md")];

test("every link to a page leads to a place that is there", () => {
  const links = texts.flatMap((text) => [...text.matchAll(/https:\/\/ymlio\.com\/docs\/([\w./-]*)(?:#([\w-]+))?/g)]);
  assert.ok(links.length > 5);
  for (const [link, path, place] of links) {
    const text = page(path.replace(/\/$/, ""));
    if (place) assert.ok(headings(text).includes(place), link);
  }
});

test("the pictures of the README are there", () => {
  const start = "https://raw.githubusercontent.com/mekkyz/ymlio/main/";
  const pictures = [...read("README.md").matchAll(/!\[[^\]]+\]\(([^)]+)\)/g)].map(([, address]) => address);
  assert.ok(pictures.length > 1);
  for (const address of pictures) assert.ok(address.startsWith(start) && existsSync(join(__dirname, "../../..", address.slice(start.length))), address);
});

test("the setting knows every rule", () => {
  const { items } = extension.contributes.configuration.properties["ymlio.ignore"];
  const rules = headings(page("lint")).filter((heading) => !["the-rules-of-ymlio-lint", "exceptions", "templates"].includes(heading));
  assert.deepEqual(items.enum, rules);
  assert.equal(items.markdownEnumDescriptions.length, rules.length);
});

test("the same languages are everywhere", () => {
  const [, list] = read("src", "findings.js").match(/languages = \[([^\]]+)\]/);
  const languages = [...list.matchAll(/"([^"]+)"/g)].map(([, language]) => language);
  assert.deepEqual(extension.activationEvents, languages.map((language) => `onLanguage:${language}`));
  const conditions = Object.values(extension.contributes.menus).flat().map(({ when }) => when);
  for (const condition of conditions.filter((condition) => condition.includes("=~"))) {
    assert.ok(condition.endsWith(`=~ /^(${languages.join("|")})$/`), condition);
  }
});
