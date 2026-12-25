// How the Markdown files become pages.
import assert from "node:assert/strict";
import { mkdtemp, mkdir, rm, writeFile } from "node:fs/promises";
import { tmpdir } from "node:os";
import { dirname, join } from "node:path";
import { test } from "node:test";
import { pathToFileURL } from "node:url";
import { idOf, menu, pages } from "../src/docs.ts";
import { deadLinks } from "../src/finish.ts";

const site = "https://example.org/confq/";
const good = {
  "CHANGELOG.md": "# Changelog\n\nWhat changed.\n",
  "docs/README.md": "# Documentation\n\nAll pages.\n\n## Start\n\n- [Install](installation.md): one line\n\n## Guides\n\n- [Guide](guide.md)\n\n## Commands\n\n- [All commands](commands/confq.md)\n\n## Reference\n\n- [Changelog](../CHANGELOG.md)\n",
  "docs/installation.md": "# Install\n\nOne line.\n",
  "docs/guide.md": "# A `good` guide\n\nThe [first](installation.md#top) sentence.\n",
  "docs/commands/confq.md": "# confq\n\nWhat it is.\n\n```text\nconfq FILE\n```\n\nMore.\n\n## Commands\n\n### Take apart\n\n- [split](confq-split.md): take apart\n",
  "docs/commands/confq-split.md": "# confq split\n\nTake apart.\n\n```text\nconfq split FILE\n```\n\nWith `--at` in detail.\n\nMore.\n\n## Examples\n\nOne.\n\n## Flags\n\nAll.\n",
};

const inFolder = async (files, work) => {
  const folder = await mkdtemp(join(tmpdir(), "docs-"));
  try {
    for (const [name, text] of Object.entries(files)) {
      await mkdir(dirname(join(folder, name)), { recursive: true });
      await writeFile(join(folder, name), text);
    }
    return await work(pathToFileURL(`${folder}/`));
  } finally {
    await rm(folder, { recursive: true });
  }
};
const guide = (text) => inFolder({ ...good, "docs/guide.md": text }, (root) => pages(root, site).find(({ id }) => id === "docs/guide"));

test("the address follows from the name of the file", () => {
  assert.deepEqual(
    ["docs/README.md", "docs/way-back.md", "docs/commands/confq.md", "docs/commands/confq-split.md", "CHANGELOG.md"].map(idOf),
    ["docs", "docs/way-back", "docs/commands", "docs/commands/split", "docs/changelog"],
  );
});

test("title and description come from the heading and the first paragraph", async () => {
  const { title, description } = await guide("# A `good` guide\n\n![a picture](../CHANGELOG.md)\n\nThe [first](installation.md) *sentence*\nhas two lines. The second.\n");
  assert.equal(title, "A good guide");
  assert.equal(description, "The first sentence has two lines. The second.");
  await inFolder(good, (root) => {
    const descriptions = Object.fromEntries(pages(root, site).map(({ id, description }) => [id, description]));
    assert.equal(descriptions["docs/commands"], "What it is.");
    assert.equal(descriptions["docs/commands/split"], "Take apart. With --at in detail.");
  });
});

test("the page of a command has the examples before the details", () =>
  inFolder(good, (root) => {
    const found = Object.fromEntries(pages(root, site).map((page) => [page.id, page]));
    assert.match(found["docs/commands/split"].body, /in detail\.\n\n## Examples\n\nOne\.\n\n## Details\n\nMore\.\n\n## Flags\n\nAll\.$/);
    assert.equal(found["docs/commands"].title, "All commands");
  }));

test("comments are left out, and the name of a file becomes a title", async () => {
  const { body } = await guide("# A\n\nText.\n\n<!-- run\nsecret\n-->\n<!-- file: a.yml -->\n```yaml\na: 1 # <!-- stays -->\n```\n\n<!-- not run: a reason -->\n```sh\nls\n```\n");
  assert.equal(body, 'Text.\n\n```yaml title="a.yml"\na: 1 # <!-- stays -->\n```\n\n```sh\nls\n```');
});

test("links lead to pages, and to GitHub for everything else", async () => {
  const text = "# A\n\n[a](installation.md#top) [b](commands/confq-split.md) [c](#here) [d](../install.sh) [e](https://other.example/a.md) ![f](g.png)\n\n```text\n[a](nothing.md)\n```\n";
  await inFolder({ ...good, "docs/guide.md": text, "install.sh": "", "docs/g.png": "" }, (root) => {
    const { body, plain } = pages(root, site).find(({ id }) => id === "docs/guide");
    const github = "https://github.com/mekkyz/confq/blob/main";
    assert.equal(
      body.split("\n")[0],
      `[a](/confq/docs/installation/#top) [b](/confq/docs/commands/split/) [c](/confq/docs/guide/#here) [d](${github}/install.sh) [e](https://other.example/a.md) ![f](g.png)`,
    );
    assert.match(body, /\(nothing\.md\)/);
    assert.match(plain, /^# A\n\n\[a\]\(https:\/\/example\.org\/confq\/docs\/installation\.md#top\)/);
  });
});

test("a dead link, a page without a heading and a page outside of the menu stop the build", async () => {
  await assert.rejects(guide("# A\n\n[a](nothing.md)\n"), /docs\/guide\.md: there is no nothing\.md/);
  await assert.rejects(guide("Text.\n"), /docs\/guide\.md: the first line is no heading/);
  await assert.rejects(guide("# A\n"), /docs\/guide\.md: there is no first paragraph/);
  await inFolder({ ...good, "docs/lost.md": "# A\n\nB.\n" }, (root) => assert.throws(() => menu(root), /does not list docs\/lost\.md/));
});

test("the menu is the list in docs/README.md", () =>
  inFolder(good, (root) => {
    assert.deepEqual(menu(root), [
      { label: "All pages", slug: "docs" },
      { label: "Start", items: [{ label: "Install", slug: "docs/installation" }] },
      { label: "Guides", items: [{ label: "Guide", slug: "docs/guide" }] },
      { label: "Commands", items: [{ label: "All commands", slug: "docs/commands" }, { label: "split", slug: "docs/commands/split", attrs: { class: "command" } }] },
      { label: "Reference", items: [{ label: "Changelog", slug: "docs/changelog" }] },
    ]);
  }));

test("links to missing pages and places are found in the built site", () =>
  inFolder(
    {
      "index.html": '<a href="/confq/a/#here">1</a> <a href="a/#gone">2</a> <a href="/confq/b/">3</a> <a href="/other/">4</a> <img src="c.png"> <a href="https://other.example/x">5</a>',
      "a/index.html": '<h2 id="here"></h2><a href="../">1</a>',
    },
    (root) =>
      assert.deepEqual(deadLinks(new URL(root).pathname, new URL(site)), [
        "index.html: a/#gone",
        "index.html: /confq/b/",
        "index.html: /other/",
        "index.html: c.png",
      ]),
  ));
