import type { APIContext } from "astro";

export const GET = ({ site }: APIContext) => {
  const map = new URL(`${import.meta.env.BASE_URL.replace(/\/?$/, "/")}sitemap-index.xml`, site);
  // the Markdown copies are for programs that read them, and not for the search results
  return new Response(`User-agent: Googlebot\nUser-agent: Bingbot\nDisallow: /*.md$\n\nUser-agent: *\nAllow: /\n\nSitemap: ${map.href}\n`);
};
