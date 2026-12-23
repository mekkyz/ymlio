import { docsSchema, i18nSchema } from "@astrojs/starlight/schema";
import { defineCollection } from "astro:content";
import { pages, partsOfReadme } from "./docs.js";
import { withWholeFlags } from "./flags.js";

const code = /(?<=<code [^<>]*>)[^<]+(?=<\/code>)/g;

/** Short commands stay on one line, and a long path in a table breaks before its next part. */
const withBreaks = (rendered) => ({
  ...rendered,
  html: rendered.html
    .replace(/<td>.*?<\/td>/gs, (cell) => cell.replace(code, (text) => (text.length > 20 ? text.replace(/(?<=[\]"])(?=\.)|(?<=\w)(?=[[/])/g, "<wbr>") : text)))
    .replace(/<code(?= [^<>]*>[^<]{1,24}<\/code>)/g, '<code class="short"')
    .replace(code, (text) => withWholeFlags(text)),
});

const siteOf = ({ site, base }) => new URL(base.replace(/\/?$/, "/"), site).href;

/** A table with many columns scrolls on phones, also with the keys, and its numbers stay on one line. */
const withWideTables = (rendered) => ({
  ...rendered,
  html: rendered.html.replace(/<table>.*?<\/table>/gs, (table) =>
    table.split("<th>").length > 4
      ? table.replace("<table>", '<table tabindex="0">').replace(/\d[\d.]* (?:of \d+|ms|s|MB)\b/g, '<span class="whole">$&</span>')
      : table,
  ),
});

const docs = {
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
          editUrl: isGenerated ? false : `https://github.com/mekkyz/ymlio/edit/main/${file}`,
          head: [{ tag: "link", attrs: { rel: "alternate", type: "text/markdown", href: `${site}${id}.md` } }],
        };
        const rendered = withWideTables(withBreaks(await renderMarkdown(body, { fileURL: new URL(file, root) })));
        store.set({
          id,
          data: await parseData({ id, data }),
          body: plain,
          filePath: `../${file}`,
          rendered,
          assetImports: rendered.metadata.imagePaths,
        });
      }
    };
    await load();
    const isPage = (path) => path.endsWith(".md");
    watcher?.add(new URL("docs", root).pathname);
    watcher?.on("change", (path) => isPage(path) && load().catch(({ message }) => logger.error(message)));
  },
};

const readme = {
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
const i18n = { name: "i18n", load: async ({ store }) => store.set({ id: "en", data: words }) };

export const collections = {
  docs: defineCollection({ loader: docs, schema: docsSchema() }),
  readme: defineCollection({ loader: readme }),
  i18n: defineCollection({ loader: i18n, schema: i18nSchema() }),
};
