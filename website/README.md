# The website

<https://confq.dev/> has a start page, the pages of [docs](../docs/README.md) and the [playground](../playground/README.md). It is
made with [Astro](https://astro.build) and [Starlight](https://starlight.astro.build), loads nothing from other servers and has no cookies.

- The files in `docs` stay as they are. While building, title and description are read from the heading and the first paragraph, and a link
  to another file becomes a link to its page. A link that leads nowhere stops the build.
- The lists in [docs/README.md](../docs/README.md) are the menu, in the same groups and order. A page that is missing there stops the build
  too. The commands come from [docs/commands/confq.md](../docs/commands/confq.md). Their pages have the examples right after the first
  paragraph.
- The start page reads its three examples and "Is it safe?" from the [README.md](../README.md) of the project, and the commands to install
  from [docs/installation.md](../docs/installation.md). If one of the headings has another name, the build stops.
- `install.sh` of the project is at <https://confq.dev/install.sh>.
- The search index is made while building and searched in the browser.
- The font is [Source Sans 3](https://github.com/adobe-fonts/source-sans), one file of 29 KB in `public/fonts` with its licence. Code has the
  font of the reader's system.
- The scripts are TypeScript, which Astro reads as it is. Only `ec.config.mjs` is JavaScript, because the tool for the blocks of code looks for
  this name. It passes on `src/code-blocks.ts`.

## Build it

This needs Node.js 22.23.4 or newer, and Rust for the [playground](../playground/README.md#build-it). The site is in `website/dist` afterwards:

<!-- not run: needs Node.js and loads its packages -->
```sh
npm ci --prefix playground --ignore-scripts
playground/build.sh
npm ci --prefix website --ignore-scripts
npm run build --prefix website
```

`npm run dev --prefix website` shows the pages while you write, without the playground and the search.

## Test it

The tests use the browser and the axe-core of the playground, and Firefox. `FIREFOX` names another one than `/usr/bin/firefox`:

<!-- not run: needs Node.js, Chrome and Firefox -->
```sh
npm test --prefix website
```

The first step checks the types. `npm run check --prefix website` does only that, in a few seconds and without a browser.

Each pull request runs these tests ([test.yml](../.github/workflows/test.yml)), and every push to `main` puts the site online
([pages.yml](../.github/workflows/pages.yml)). For this, "GitHub Actions" has to be the source under "Pages" in the settings of the
repository, and `confq.dev` the domain. The address that GitHub gives, `mekkyz.github.io/confq`, leads there.

## Another address

`homepage` in `package.json` is the address of the site, and all pages follow it. `git grep -l https://confq.dev` lists the other files with
a link to the site. A build with `ADDRESS=https://example.org/confq/` in front tries another address, also one below a folder.
