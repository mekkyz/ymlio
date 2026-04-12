import { satteri } from "@astrojs/markdown-satteri";
import sitemap from "@astrojs/sitemap";
import starlight from "@astrojs/starlight";
import { defineConfig, passthroughImageService } from "astro/config";
import settings from "./package.json" with { type: "json" };
import { menu } from "./src/docs.js";
import { finish } from "./src/finish.js";

// the only setting for the address of the site; ADDRESS is for a build that tries another one
const address = new URL(process.env.ADDRESS ?? settings.homepage);

export default defineConfig({
  site: address.origin,
  base: address.pathname,
  trailingSlash: "always",
  markdown: { processor: satteri({ features: { smartPunctuation: false } }) },
  // the pictures are small already
  image: { service: passthroughImageService() },
  integrations: [
    starlight({
      title: "confq",
      disable404Route: true,
      pagination: false,
      favicon: "/playground/icon.svg",
      customCss: ["./src/site.css"],
      components: {
        Hero: "./src/components/Hero.astro",
        Search: "./src/components/Search.astro",
        Sidebar: "./src/components/Sidebar.astro",
        SiteTitle: "./src/components/SiteTitle.astro",
        SocialIcons: "./src/components/Links.astro",
        ThemeSelect: "./src/components/ThemeSelect.astro",
      },
      markdown: { processedDirs: [".."] },
      sidebar: menu(new URL("../", import.meta.url)),
      head: [
        { tag: "link", attrs: { rel: "apple-touch-icon", href: `${address.pathname}apple-touch-icon.png` } },
        { tag: "link", attrs: { rel: "preload", as: "font", type: "font/woff2", crossorigin: "anonymous", href: `${address.pathname}fonts/source-sans-3.woff2` } },
        { tag: "meta", attrs: { property: "og:image", content: new URL("preview.png", address).href } },
        { tag: "meta", attrs: { property: "og:image:width", content: "1200" } },
        { tag: "meta", attrs: { property: "og:image:height", content: "630" } },
        {
          tag: "meta",
          attrs: { property: "og:image:alt", content: "confq in a terminal before it saves compose.yml: the old and the new line, 1 line changed, 16 stay exactly as they are" },
        },
      ],
    }),
    sitemap({ customPages: [new URL("playground/", address).href] }),
    finish(address),
  ],
});
