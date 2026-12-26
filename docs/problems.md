# YAML errors: mapping values are not allowed, and others

Look for the message of Docker Compose, kubectl, Helm, PyYAML or VS Code. Below it is the usual mistake and how to repair it.

## Check a file from the command line

Many programs name a line, but often the mistake is further up. `confq lint` looks for the real place, says what is wrong and shows a
possible repair:

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: "nginx:1.29
    ports: ["80:80"]
```

```console
$ confq lint compose.yml
compose.yml:3:12: This is not valid YAML: the quote opened here ends only 1 line below, and what follows makes no sense. Add the missing quote at the end of this line. (syntax)
compose.yml:3: possible repair: write " at the end of the value
  - 3 |     image: "...
  + 3 |     image: "..."

  With this change the file can be read. Nothing was written, confq lint compose.yml --repair writes it.

1 finding in 1 file
```

Docker Compose names line 4 here. You can also type `confq compose.yml`, which opens the file at the mistake. There `r` makes the repair,
and `s` and enter save it. `confq lint compose.yml --repair` does the same without a screen. The repair is a guess, so read it. With broken
files from questions on the web, it was exactly what the person had meant in about 6 of 10 cases.

Without confq, `yamllint compose.yml` or `yq . compose.yml` also tell you if a file can be read, with the messages below.

## What Docker Compose, kubectl and PyYAML say

### error converting YAML to JSON

kubectl and Helm write this in front of the real message, such as `did not find expected key`. So look for the part after it on this page.

With Helm, the line number belongs to the finished text and not to your template. `helm template . --debug` prints this text, although it is
broken. Helm counts from the first line of the broken object, so line 1 is usually its `apiVersion`.

If the part after it is `invalid map key`, there is a `{{ }}` without quotes in the file:

- If kubectl says it, the file is a template that Helm has to fill in first: `helm template . | kubectl apply -f -`.
- If Helm says it about `values.yaml`, put the value there in quotes. Helm does not fill in `values.yaml` by itself, so for a key `url` also
  write `{{ tpl .Values.url . }}` in the template.

### mapping values are not allowed in this context

PyYAML says "mapping values are not allowed here", and Ansible "Colons in unquoted values must be followed by a non-space character".
There is a colon where no key can start. Often it belongs to a text, which then needs quotes:

<!-- file: colon.yml -->
```yaml
web:
  image: nginx
  title: Shop: the start page
```

```console
$ confq lint colon.yml
colon.yml:3:14: This is not valid YAML: this value has a colon with a space, so it looks like a second key. Put the whole value in double quotes. (syntax)
colon.yml:3: possible repair: put quotes around the whole value
  - 3 |   title: ...: ...
  + 3 |   title: "...: ..."

  With this change the file can be read. Nothing was written, confq lint colon.yml --repair writes it.
  Another possible repair, line 3, two keys cannot be on the same line: start the second key on the next line, confq lint colon.yml --repair=2 writes it

1 finding in 1 file
```

Or the line has one space too many, so it looks like a part of the value above:

<!-- file: too-far.yml -->
```yaml
web:
  image: nginx
   ports: ["80:80"]
```

```console
$ confq lint too-far.yml
too-far.yml:3:4: This is not valid YAML: this line has 3 spaces, so it is read as a part of the value on line 2. Use 2 spaces, like the keys before it. (syntax)
too-far.yml:3: possible repair: write 2 spaces before it
  - 3 |    ports: ["..."]
  + 3 |   ports: ["..."]

  With this change the file can be read. Nothing was written, confq lint too-far.yml --repair writes it.
  Another possible repair, line 3, this line has 3 spaces too many at the start: write 0 spaces before it, confq lint too-far.yml --repair=2 writes it

1 finding in 1 file
```

If the line looks fine, look at the one above it. Its colon is missing, as here, or the space after the colon, as in `image:nginx`:

<!-- file: missing.yml -->
```yaml
web:
  environment
    DEBUG: "1"
```

```console
$ confq lint missing.yml
missing.yml:2:3: This is not valid YAML: "environment" has no colon, so it and the next line are read as one key. Add a colon after it, or put the whole text in quotes. (syntax)
missing.yml:2: possible repair: write a colon at the end of this line
  - 2 |   ...
  + 2 |   environment:

  With this change the file can be read. Nothing was written, confq lint missing.yml --repair writes it.
  Another possible repair, line 3, this line has 4 spaces too many at the start: write 0 spaces before it, confq lint missing.yml --repair=2 writes it

1 finding in 1 file
```

If there is another key above `environment`, kubectl and PyYAML say `could not find expected ':'` for this.

### did not find expected key

PyYAML says `expected <block end>, but found '<block mapping start>'` or something like it. Usually the indentation is wrong: a line
has one space too few, so it matches no line above it:

<!-- file: too-short.yml -->
```yaml
services:
  web:
    image: nginx
   ports: ["80:80"]
```

```console
$ confq lint too-short.yml
too-short.yml:4:4: This is not valid YAML: this line has 3 spaces, but the keys before it have 4. Use 4 spaces, like the keys before it. (syntax)
too-short.yml:4: possible repair: write 4 spaces before it
  - 4 |    ports: ["..."]
  + 4 |     ports: ["..."]

  With this change the file can be read. Nothing was written, confq lint too-short.yml --repair writes it.
  Another possible repair, line 4, this line has 1 space too many at the start: write 2 spaces before it, confq lint too-short.yml --repair=2 writes it
  Another possible repair, line 4, this line has 3 spaces too many at the start: write 0 spaces before it, confq lint too-short.yml --repair=3 writes it

1 finding in 1 file
```

The other cause is a quote. If it is never closed and another quote follows later, as in the first example on this page, the mistake is
above the line that is named. If something follows after the closing quote, as in `command: "nginx" -g`, the whole value needs quotes.
Ansible says "Values starting with a quote must end with the same quote" then.

### found unexpected end of stream

A quote is never closed, and no other one follows. The line that is named is the end of the file, but the mistake can be far above it:

<!-- file: open-quote.yml -->
```yaml
web:
  image: "nginx:1.29
  ports:
    - 80:80
```

```console
$ confq lint open-quote.yml
open-quote.yml:2:10: This is not valid YAML: the quote " is never closed. Add the missing quote at the end of this line. (syntax)
open-quote.yml:2: possible repair: write " at the end of the value
  - 2 |   image: "...
  + 2 |   image: "..."

  With this change the file can be read. Nothing was written, confq lint open-quote.yml --repair writes it.

1 finding in 1 file
```

### did not find expected '-' indicator

A line among the items of a list has no dash. PyYAML says `expected <block end>, but found '?'`. If the line is a new item, it needs a dash.
If it belongs to the item above, it needs more spaces:

<!-- file: no-dash.yml -->
```yaml
steps:
  - name: build
  run: make
```

```console
$ confq lint no-dash.yml
no-dash.yml:3:3: This is not valid YAML: this line is among the items of a list, but it has no dash. Write "- " before it, or use more spaces if it belongs to the item above. (syntax)
no-dash.yml:3: possible repair: start it below the first letter after the dash
  - 3 |   run: ...
  + 3 |     run: ...

  With this change the file can be read. Nothing was written, confq lint no-dash.yml --repair writes it.
  Another possible repair, line 3, this line is among the items of a list, but it has no dash: write - and a space before it, confq lint no-dash.yml --repair=2 writes it
  Another possible repair, line 3, this line has 2 spaces too many at the start: write 0 spaces before it, confq lint no-dash.yml --repair=3 writes it

1 finding in 1 file
```

### found character that cannot start any token

Ansible says "Tabs are usually invalid in YAML". The line starts with a tab. YAML only allows spaces there, and an editor may show both
in the same way:

<!-- file: tab.yml -->
```yaml
web:
	image: nginx
```

```console
$ confq lint tab.yml
tab.yml:2:1: This is not valid YAML: a tab is used for the indentation. Use spaces, YAML does not allow tabs here. (syntax)
tab.yml:2: possible repair: write 2 spaces and no tab
  - 2 | 	image: ...
  + 2 |   image: ...

  With this change the file can be read. Nothing was written, confq lint tab.yml --repair writes it.

1 finding in 1 file
```

Further down in a file, Docker Compose and kubectl say `found a tab character that violates indentation` for the same mistake.

If there is no tab, the value starts with `%`, `@` or a backtick. Put it in quotes, such as `image: "@shop/web"`.

### could not find expected ':'

A key has no colon, one line above the line that is named:

<!-- file: no-colon.yml -->
```yaml
web:
  image: nginx
  ports
  restart: always
```

```console
$ confq lint no-colon.yml
no-colon.yml:3:8: This is not valid YAML: a colon is missing after "ports". Add a colon and a space after the key, or indent the line if it belongs to the value above. (syntax)
no-colon.yml:3: possible repair: write a colon at the end of this line
  - 3 |   ...
  + 3 |   ports:

  With this change the file can be read. Nothing was written, confq lint no-colon.yml --repair writes it.
  Another possible repair, line 3, this line belongs to the value above, so it needs spaces at its start: write spaces before it, confq lint no-colon.yml --repair=2 writes it

1 finding in 1 file
```

A missing space gives the same message, after a colon as in `image:nginx` or after a dash as in `-"443:443"`. If no item of a list has the
space, the whole list is one text, and Docker Compose says `must be a array`. `lint` says so in a note.

If the line above starts with `<<<<<<<`, git has left a conflict in the file. See
[in the middle of a conflict](merge.md#in-the-middle-of-a-conflict).

### did not find expected ',' or ']'

A bracket is not closed. The line that is named is the one after it:

<!-- file: bracket.yml -->
```yaml
web:
  ports: ["80:80"
  image: nginx
```

```console
$ confq lint bracket.yml
bracket.yml:2:10: This is not valid YAML: the [ is not closed before the next line that starts with a key. Add a ], or put the text in quotes if the [ belongs to it. (syntax)
bracket.yml:2: possible repair: write ] at the end of this line
  - 2 |   ports: ["..."
  + 2 |   ports: ["..."]

  With this change the file can be read. Nothing was written, confq lint bracket.yml --repair writes it.
  Another possible repair, line 2, a value that starts with [ needs quotes if it is a text: put quotes around the whole value, confq lint bracket.yml --repair=2 writes it

1 finding in 1 file
```

### did not find expected hexadecimal number

This is a Windows path in double quotes. A backslash has a special meaning there, and `\U` starts the number of a character:

<!-- file: backslash.yml -->
```yaml
volumes: ["C:\Users\anna:/data"]
```

```console
$ confq lint backslash.yml
backslash.yml:1:14: This is not valid YAML: "\U" is not an escape that YAML knows. Write \\ for a backslash, or use single quotes. (syntax)
backslash.yml:1: possible repair: write two backslashes
  line 1 changes

  With this change the file can be read. Nothing was written, confq lint backslash.yml --repair writes it.

1 finding in 1 file
```

Use single quotes here, as in `'C:\Users\anna:/data'`, because a backslash is only a backslash in them. With the possible repair the file
loads, but `\a` has a special meaning too, so the path would be wrong. For `"C:\data"` the message is `found unknown escape character`, and
single quotes help there too.

### unknown anchor 'defaults' referenced

PyYAML says `found undefined alias`. `*defaults` is an alias: it repeats the block with the anchor `&defaults` in front of it, and there is
none above it in this file. That happens if you copy a service into another file.

If a text starts with a star, it needs quotes. Docker Compose gives the same message for it, and kubectl and PyYAML say
`expected alphabetic or numeric character`:

<!-- file: star.yml -->
```yaml
hosts: [*.example.org]
```

```console
$ confq lint star.yml
star.yml:1:9: There is no anchor with this name above this alias with a star in this document, so the file cannot be read. Put the anchor in front of the value to repeat, or write it in quotes if it is a text. (unknown-alias)
1 finding in 1 file
```

### mapping key "image" already defined

The same key is there twice. PyYAML says nothing and takes the last one, so the first value is lost without a message:

<!-- file: twice.yml -->
```yaml
web:
  image: nginx
  image: caddy
```

```console
$ confq lint twice.yml
twice.yml:3:3: The key image is already on line 2, so one of the two values is lost or the file is refused. Remove one of them or rename it. (duplicate-key)
1 finding in 1 file
```

Two merge keys in one map are refused as well: Docker Compose says `mapping key "<<" already defined`, js-yaml 5 `duplicated mapping key`,
and the npm package `yaml` `Map keys must be unique`. `lint` shows how to [write one `<<` with a list](lint.md#duplicate-key).

If both values are meant, give the key on one of the lines another name:

```console
$ confq rename twice.yml:3 image_proxy --dry-run
--- twice.yml
+++ twice.yml (changed)
@@ -1,3 +1,3 @@
 web:
   image: nginx
-  image: caddy
+  image_proxy: caddy
dry run, nothing was written (1 line changed, 2 stay exactly as they are)
```

If one of them is a mistake, delete it by its line. Without the first one, nothing changes for programs that take the last one:

```console
$ confq delete twice.yml:2
twice.yml:2  web.image  removed
changed twice.yml (1 line removed, 2 stay exactly as they are)
```

### invalid leading UTF-8 octet

The file was saved in the old Windows encoding, and it has a letter such as `ü` in it. PyYAML says
`'utf-8' codec can't decode byte 0xfc`. confq names the place:

<!-- run
printf 'name: B\374cher\n' > shop.yml
-->
```console
$ confq lint shop.yml
shop.yml:1:8: The file is not UTF-8 text, so it cannot be read. Save the file as UTF-8. (syntax)
1 finding in 1 file
```

In VS Code, click on the encoding at the bottom right and choose "Reopen with Encoding" and "Western (Windows 1252)". When the letters look
right, click there again and choose "Save with Encoding" and "UTF-8". If you save without the first step, the letters are lost. In Notepad,
choose UTF-8 in the window of "Save as".

### What VS Code, Prettier and other JavaScript programs say

Prettier and the YAML extension of VS Code use the package `yaml`, and Serverless uses `js-yaml`. Both have other words for the same
mistakes:

| Message | Look at |
|---|---|
| `bad indentation of a mapping entry` | [mapping values are not allowed](#mapping-values-are-not-allowed-in-this-context), [did not find expected key](#did-not-find-expected-key) or [did not find expected '-' indicator](#did-not-find-expected---indicator) |
| `Nested mappings are not allowed in compact mappings` | [mapping values are not allowed](#mapping-values-are-not-allowed-in-this-context) |
| `All mapping items must start at the same column` | [did not find expected key](#did-not-find-expected-key) or [did not find expected '-' indicator](#did-not-find-expected---indicator) |
| `can not read a block mapping entry; a multiline key may not be an implicit key` | [could not find expected ':'](#could-not-find-expected-) |
| `Implicit keys need to be on a single line` | [could not find expected ':'](#could-not-find-expected-) |
| `unexpected end of the stream within a double quoted scalar` | [found unexpected end of stream](#found-unexpected-end-of-stream) |
| `deficient indentation` | [found unexpected end of stream](#found-unexpected-end-of-stream) or [did not find expected ','](#did-not-find-expected--or-) |
| `Missing closing "quote` | [found unexpected end of stream](#found-unexpected-end-of-stream) |
| `tab characters must not be used in indentation` | [found character that cannot start any token](#found-character-that-cannot-start-any-token) |
| `Tabs are not allowed as indentation` | [found character that cannot start any token](#found-character-that-cannot-start-any-token) |
| `duplicated mapping key` | [mapping key already defined](#mapping-key-image-already-defined) |
| `Map keys must be unique` | [mapping key already defined](#mapping-key-image-already-defined) |

## What confq does not check

If the message is `cannot unmarshal number into Go struct field`, the YAML is fine and
[a value needs quotes](surprising-values.md#cannot-unmarshal-number-into-go-struct-field).

If `confq lint` finds nothing and the program still refuses the file, a key is probably wrong for this program, for example `port:` instead
of `ports:`. [`confq validate`](commands/confq-validate.md) finds that for Kubernetes, Kustomize, Compose, GitHub, GitLab and Helm, and with
`--schema` for other files. These tools check more than keys and values, such as an expression in a workflow or a variable that is missing:

- Docker Compose: `docker compose config --quiet`
- GitHub workflows: [actionlint](https://github.com/rhysd/actionlint)
- Kubernetes: [kubeconform](https://github.com/yannh/kubeconform)

For the style of a file, such as long lines, there are [yamllint and ryl](yamllint-and-ryl.md). confq has no extension for VS Code. The
[YAML extension by Red Hat](https://marketplace.visualstudio.com/items?itemName=redhat.vscode-yaml) shows broken lines and unknown keys
while you type.

## What confq says

### exists already with other content

`split` found a part that differs from `compose.yml` and does not overwrite it, because it could be your last change. Look with
`confq check` at what differs. `combine` keeps the text of the parts and `split --force` the one of `compose.yml`, see
[the parts win](way-back.md#the-parts-win).

### the part db.yml is missing, or the file has no entry in compose.yml

Somebody deleted, renamed or added a file, or added the service to `compose.yml`. In the last case `--delete` would remove it again, so
read [new, renamed and deleted parts](way-back.md#new-renamed-and-deleted-parts) first.

### there is nothing at services.wbe

The path has a mistake. confq lists the keys that are there:

<!-- run
printf 'services:\n  web:\n    image: nginx:1.29\n' > compose.yml
-->
```console
$ confq get compose.yml services.wbe.image
error: compose.yml: there is nothing at services.wbe: the keys are web (line 2)

  tip: did you mean confq get compose.yml services.web.image
```

`confq set` says "it looks like a typo of image" for the same reason. If you do want a new key with that name, add `--create`.

A key with a dot in it, such as `database.yml`, needs [double quotes in the path](path-syntax.md#keys-with-dots-and-slashes). If you type a
path as for yq, such as `.services.web`, the tip has the [form for confq](path-syntax.md#if-you-know-yq).

### 2 documents have this path

The file holds several objects with `---` between them. Say which one you mean with [`--document` or
`--where`](documents.md#change-one-document).

### exists and is not from confq

`combine -o compose.yml` wants to write a new file over one that confq did not make. If you want to put parts back, you need `--into` in
place of `-o`. If the parts look like they are from this file, a tip has the whole command. `--force` would remove everything else in it.

### services.yml: the file is missing

You probably typed `confq check docker-compose.yml` to look for mistakes. That is `confq lint docker-compose.yml`, because `check` compares
a file with its parts.

### a run of confq was stopped in the middle of writing

confq was killed, or the computer went off, while it wrote several files. The next change with confq in this folder
[puts everything back first](files.md#if-a-run-is-stopped).

---

Next: [the file loads, but `no` arrives as false](surprising-values.md)
