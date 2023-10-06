// The list of all pages, each with its description, for programs that read the site as text.
import { getCollection } from "astro:content";

export const GET = async ({ site }) => {
  const address = new URL(import.meta.env.BASE_URL.replace(/\/?$/, "/"), site).href;
  const pages = new Map((await getCollection("docs")).map((page) => [`${address}${page.id}.md`, page]));
  const overview = pages.get(`${address}docs.md`);
  const listOf = (text) =>
    text.replace(/^- (\[.+?\]\((.+?)\)).*$/gm, (line, link, target) => `- ${link}: ${pages.get(target).data.description}`);
  const commands = pages.get(`${address}docs/commands.md`).body.split("## Commands\n\n")[1];
  const install = pages.get(`${address}docs/installation.md`);
  const groups = overview.body.slice(overview.body.indexOf("## "));
  const text = listOf(groups).replace(/^(- \[All commands\].*\n)/m, `$1${listOf(commands)}`);
  return new Response(`# ymlio\n\n> ${overview.data.description}\n\n- [Install](${address}docs/installation.md): ${install.data.description}\n\n${text}`);
};
