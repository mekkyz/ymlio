// Reads the Markdown files of the repository as pages of the site.
import { existsSync, readdirSync, readFileSync } from "node:fs";
import { posix } from "node:path";
import settings from "../package.json" with { type: "json" };

const github = "https://github.com/mekkyz/confq";
const raw = "https://raw.githubusercontent.com/mekkyz/confq/main";
const overview = "docs/README.md";
const allCommands = "docs/commands/confq.md";
const isCommand = (file: string) => file.startsWith("docs/commands/") && file !== allCommands;

/** The file for a page, seen from the root of the repository. */
export const files = (root: URL) => {
  const inFolder = (folder: string) => readdirSync(new URL(folder, root)).filter((name) => name.endsWith(".md")).map((name) => folder + name);
  return ["CHANGELOG.md", ...inFolder("docs/"), ...inFolder("docs/commands/")];
};

/** docs/way-back.md is at docs/way-back, and docs/commands/confq-split.md at docs/commands/split. */
export const idOf = (file: string) =>
  file === "CHANGELOG.md"
    ? "docs/changelog"
    : file
        .replace(/\.md$/, "")
        .replace("commands/confq-", "commands/")
        .replace(/\/(README|confq)$/, "");

/** Changes the text and leaves the blocks of code as they are. */
const outsideOfCode = (markdown: string, change: (text: string) => string) =>
  markdown
    .split(/(^```.*\n[\s\S]*?^```$)/m)
    .map((piece, number) => (number % 2 ? piece : change(piece)))
    .join("");

const withFileNames = (markdown: string) => markdown.replace(/^<!-- file: (\S+) -->\n(```\w+)$/gm, '$2 title="$1"');
const withoutComments = (markdown: string) => outsideOfCode(markdown, (text) => text.split(/<!--[\s\S]*?-->\n?/).join(""));

interface Links {
  root: URL;
  file: string;
  known: Set<string>;
  pageOf: (id: string) => string;
  site: string;
  isPlain?: boolean;
}

/** Leads a link to `pageOf(id)`, or to GitHub if the file is no page. */
const withLinks = (markdown: string, { root, file, known, pageOf, site, isPlain }: Links) =>
  outsideOfCode(markdown, (text) =>
    text.replace(/(!\[[^\]]*)?\]\(([^)\s]+)\)/g, (whole: string, picture: string | undefined, target: string) => {
      const lead = (to: string) => `${picture ?? ""}](${to})`;
      if (target.startsWith(settings.homepage)) return lead(site + target.slice(settings.homepage.length));
      if (/^[a-z]+:/.test(target)) return whole;
      const [path = "", place] = target.split("#");
      const anchor = place ? `#${place}` : "";
      const goal = path ? posix.join(posix.dirname(file), path) : file;
      if (known.has(goal)) return lead(pageOf(idOf(goal)) + anchor);
      if (!existsSync(new URL(goal, root))) throw new Error(`${file}: there is no ${target}`);
      if (picture) return isPlain ? lead(`${raw}/${goal}`) : whole;
      return lead(`${github}/blob/main/${goal}${anchor}`);
    }),
  );

const spoken = (markdown: string) =>
  markdown
    .replace(/\[([^\]]*)\]\([^)]*\)/g, "$1")
    .replace(/`([^`]*)`|\*/g, "$1")
    .replace(/\s+/g, " ")
    .trim();

/** Whole sentences, as many as a search engine shows. */
const shortened = (text: string, most = 160) => {
  let [result = "", ...sentences] = text.split(/(?<=[.?!]) /);
  for (const sentence of sentences) {
    if (result.length + sentence.length >= most) break;
    result += ` ${sentence}`;
  }
  return result.replace(/:$/, ".");
};

/** The first paragraph, and for a command also the one below its usage. */
const describe = (file: string, body: string) => {
  const isText = (paragraph: string) => /^[^#\s<>|!*-]/.test(paragraph) && !paragraph.startsWith("```");
  return shortened(spoken(body.split("\n\n").filter(isText).slice(0, isCommand(file) ? 2 : 1).join(" ")));
};

/** The examples come right after the first paragraph, and not at the end as in the terminal. */
const withExamplesFirst = (body: string) => {
  const [text = "", examples, flags = ""] = body.split(/^## (?:Examples|Flags)\n\n/m).map((part) => part.trim());
  const pieces = text.split("\n\n");
  const details = pieces.splice(pieces[3]?.startsWith("```") ? 4 : 3).join("\n\n");
  const parts = Object.entries({ Examples: examples, Details: details, Flags: flags }).filter(([, part]) => part);
  return [...pieces, ...parts.map(([heading, part]) => `## ${heading}\n\n${part}`)].join("\n\n");
};

const textOf = (root: URL, file: string) => withoutComments(withFileNames(readFileSync(new URL(file, root), "utf8")));

const read = (root: URL, file: string) => {
  const text = textOf(root, file);
  const [, title, body] = text.match(/^# (.+)\n([\s\S]*)$/) ?? [];
  if (!title || body === undefined) throw new Error(`${file}: the first line is no heading`);
  if (file === allCommands) return { title: "All commands", body: body.trim() };
  return { title: spoken(title), body: isCommand(file) ? withExamplesFirst(body) : body.trim() };
};

/** All pages: `body` for the site, and `plain` with full addresses for the same page as Markdown. */
export const pages = (root: URL, site: string) => {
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

/** The parts of the README, each by its heading. Its recordings are for GitHub, the website has pictures of its own. */
export const partsOfReadme = (root: URL, site: string) => {
  const { pathname } = new URL(site);
  const [, ...parts] = withLinks(textOf(root, "README.md"), { root, file: "README.md", known: new Set(files(root)), site: pathname, pageOf: (id) => `${pathname}${id}/` }).split(/^## /m);
  return parts.map((part) => ({ heading: part.slice(0, part.indexOf("\n")), body: part.slice(part.indexOf("\n")).replace(/^<p align="center"><picture>.*\n/gm, "").trim() }));
};

interface Entry {
  label: string;
  slug: string;
  attrs?: { class: string };
}

/** Below the first entry, the groups and their order are the ones in docs/README.md. */
export const menu = (root: URL) => {
  const known = new Set(files(root));
  const listed = new Set([overview]);
  const entries = (file: string, text: string): Entry[] =>
    [...text.matchAll(/^- \[(.+?)\]\((.+?\.md)\)/gm)].flatMap(([, label = "", target = ""]) => {
      const goal = posix.join(posix.dirname(file), target);
      if (!known.has(goal)) throw new Error(`${file}: there is no page ${target}`);
      listed.add(goal);
      const entry = { label: spoken(label), slug: idOf(goal), ...(file === allCommands && { attrs: { class: "command" } }) };
      return goal === allCommands ? [entry, ...entries(goal, readFileSync(new URL(goal, root), "utf8"))] : [entry];
    });
  const [, ...parts] = readFileSync(new URL(overview, root), "utf8").split(/^## /m);
  const groups = parts.map((part) => ({ label: part.slice(0, part.indexOf("\n")), items: entries(overview, part) }));
  const missing = [...known].filter((file) => !listed.has(file));
  if (missing.length) throw new Error(`${overview} does not list ${missing.join(", ")}`);
  return [{ label: "All pages", slug: idOf(overview) }, ...groups];
};
