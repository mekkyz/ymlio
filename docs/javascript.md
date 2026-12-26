# Change a YAML, JSON or TOML file from JavaScript

`@confq/cli` changes values in a YAML, JSON or TOML file from a script for Node. Every other byte of the file stays as it is, also comments,
quotes and line ends. [A TOML file](#a-toml-file) has a part of its own below.

<!-- not run: loads from the internet -->
```sh
npm install @confq/cli
```

You need Node 18 or newer. The program `confq` and the types for TypeScript come with it.

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.27 # the page
    replicas: 3
    ports:
      - 8080:80
  db:
    image: postgres:17
```

```js
const confq = require("@confq/cli"); // or: import * as confq from "@confq/cli"

const doc = confq.open("compose.yml");
const image = doc.get("services.web.image");
doc.set("services.web.image", image.replace("1.27", "1.29"));
doc.save();
```

Only `save` writes the file, and only this line has changed:

<!-- now: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.29 # the page
    replicas: 3
    ports:
      - 8080:80
  db:
    image: postgres:17
```

## More changes

`paths` finds values, and each entry has the `path` to change:

```js
for (const { path, value } of doc.paths("services[*].image")) {
  if (value.startsWith("postgres:")) doc.set(path, "postgres:18");
}
doc.set("services.web.replicas", 4);
doc.set("services.web.ports[+]", "8443:443"); // a new item at the end of the list
doc.set("services[*].restart", "no"); // at every service, also where it is missing
doc.save();
```

<!-- now: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.29 # the page
    replicas: 4
    ports:
      - 8080:80
      - 8443:443
    restart: "no"
  db:
    image: postgres:18
    restart: "no"
```

If a key is in a variable or has a dot, write the path as an array of keys. Nothing in it has a special meaning, and a number is the place
in a list:

```js
const name = "web";
console.log(doc.get(["services", name, "ports", 0]));
```

```text
8080:80
```

`doc.delete("services.db")` would remove a service, with everything below it. No call returns a promise, so you need no `await`.

## If you know the package yaml

The npm package `yaml` keeps the comments too, but it writes the whole file again, so spaces and line breaks can change in other places. It
writes the text `no` without quotes, which programs with YAML 1.1 read as false. The same steps with both:

| yaml | confq |
|---|---|
| `const doc = YAML.parseDocument(text)` | `const doc = new confq.Config(text)`, or `confq.open("compose.yml")` |
| `doc.toJS()` | `doc.get("")` |
| `doc.getIn(["services", name, "image"])` | `doc.get(["services", name, "image"])` |
| `doc.hasIn(["services", "db"])` | `"db" in doc.get("services")` |
| `doc.setIn(["services", "web", "image"], "nginx:1.29")` | `doc.set("services.web.image", "nginx:1.29")` |
| `doc.addIn(["services", "web", "ports"], "8443:443")` | `doc.set("services.web.ports[+]", "8443:443")` |
| `doc.deleteIn(["services", "db"])` | `doc.delete("services.db")` |
| `fs.writeFileSync("compose.yml", doc.toString())` | `doc.save()` |
| `fs.writeFileSync("other.yml", doc.toString())` | `fs.writeFileSync("other.yml", doc.text)` |
| `YAML.parseAllDocuments(text)` | `confq.open("k8s.yml")`, and [`document` names one](#several-documents) |

What `get` gives is a copy. A change in it only counts after `set` or `assign`. A new key comes at the end of its map.
[`confq sort`](commands/confq-sort.md) puts the keys of a map in order.

## What a value becomes

The type decides. A string is always a text in the file. It only gets quotes if YAML would read something else without them:

```js
doc.set("services.db.version", "3.10");
doc.set("services.db.size", 1.5);
doc.set("services.db.debug", false);
doc.set("services.db.command", null);
doc.set("services.db.environment", { LANG: "C", PORT: "5432" });
console.log(doc.source("services.db"));
```

```text
image: postgres:18
restart: "no"
version: "3.10"
size: 1.5
debug: false
command: null
environment:
  LANG: C
  PORT: "5432"
```

With `set`, a list or an object replaces everything that was at the path. A comment inside can go with the old entries, and then
`doc.notes` says so. To change only some keys of a map, use `assign`, which works like `Object.assign`:

```js
const env = doc.get("services.db.environment");
env.PORT = "5433";
env.TZ = "UTC";
doc.assign("services.db.environment", env);
console.log(doc.source("services.db.environment"));
```

```text
LANG: C
PORT: "5433"
TZ: UTC
```

What is the same stays as it is written, with its comments, and new keys go to the end. A key that is not in the object stays too. If one
of the values cannot be written, none is.

A list or an object inside that is different, or has its keys in another order, is replaced as a whole: its comments go, `1.10` becomes
`1.1`, and a date becomes a text. To keep them, name the inner map in the path, as above.

A tag of your own programs, such as `!ENV` in `password: !ENV PASSWORD`, stays in front of the new value, and a note says so. With
`{ parse: true }` in `set`, the new value comes without it.

`undefined`, a `Date`, a `Map` or a function is an error and never left out in silence. So is a whole number above
`Number.MAX_SAFE_INTEGER`, because JavaScript has rounded it already. Write it as a `BigInt`, such as `12345678901234567890n`.

## Read values

`get` gives a string, a number, `true`, `null`, a list or an object. It is a copy, so a change in it does not change the document. If the
path is not there, you get `default`, or without it an error. A key with nothing behind it is there, and gives `null`. `paths` lists the
single values at a path and below it:

```js
console.log(doc.get("services.web.replicas") + 1);
console.log(doc.get("services.web.ports"));
console.log(doc.get("services.web.volumes", { default: [] }));
for (const { line, path, value } of doc.paths("services[*].image")) {
  console.log(line, path, value);
}
```

```text
5
[ '8080:80', '8443:443' ]
[]
3 services.web.image nginx:1.29
10 services.db.image postgres:18
```

A number loses its form: `1.10` in a file is the number `1.1`. `doc.source(path)` gives the value as it is written there, and
`doc.set(other, doc.source(path), { parse: true })` copies it like that. A whole number above `Number.MAX_SAFE_INTEGER` comes as a `BigInt`.

A date is a string, and so are the words `yes` and `no`, [which some programs read as true and false](surprising-values.md). So a `no`
counts as true in an `if`.

## If something is wrong

A mistake in the file or in a path is a `confq.ConfqError`. A file that is no valid YAML gives one in `open`. If there is no file, it is the
usual error of Node, and a wrong argument is a `TypeError` or `RangeError`.

A call that stops changes nothing. The changes before it stay in `doc`, and `save` would write them:

```js
try {
  doc.set("services.web.image", "nginx:1.30");
  doc.set("services.web.replicas", "5");
} catch (error) {
  if (!(error instanceof confq.ConfqError)) throw error;
  console.log(error.message);
  console.log("look at line", error.line, "for", error.code);
}
console.log(doc.get("services.web.image"));
```

```text
compose.yml: services.web.replicas is a number and the new value is a text, so pass a number, or a text with { changeType: true } (line 4)
look at line 4 for other-type
nginx:1.30
```

Here, `5` without quotes was meant. The line counts in `doc.text`, with the changes so far. If you do not catch the error, the script ends
before `save`, and the file stays as it was. If you catch it, open the file again to drop the changes.

`set` and `assign` stop in these cases, because nobody watches a script. The words on the right are their third argument, and only `set` has
`parse`:

| It stops at | If it is right |
|---|---|
| a text in place of a number, true or false | pass a number, such as `Number(text)`, or a text with `{ changeType: true }` |
| a text in place of a date | `{ parse: true }` writes a date, and `{ changeType: true }` a text |
| a single value in place of a whole list or map | `{ changeType: true }` |
| a new key that is most likely a typo, such as `iamge` | `{ create: true }` |
| a new key below one that is missing too, such as `cache.image` | `{ create: true }` adds all of them |

Any other new key is added without a question. `doc.notes` is a list of what you may want to know about the changes, such as a new key, each
with a `message` and a `line`, which is `null` for a new key. If Kubernetes or Compose does not know the new key, or if it looks like a
typing mistake of a key of GitHub, GitLab, Helm or Kustomize, another note says so and
[names the one that was probably meant](changing-values.md#a-new-key-with-a-typing-mistake). Nothing is printed.

If a path leads to nothing, the error is a `confq.MissingError`, which is a `ConfqError` too:

```js
try {
  doc.delete("services.cache");
} catch (error) {
  console.log(error instanceof confq.MissingError, error.message);
}
```

```text
true compose.yml: there is nothing at services.cache: the keys are web, db (line 2)
```

If somebody else has changed the file since `open`, `save` gives a `ConfqError` too and writes nothing. Only the same change does not count
as one: if two scripts read 5 at the same moment and both save 6, both succeed, and one count is lost.

Each problem has a `code`, one word that stays also when a message changes:

| `code` | What is wrong |
|---|---|
| `missing` | the path leads to nothing. The error is always a `confq.MissingError` |
| `not-valid` | the file is no valid YAML or TOML, or no UTF-8 text |
| `wrong-path` | the path is not written correctly, such as `services[web`, or there is no such `document` |
| `several-places` | the path is there more than once, in several documents or because a key is there twice |
| `other-type` | the new value has another type than the old one, see the table above |
| `wrong-value` | the new value cannot be written, such as `null` in TOML |
| `alias` | the value comes from an alias such as `*base`, so change it at the anchor |
| `template` | only a template action such as `{{ .Values.tag }}` knows the value |
| `file-changed` | somebody else has changed or removed the file since `open` |
| `not-written` | the file cannot be written, for example because it is read-only |
| `no-file` | `save` without a file |
| `no-program` | the program `confq` is missing, does not start or has another version |
| `not-possible` | the change would damage something else in the file, or confq cannot do it yet |

## Several documents

If only one document has a path, it is the one. If several have it, each call but `paths` stops and lists them. Choose one with
`document`. It is a number, counted from 1, or `kind` and `metadata.name`:

<!-- file: k8s.yml -->
```yaml
kind: Deployment
metadata:
  name: web
  labels: {app.kubernetes.io/version: "1.9"}
spec:
  replicas: 1
---
kind: Deployment
metadata:
  name: worker
spec:
  replicas: 1
```

```js
const k8s = confq.open("k8s.yml");
k8s.set("spec.replicas", 2, { document: "Deployment/web" });
k8s.set("spec.replicas", 3, { document: 2 });
// however deep, in all documents
for (const entry of k8s.paths("[**].replicas")) {
  console.log(entry.document, entry.value);
}
console.log(k8s.get(["metadata", "labels", "app.kubernetes.io/version"])); // a key with dots
```

```text
Deployment/web 2
Deployment/worker 3
1.9
```

[How to write a path](path-syntax.md) has more, such as `containers[name=web]`. In a path that is one string, a key with dots needs quotes:
`metadata.labels."app.kubernetes.io/version"`.

## A TOML file

If the name ends with `.toml`, the file is read and written as TOML. The calls and the paths stay the same:

<!-- file: pyproject.toml -->
```toml
[project]
name = "shop"
version = "1.4.0"  # the same as in the image
dependencies = ["requests"]
```

```js
const project = confq.open("pyproject.toml");
project.set("project.version", "1.5.0");
project.set("project.dependencies[+]", "rich");
project.set("tool.mypy.strict", true, { create: true });
project.save();
```

<!-- now: pyproject.toml -->
```toml
[project]
name = "shop"
version = "1.5.0"  # the same as in the image
dependencies = ["requests", "rich"]

[tool.mypy]
strict = true
```

TOML has no null, so `null` is an error there. A date is a string here too, and `{ parse: true }` reads a string as TOML. If you give a list
or an object, only what is different changes here, also for a whole table such as `[project]`. The rest keeps its lines and comments, and a
date stays a date.
[The page about TOML](toml.md) has more.

## Good to know

- `new confq.Config(text)` reads YAML or JSON without a file. `doc.text` is the whole text with all changes.
- `{ parse: true }` reads a string as YAML. This is the way to write a date without quotes, `1.0`, or a value with a comment:
  `doc.set("since", "2026-01-02 # new", { parse: true })`.
- JavaScript puts keys such as `80` in front of all other keys of an object, so a whole map can get another order if you read and write it.
- Each call starts the program `confq` and waits for it. That takes a few milliseconds, and in a large file longer. `[*]` changes many values
  in one call. A browser cannot do this.
- In a Markdown file with the ending `.md`, only [the YAML at the top](markdown.md) is read and changed. `doc.text` is the whole page.
- A JSON file stays JSON, also with comments such as in a `tsconfig.json`. A comment goes only with an entry that is deleted or replaced.
- To delete several items of a list, go backwards, because the items behind a deleted one move up:
  `for (const entry of doc.paths("env").reverse()) { ... doc.delete(entry.path); }`.
- [`.env` files](env.md) and [INI files](ini.md) work too. `doc.get` gives every value as a string, and in `doc.paths()` the values of
  `.env` files, and of others that often hold passwords, such as `.npmrc`, are `null`.
- [Terraform files](terraform.md) work too. `doc.get` gives an expression such as `var.size` as the string `"${var.size}"`, and a block always
  in an array, as in the JSON of Terraform. `doc.set` takes the same, and `{ parse: true }` reads a string as HCL.
- No message shows a value from the file, because it could be a password in a log.
- For a bundler such as esbuild, `@confq/cli` has to be external, because the program comes with it.
- The module is new and [can change with every update](stability.md), so name a fixed version in your `package.json`.

The same is there [for Python](python.md).

---

Next: [how to write a path](path-syntax.md)
