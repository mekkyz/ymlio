// The list of all pages, each with its description, for programs that read the site as text.
import type { APIContext } from "astro";
import { getCollection } from "astro:content";

export const GET = async ({ site }: APIContext) => {
  const address = new URL(import.meta.env.BASE_URL.replace(/\/?$/, "/"), site).href;
  const pages = new Map((await getCollection("docs")).map((page) => [`${address}${page.id}.md`, page]));
  const pageAt = (target: string) => {
    const page = pages.get(target);
    if (!page?.body) throw new Error(`there is no page at ${target}`);
    return { body: page.body, description: page.data.description };
  };
  const overview = pageAt(`${address}docs.md`);
  const listOf = (text: string) =>
    text.replace(/^- (\[.+?\]\((.+?)\)).*$/gm, (_, link: string, target: string) => `- ${link}: ${pageAt(target).description}`);
  const commands = pageAt(`${address}docs/commands.md`).body.match(/^- \[.*\n/gm)?.join("") ?? "";
  const groups = overview.body.slice(overview.body.indexOf("## "));
  const text = listOf(groups).replace(/^(- \[All commands\].*\n)/m, `$1${listOf(commands)}`);
  return new Response(`# confq\n\n> ${overview.description}\n\n${text}`);
};
