import { docsSchema, i18nSchema } from "@astrojs/starlight/schema";
import type { Loader } from "astro/loaders";
import { defineCollection } from "astro:content";
import { pages, partsOfReadme } from "./docs.ts";
import { withWholeWords } from "./flags.ts";

const code = /(?<=<code [^<>]*>)[^<]+(?=<\/code>)/g;

type Rendered = Awaited<ReturnType<Parameters<Loader["load"]>[0]["renderMarkdown"]>>;

/** A long path in a table breaks before its next part, and an expression after a bracket. */
const inParts = (text: string) => {
  const parts = text.length > 20 ? text.split(/(?<=[\]"])(?=\.)|(?<=\w)(?=[[/])|(?<=\()(?=\w)/) : [];
  return parts.length > 1 ? parts.map(withWholeWords).join("<wbr>") : text;
};

/** Short commands stay on one line. */
const withBreaks = (rendered: Rendered): Rendered => ({
  ...rendered,
  html: rendered.html
    .replace(/<td>.*?<\/td>/gs, (cell) => cell.replace(code, inParts))
    .replace(/<code(?= [^<>]*>[^<]{1,24}<\/code>)/g, '<code class="short"')
    .replace(code, (text) => withWholeWords(text)),
});

const siteOf = ({ site, base }: { site?: string | undefined; base: string }) => new URL(base.replace(/\/?$/, "/"), site).href;

/** Code beside code, as in a comparison of two libraries. */
const isOnlyCode = (table: string) => /<td><code[^<>]*>[^<]*<\/code><\/td>\s*<td><code[^<>]*>[^<]*<\/code><\/td>/.test(table.replaceAll("<wbr>", ""));

/** A table with many columns or only code scrolls on phones, also with the keys, and its numbers stay on one line. */
const withWideTables = (rendered: Rendered): Rendered => ({
  ...rendered,
  html: rendered.html.replace(/<table>.*?<\/table>/gs, (table) =>
    table.split("<th>").length > 4 || isOnlyCode(table)
      ? table.replace("<table>", '<table tabindex="0">').replace(/\d[\d.]* (?:of \d+|ms|s|MB)\b/g, '<span class="whole">$&</span>')
      : table,
  ),
});

const docs: Loader = {
  name: "docs",
  load: async ({ config, store, parseData, renderMarkdown, watcher, logger }) => {
    const root = new URL("../", config.root);
    const site = siteOf(config);
    const load = async () => {
      store.clear();
      for (const { file, id, title, description, body, plain } of pages(root, site)) {
        const isGenerated = file.startsWith("docs/commands/");
        const data = {
          title,
          description,
          editUrl: isGenerated ? false : `https://github.com/mekkyz/confq/edit/main/${file}`,
          head: [{ tag: "link", attrs: { rel: "alternate", type: "text/markdown", href: `${site}${id}.md` } }],
        };
        const rendered = withWideTables(withBreaks(await renderMarkdown(body, { fileURL: new URL(file, root) })));
        store.set({
          id,
          data: await parseData({ id, data }),
          body: plain,
          filePath: `../${file}`,
          rendered,
          assetImports: rendered.metadata?.imagePaths ?? [],
        });
      }
    };
    await load();
    const isPage = (path: string) => path.endsWith(".md");
    watcher?.add(new URL("docs", root).pathname);
    watcher?.on("change", (path) => {
      if (isPage(path)) load().catch(({ message }) => logger.error(message));
    });
  },
};

const readme: Loader = {
  name: "readme",
  load: async ({ config, store, renderMarkdown }) => {
    const root = new URL("../", config.root);
    store.clear();
    for (const { heading, body } of partsOfReadme(root, siteOf(config))) {
      store.set({ id: heading, data: {}, body, rendered: withBreaks(await renderMarkdown(body, { fileURL: new URL("README.md", root) })) });
    }
  },
};

const words = {
  "tableOfContents.overview": "Top",
  "page.editLink": "Edit this page on GitHub",
};
const i18n: Loader = {
  name: "i18n",
  load: async ({ store }) => {
    store.set({ id: "en", data: words });
  },
};

export const collections = {
  docs: defineCollection({ loader: docs, schema: docsSchema() }),
  readme: defineCollection({ loader: readme }),
  i18n: defineCollection({ loader: i18n, schema: i18nSchema() }),
};
