// Reads the Markdown files of the repository as pages of the site.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { posix } from "node:path";
import settings from "../package.json" with { type: "json" };

const github = "https://github.com/mekkyz/ymlio";
const raw = "https://raw.githubusercontent.com/mekkyz/ymlio/main";
const overview = "docs/README.md";
const install = "docs/installation.md";
const allCommands = "docs/commands/ymlio.md";

/** The file for a page, seen from the root of the repository. */
export const files = (root) => {
  const inFolder = (folder) => readdirSync(new URL(folder, root)).filter((name) => name.endsWith(".md")).map((name) => folder + name);
  return ["CHANGELOG.md", ...inFolder("docs/"), ...inFolder("docs/commands/")];
};

/** docs/way-back.md is at docs/way-back, and docs/commands/ymlio-split.md at docs/commands/split. */
export const idOf = (file) =>
  file === "CHANGELOG.md"
    ? "docs/changelog"
    : file
        .replace(/\.md$/, "")
        .replace("commands/ymlio-", "commands/")
        .replace(/\/(README|ymlio)$/, "");

/** Changes the text and leaves the blocks of code as they are. */
const outsideOfCode = (markdown, change) =>
  markdown
    .split(/(^```.*\n[\s\S]*?^```$)/m)
    .map((piece, number) => (number % 2 ? piece : change(piece)))
    .join("");

const withFileNames = (markdown) => markdown.replace(/^<!-- file: (\S+) -->\n(```\w+)$/gm, '$2 title="$1"');
const withoutComments = (markdown) => outsideOfCode(markdown, (text) => text.replace(/<!--[\s\S]*?-->\n?/g, ""));

/** Leads a link to `pageOf(id)`, or to GitHub if the file is no page. */
const withLinks = (markdown, { root, file, known, pageOf, site, isPlain }) =>
  outsideOfCode(markdown, (text) =>
    text.replace(/(!\[[^\]]*)?\]\(([^)\s]+)\)/g, (whole, picture, target) => {
      const lead = (to) => `${picture ?? ""}](${to})`;
      if (target.startsWith(settings.homepage)) return lead(site + target.slice(settings.homepage.length));
      if (/^[a-z]+:/.test(target)) return whole;
      const [path, place] = target.split("#");
      const anchor = place ? `#${place}` : "";
      const goal = path ? posix.join(posix.dirname(file), path) : file;
      if (known.has(goal)) return lead(pageOf(idOf(goal)) + anchor);
      if (!existsSync(new URL(goal, root))) throw new Error(`${file}: there is no ${target}`);
      if (picture) return isPlain ? lead(`${raw}/${goal}`) : whole;
      return lead(`${github}/blob/main/${goal}${anchor}`);
    }),
  );

const spoken = (markdown) =>
  markdown
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/[`*]/g, "")
    .replace(/\s+/g, " ")
    .trim();

/** Whole sentences, as many as a search engine shows. */
const shortened = (text, most = 160) => {
  const sentences = text.split(/(?<=[.?!]) /);
  let result = sentences.shift();
  while (sentences.length && result.length + sentences[0].length < most) result += ` ${sentences.shift()}`;
  return result.replace(/:$/, ".");
};

const describe = (file, body) => {
  const isText = (paragraph) => /^[^#\s<>|!*-]/.test(paragraph) && !paragraph.startsWith("```");
  const first = body.split("\n\n").find(isText) ?? "";
  const inHelp = file.startsWith("docs/commands/") ? body.match(/## Description\n\n```text\n([\s\S]*?)\n(\n|```)/)?.[1] : "";
  return shortened(spoken(`${file === allCommands ? "" : first} ${inHelp}`));
};

const read = (root, file) => {
  const text = withoutComments(withFileNames(readFileSync(new URL(file, root), "utf8")));
  const [, title, body] = text.match(/^# (.+)\n([\s\S]*)$/) ?? [];
  if (!title) throw new Error(`${file}: the first line is no heading`);
  return { title: spoken(title), body: body.trim() };
};

/** All pages: `body` for the site, and `plain` with full addresses for the same page as Markdown. */
export const pages = (root, site) => {
  const known = new Set(files(root));
  const { pathname } = new URL(site);
  return [...known].map((file) => {
    const { title, body } = read(root, file);
    const description = describe(file, body);
    if (!description) throw new Error(`${file}: there is no first paragraph`);
    const links = { root, file, known };
    return {
      file,
      id: idOf(file),
      title,
      description,
      body: withLinks(body, { ...links, site: pathname, pageOf: (id) => `${pathname}${id}/` }),
      plain: `# ${title}\n\n${withLinks(body, { ...links, site, isPlain: true, pageOf: (id) => `${site}${id}.md` })}\n`,
    };
  });
};

/** The parts of the README, each by its heading. */
export const partsOfReadme = (root, site) => {
  const { pathname } = new URL(site);
  const { body } = read(root, "README.md");
  const [, ...parts] = withLinks(body, { root, file: "README.md", known: new Set(files(root)), site: pathname, pageOf: (id) => `${pathname}${id}/` }).split(/^## /m);
  return parts.map((part) => ({ heading: part.slice(0, part.indexOf("\n")), body: part.slice(part.indexOf("\n")).trim() }));
};

/** Below the first two entries, the groups and their order are the ones in docs/README.md. */
export const menu = (root) => {
  const known = new Set(files(root));
  const listed = new Set([overview, install]);
  const entries = (file, text) =>
    [...text.matchAll(/^- \[(.+?)\]\((.+?\.md)\)/gm)].flatMap(([, label, target]) => {
      const goal = posix.join(posix.dirname(file), target);
      if (!known.has(goal)) throw new Error(`${file}: there is no page ${target}`);
      listed.add(goal);
      const entry = { label: spoken(label), slug: idOf(goal) };
      return goal === allCommands ? [entry, ...entries(goal, readFileSync(new URL(goal, root), "utf8"))] : [entry];
    });
  const [, ...parts] = readFileSync(new URL(overview, root), "utf8").split(/^## /m);
  const groups = parts.map((part) => ({ label: part.slice(0, part.indexOf("\n")), items: entries(overview, part) }));
  const missing = [...known].filter((file) => !listed.has(file));
  if (missing.length) throw new Error(`${overview} does not list ${missing.join(", ")}`);
  return [{ label: "All pages", slug: idOf(overview) }, { label: "Install", slug: idOf(install) }, ...groups];
};
