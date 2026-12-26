# The rules of confq lint

`confq lint` ends each finding with the name of a rule. Here you can look up what the rule means and how to correct the line.

If the value is right as it is, [allow it with a comment](#exceptions). Dates, `y` and `n` are not reported. Some programs read them
differently too, but they are nearly always written that way on purpose.

## boolean-word

Programs with YAML 1.1, such as Ansible and PyYAML, read `yes`, `no`, `on` and `off` without quotes as true or false.
[Which program reads what](surprising-values.md#which-program-reads-what) has a table.

<!-- file: boolean-word.yml -->
```yaml
country: no
```

```console
$ confq lint boolean-word.yml
boolean-word.yml:1:10: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/boolean-word.yml -->
```yaml
country: "no"
```

The key `on` of a GitHub workflow is not reported, because GitHub reads it as a text.

## lost-zero

A version such as `3.10` without quotes is a number, and the number 3.10 is the same as 3.1.

<!-- file: lost-zero.yml -->
```yaml
python-version: 3.10
```

```console
$ confq lint lost-zero.yml
lost-zero.yml:1:17: This is read as a number, so 3.10 becomes 3.1. Write "3.10" in quotes if it is a version or a name. (lost-zero)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/lost-zero.yml -->
```yaml
python-version: "3.10"
```

confq looks at the key and at the other items of a list to tell a version from an amount, so `price: 2.50` is not reported.

## leading-zero

A number loses the zero at its start, and some programs even read an octal number.

<!-- file: leading-zero.yml -->
```yaml
zip: 01234
```

```console
$ confq lint leading-zero.yml
leading-zero.yml:1:6: Programs with YAML 1.1 read this as an octal number, others as a decimal one. Write it in quotes if it is a text, or without the zero if it is a number. (leading-zero)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/leading-zero.yml -->
```yaml
zip: "01234"
```

File modes such as `mode: 0644` are not reported.

## base-60

YAML 1.1 reads numbers with colons, such as ports and times, with base 60.

<!-- file: base-60.yml -->
```yaml
ports:
  - 22:22
start: 12:30:00
```

```console
$ confq lint base-60.yml
base-60.yml:2:5: Programs with YAML 1.1 read 22:22 as a number, such as 1342. Write "22:22" in quotes. (base-60)
base-60.yml:3:8: Programs with YAML 1.1 read 12:30:00 as the number 45000. Write "12:30:00" in quotes. (base-60)
2 findings in 1 file
```

Corrected:

<!-- file: fixed/base-60.yml -->
```yaml
ports:
  - "22:22"
start: "12:30:00"
```

## number-or-text

YAML 1.1 and 1.2 write numbers differently, so some programs read a number and others a text.

<!-- file: number-or-text.yml -->
```yaml
rows: 1_000
limit: 1e3
```

```console
$ confq lint number-or-text.yml
number-or-text.yml:1:7: Programs with YAML 1.1 read this as a number, others read it as text. Write it in quotes if it is a text, or with normal digits if it is a number. (number-or-text)
number-or-text.yml:2:8: Programs with YAML 1.2 read this as a number, others read it as text. Write it in quotes if it is a text, or with a point and a sign, such as 1.0e+3, if it is a number. (number-or-text)
2 findings in 1 file
```

Corrected:

<!-- file: fixed/number-or-text.yml -->
```yaml
rows: 1000
limit: 1000
```

## rounded-number

JavaScript and some other programs only keep about 15 digits of a whole number and round the rest.

<!-- file: rounded-number.yml -->
```yaml
account: 12345678901234567890
```

```console
$ confq lint rounded-number.yml
rounded-number.yml:1:10: JavaScript and other programs that round large numbers read another number here. Write it in quotes if it is an id. (rounded-number)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/rounded-number.yml -->
```yaml
account: "12345678901234567890"
```

A number that looks the same after rounding is not reported.

## lost-color

A `#` after a space starts a comment, so the colour is lost and the value is empty.

<!-- file: lost-color.yml -->
```yaml
background: #ff8800
```

```console
$ confq lint lost-color.yml
lost-color.yml:1:13: The # starts a comment, so this value is empty and the color is lost. Write the color in quotes, together with its #. (lost-color)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/lost-color.yml -->
```yaml
background: "#ff8800"
```

## duplicate-key

The same key is there twice in one map. Many programs take the last value without a word, others refuse the file.

<!-- file: duplicate-key.yml -->
```yaml
port: 80
name: web
port: 8080
```

```console
$ confq lint duplicate-key.yml
duplicate-key.yml:3:1: The key port is already on line 1, so one of the two values is lost or the file is refused. Remove one of them or rename it. (duplicate-key)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/duplicate-key.yml -->
```yaml
port: 8080
name: web
```

Two merge keys (`<<`) in one map are a mistake too. Docker Compose refuses such a file, and PyYAML 6.0.5 loses the keys of the first one
without a word:

<!-- file: two-merge-keys.yml -->
```yaml
small: &small {memory: 256, restart: always}
large: &large {memory: 1024}
web:
  <<: *small
  <<: *large
```

```console
$ confq lint two-merge-keys.yml
two-merge-keys.yml:5:3: The merge key << is already on line 4, so some programs refuse the file, and others lose keys. Write one with a list: <<: [*large, *small] keeps the values of PyYAML, Ruby and Helm, <<: [*small, *large] those of js-yaml 4. (duplicate-key)
1 finding in 1 file
```

In a list, the first map counts in [most programs](surprising-values.md#merge-keys). So `<<: [*large, *small]` gives `web` the `memory` of
`large` and the `restart` of `small`.

## unknown-alias

A `*` at the start of a value is an alias: it points to an anchor (`&`) further up in the same document. Without the anchor, the file
cannot be read.

<!-- file: unknown-alias.yml -->
```yaml
host: *.example.com
```

```console
$ confq lint unknown-alias.yml
unknown-alias.yml:1:7: There is no anchor with this name above this alias with a star in this document, so the file cannot be read. Put the anchor in front of the value to repeat, or write it in quotes if it is a text. (unknown-alias)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/unknown-alias.yml -->
```yaml
host: "*.example.com"
```

## template-braces

YAML reads `{{ name }}` without quotes as a map in a map. This is a common mistake in Ansible files. `confq set` writes the quotes itself.

<!-- file: template-braces.yml -->
```yaml
image: {{ image }}
```

```console
$ confq lint template-braces.yml
template-braces.yml:1:8: {{ image }} without quotes is a map in a map, and many programs refuse the file. Write "{{ image }}" in quotes. (template-braces)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/template-braces.yml -->
```yaml
image: "{{ image }}"
```

With an action of Helm in this place, such as `{{ .Values.image }}`, the file is a [template](#templates).

## list-in-text

A line that is deeper than the dash of an item goes on with the text of this item, also if it starts with a dash. No program reports it,
so here the container gets one variable with a strange value and not two:

<!-- file: list-in-text.yml -->
```yaml
environment:
  - USER=shop
   - PORT=8080
```

```console
$ confq lint list-in-text.yml
list-in-text.yml:3:4: This is no new item, it is a part of the text on line 2, because its dash is deeper than the one above. Put the dash in the column of the one above, or write the text in quotes. (list-in-text)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/list-in-text.yml -->
```yaml
environment:
  - USER=shop
  - PORT=8080
```

Behind a key, such as `expr: a` with `- b` below it, it can be a formula, so confq says nothing there.

If the dash belongs to the text, write the comment `# confq: ignore list-in-text` above the item. In the text, a comment would end it.

## invisible-character

You cannot see these characters. They often come along when you copy from a web page or a chat, like the one between `ad` and `min` here:

<!-- file: invisible-character.yml -->
```yaml
user: ad​min
```

```console
$ confq lint invisible-character.yml
invisible-character.yml:1:9: The invisible character U+200B (zero width space) is part of this value, so it is not the text that you see. Delete it. (invisible-character)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/invisible-character.yml -->
```yaml
user: admin
```

Some languages and emoji need such characters, and there they are not reported.

## extra-comma

Plain JSON has no comma behind the last entry of a map or a list.

<!-- file: extra-comma.json -->
```json
{"name": "shop", "files": ["dist",]}
```

```console
$ confq lint extra-comma.json
extra-comma.json:1:34: Plain JSON has no comma behind the last entry, so many programs refuse the file. Remove it. (extra-comma)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/extra-comma.json -->
```json
{"name": "shop", "files": ["dist"]}
```

It is not reported in files whose programs allow it, such as `tsconfig.json`, `.jsonc` and the ones in `.vscode`, and in other files with
comments. In [`package.json`](#comment-in-json) it always is.

## comment-in-json

npm and Composer refuse to read `package.json`, `package-lock.json` and `composer.json` if there is a comment in them.

<!-- file: package.json -->
```json
{
  // the shop
  "name": "shop"
}
```

```console
$ confq lint package.json
package.json:2:3: npm and Composer refuse this file, because there is a comment in it. Remove the comment. (comment-in-json)
1 finding in 1 file
```

Corrected:

<!-- file: fixed/package.json -->
```json
{
  "name": "shop"
}
```

In other JSON files comments are not reported.

## syntax

No program can read this file. One that ends with `.json`, `.jsonc` or `.code-workspace` has to be JSON, so YAML in it is reported too, and
one that ends with `.toml` has to be [TOML](toml.md#what-does-not-work-yet). For YAML and JSON, `lint` shows a possible repair with it:

<!-- file: syntax.yml -->
```yaml
title: Shop: the start page
```

```console
$ confq lint syntax.yml
syntax.yml:1:12: This is not valid YAML: this value has a colon with a space, so it looks like a second key. Put the whole value in double quotes. (syntax)
syntax.yml:1: possible repair: put quotes around the whole value
  - 1 | title: ...: ...
  + 1 | title: "...: ..."

  With this change the file can be read. Nothing was written, confq lint syntax.yml --repair writes it.
  Another possible repair, line 1, two keys cannot be on the same line: start the second key on the next line, confq lint syntax.yml --repair=2 writes it

1 finding in 1 file
```

Corrected:

<!-- file: fixed/syntax.yml -->
```yaml
title: "Shop: the start page"
```

<!-- run
confq lint fixed 2> /dev/null
-->

[YAML error messages and what to do](problems.md) has the usual mistakes. There is no repair for templates, for
[very large files](how-it-works.md#limits) and for a text that is not YAML at all, such as a log.

## Exceptions

Sometimes the value is fine, such as `become: yes` in Ansible. A comment on the same line or above it turns a rule off there:

<!-- file: playbook.yml -->
```yaml
- hosts: all
  become: yes # confq: ignore boolean-word
  vars:
    # confq: ignore lost-zero, leading-zero
    codes: [1.10, 007]
    debug: no
```

```console
$ confq lint playbook.yml
playbook.yml:6:12: Programs with YAML 1.1 read no as false, others read it as text. Write "no" in quotes if it is a text, or false if it is a switch. (boolean-word)
1 finding in 1 file
```

`# confq: ignore file boolean-word` anywhere in the file turns the rule off for the whole file. In a text over several lines there are no
comments, so one beside its `|` or `>`, or above its first line, counts for the whole text. You can add a reason after a second `#`, as in
`# confq: ignore boolean-word # Ansible wants it`. For a duplicate key, the comment belongs to the second one, and for `list-in-text` above
the item. The rules of [validate](commands/confq-validate.md) can stand in the same comment.

`--ignore` turns a rule off for all files:

```console
$ confq lint --ignore boolean-word playbook.yml
no findings in 1 file
```

A name that is no rule is an error, in a comment too, so a typo does not go unnoticed. In a comment of a [template](#templates), it only
gets a note. But with `ignore syntax` a broken file passes, and
then nobody hears of it.

`--exclude` skips files and folders by name, by pattern or by path:

<!-- run
mkdir -p k8s/vendor && printf 'port: 80\n' > k8s/app.yml && printf 'a: no\n' > k8s/vendor/other.yml
-->
```console
$ confq lint --exclude vendor,'*.tmpl.yml' k8s
no findings in 1 file
```

In a path, `**` means any number of folders, or none, such as `'k8s/**/test/*.yml'`. What is left out is never opened.

`--format github` shows the findings [in a pull request on GitHub](github-actions.md), and `--format gitlab` writes the report for
[a merge request on GitLab](gitlab.md). In both, and with `--format sarif`, `syntax` and `unknown-alias` are errors and all other rules are
warnings, which GitLab calls `major` and `minor`. The exit code is 1 for both kinds. If a file cannot be opened, `lint` names it, checks the
others and ends with exit code 2.

## Templates

A template only becomes YAML when it runs, so `lint` does not check everything in it, and a note says so. A file is a template if it has
lines such as `{{- if }}`, `{% if %}` or `<% if %>`, or a value such as `{{ .Values.name }}` or `{{ name }}-web` without quotes. In a
folder, `lint` only looks at `.yml` and `.yaml`, so name other templates yourself, as in `confq lint templates/*.j2`.

In a template of Helm or Jinja, notes name what is probably wrong. They are not findings, so the exit code stays 0. The first line that is
probably a mistake comes first. Here a colon is missing:

<!-- file: deployment.yaml -->
```yaml
{{- if .Values.enabled }}
kind: Deployment
metadata:
  name {{ .Release.Name }}
  labels: {{- include "web.labels" . | nindent 4 }}
{{- end }}
```

```console
$ confq lint deployment.yaml
note: deployment.yaml: template, not everything is checked (line 1 only becomes YAML when the template runs)
note: deployment.yaml:4:3: probably a mistake: a colon is missing. Write a colon and a space after the key. This is a template, so only its result can tell for sure.
no findings in 0 files
```

If confq can read the whole template, `lint` also names values that programs read differently. Otherwise a note says from which line on it
cannot. The note about a value has the rule but not the value, because that could be a password:

<!-- file: configmap.yaml -->
```yaml
kind: ConfigMap
data:
  name: {{ .Values.name }}
  debug: no
```

```console
$ confq lint configmap.yaml
note: configmap.yaml: template, not everything is checked (line 3 only becomes YAML when the template runs)
note: configmap.yaml: line 4: yes, no, on or off without quotes. Programs with YAML 1.1, such as Ansible and PyYAML, read these words as true or false. Write a text in quotes, and a switch as true or false. (boolean-word)
no findings in 0 files
```

A key that is twice in one map gets a note too, but only if one of the two is always there together with the other. In an `if` and its
`else`, it is right. If a later key is meant to replace the first one, put the first one into an `else`, because some programs refuse a
file with both. `unknown-alias` and `template-braces` are not checked, because an action can write the anchor, and `{{ }}` without quotes
is right in a template.

confq does not run the template. It tries several ways through the `if`, `else` and `range` blocks, and names a mistake only if it is there
on each of them. If the line could still be right, it says nothing, and so it does in a Jinja file with `{% include %}`, `{% extends %}`,
`{% raw %}` or another block that moves its text. Check what the template produces too, with `helm template . | confq lint -`.

- If the line is right, a comment above it turns the note off: `# confq: ignore syntax` for a line that is probably a mistake, and the name
  at the end of the note for the others. The template has to write the comment, so `{{/* */}}` does not work. `--ignore syntax` would also
  hide the mistakes in normal files.
- With `--format github`, a note is shown at the line of a pull request. JSON and SARIF only have the findings, so there the notes are just
  on standard error. At most 20 are shown for one file.
- [In your editor](editors.md), the notes are shown at their lines while you type.
- What is wrong without the template too is a finding with exit code 1, as in any other file: a merge conflict that git left, and most
  mistakes above the first line such as `{{- if }}`, such as a missing quote.
- If the actions in a file are only whole values, as in `name: {{ .Values.name }}`, a missing colon or another mistake in it is a finding
  with exit code 1 too, as in a normal file. Then `unknown-alias` and `template-braces` are checked as well, until the mistake is repaired.
- If a normal file is called a template, such as an Ansible playbook, a value that starts with `{{` needs quotes.
