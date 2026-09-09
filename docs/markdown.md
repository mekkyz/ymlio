# Change the YAML at the top of Markdown files

Pages for a site made with Hugo or Jekyll, or a file such as `SKILL.md`, often start with YAML between two lines of `---`, called front
matter. confq reads it, and a change there leaves every byte below it as it is.

<!-- file: content/first.md -->
```markdown
---
title: Our first post   # shown in the menu
draft: true
tags: [news, "team"]
---

# Hello

**Welcome!** You can read our news here: twice a week.
```

```console
$ confq get content/first.md title
Our first post
$ confq set content/first.md draft false 'tags[+]' shop
changed content/first.md (2 lines changed, 7 stay exactly as they are)
$ head -n 5 content/first.md
---
title: Our first post   # shown in the menu
draft: false
tags: [news, "team", shop]
---
```

The names end with `.md`, `.markdown` or `.mdx`. `paths`, `why`, `delete`, `rename`, `move`, `sort`, `patch`, `edit`, `lint` and `diff`
work in the same way, and so does `--format json`.

## All pages at once

A pattern in quotes that ends with `.md` finds Markdown files. A folder alone still means only its `.yml` and `.yaml` files.

<!-- file: content/news/second.md -->
```markdown
---
title: The shop is open
draft: yes
---

**Come in!** We have cake.
```

<!-- file: content/README.md -->
```markdown
# How to write a page

Each page starts with a title.
```

```console
$ confq lint 'content/**/*.md'
note: content/README.md has no YAML at the top and is left out
content/news/second.md:3:8: Programs with YAML 1.1 read yes as true, others read it as text. Write "yes" in quotes if it is a text, or true if it is a switch. (boolean-word)
1 finding in 1 of 2 files
$ confq set 'content/**/*.md' draft false
note: content/README.md has no YAML at the top and is left out
note: content/news/second.md: line 3: the value was a text and is now true or false, use --text to keep it a text
content/news/second.md:3  draft  changed
1 value in 1 file changed, 1 is so already
$ confq get 'content/**/*.md' draft
false
false
note: content/README.md has no YAML at the top and is left out
```

Either all files change or none.

`paths`, `delete`, `rename`, `move` and `sort` take a pattern too. A pattern with `**` leaves out `node_modules`, unless it has this name.

`lint` says nothing about the text below, so it does not find a merge conflict there. `confq lint FILE --repair` repairs only the YAML at
the top.

## Where the YAML ends

- The first line is `---`. The next line with only `---` or `...` is the end, as in YAML itself. A line in a text is no end if it has
  spaces in front.
- If the second line is missing, confq can only read the whole file as YAML. If that fails, it says which line is missing. With a pattern,
  such a page is an error for every command except `lint`, because somebody may still be writing it. Add the line, or use a smaller pattern.
- A change that would move the end is refused, unless all of the page is read as YAML.

A line below the end has no value:

```console
$ confq get content/first.md:9
error: content/first.md: line 9 is below the YAML at the top, which ends on line 4
```

## A page that is YAML by chance

Some pages can be read as YAML as a whole, for example if there are only headings and a list below. If you name such a file, confq reads
all of it first, as version 1.0 did, so that no script gets another answer. If the call ends with an error, confq does it again with only
the YAML at the top.

<!-- file: tasks.md -->
```markdown
---
title: Tasks
---

# Today

- call Ada
- bake a cake
```

```console
$ confq paths tasks.md
title	Tasks	1
[0]	call Ada	2
[1]	bake a cake	2
$ confq get tasks.md '[1]'
bake a cake
```

With a pattern, only the top is read:

```console
$ confq get 'tasks*.md' '[*]'
Tasks
```

If a change lands in the text of such a page, a note says so. `lint` leaves a page out if it is a template for it, as with a line
`{% raw %}` below. A pattern checks the top of this page too.

## What does not work

- `split`, `check`, `combine --into`, `log` and the key `h` of the [interactive view](view.md) do not know the YAML at the top and stop,
  unless all of the page can be read as YAML. `validate` compares no Markdown files, and in an [editor](editors.md), `confq lsp` says
  nothing about them.
- `lint` finds no Markdown files with a pattern if the call names other files too, because version 1.0 did not check them there. A note says
  so. Make two calls.
- `git diff` [with confq](commands/confq-diff.md) shows the lines of a page, unless all of it can be read as YAML. So you see a change in
  the text too.
- confq cannot tell that standard input is Markdown, so [`--language markdown`](formats.md#standard-input) says it. `diff` takes the kind
  from the other file: `git show main:content/first.md | confq diff - content/first.md`.
- A page without YAML at the top does not get one, and TOML between two lines of `+++` is not read.

---

Next: [change a value and keep the comments](changing-values.md)
