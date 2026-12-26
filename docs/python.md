# Change a YAML, JSON or TOML file from Python

`import confq` changes values in a YAML, JSON or TOML file from a Python script. Every other byte of the file stays as it is, also comments,
quotes and line ends. [A TOML file](#a-toml-file) has a part of its own below.

<!-- not run: loads from the internet -->
```sh
pip install confq-cli
```

You need Python 3.8 or newer. The program `confq` comes with it.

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

```python
import confq

doc = confq.open("compose.yml")
image = doc.get("services.web.image")
doc.set("services.web.image", image.replace("1.27", "1.29"))
doc.save()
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

`paths` finds values, and `entry.path` is the place to change:

```python
for entry in doc.paths("services[*].image"):
    if entry.value.startswith("postgres:"):
        doc.set(entry.path, "postgres:18")

doc.set("services.web.replicas", 4)
doc.set("services.web.ports[+]", "8443:443")  # a new item at the end of the list
doc.set("services[*].restart", "no")  # at every service, also where it is missing
doc.save()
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

If a key is in a variable or has a dot, write the path as a list of keys. Nothing in it has a special meaning, and a number is the place in
a list:

```python
name = "web"
print(doc.get(["services", name, "ports", 0]))
```

```text
8080:80
```

`doc.delete("services.db")` would remove a service, with everything below it. Only `get`, `source` and `paths` return something.

## If you know ruamel.yaml

ruamel.yaml keeps the comments too, but it writes the whole file again. In the file above, it moves the items of `ports` and writes the text
`no` without quotes, which programs with YAML 1.1 read as false. The same steps with both:

| ruamel.yaml | confq |
|---|---|
| `data = yaml.load(file)` | `doc = confq.open("compose.yml")` |
| `data = yaml.load(text)` | `doc = confq.Config(text)` |
| `data["services"]["web"]["image"]` | `doc.get("services.web.image")` |
| `data["services"][name]` | `doc.get(["services", name])` |
| `data.get("volumes", {})` | `doc.get("volumes", {})` |
| `if "db" in data["services"]:` | `if "db" in doc.get("services"):` |
| `for name, service in data["services"].items():` | `for name, service in doc.get("services").items():` |
| `data["services"]["web"]["image"] = "nginx:1.29"` | `doc.set("services.web.image", "nginx:1.29")` |
| `data["services"]["web"]["ports"].append("8443:443")` | `doc.set("services.web.ports[+]", "8443:443")` |
| `data["services"]["web"].update(replicas=4, tty=True)` | `doc.update("services.web", {"replicas": 4, "tty": True})` |
| `del data["services"]["db"]` | `doc.delete("services.db")` |
| `yaml.dump(data, file)` | `doc.save()` |
| `yaml.dump(data, other_file)` | `pathlib.Path("other.yml").write_bytes(doc.text.encode())` |
| `yaml.load_all(file)` | `doc = confq.open("k8s.yml")`, and [`document=` names one](#several-documents) |

What `get` gives is a copy. `doc.get("")` is the whole file as a dict, but a change in it only counts after `set` or `update`. A new
key comes at the end of its map. [`confq sort`](commands/confq-sort.md) puts the keys of a map in order.

## What a value becomes

The type decides. A `str` is always a text in the file. It only gets quotes if YAML would read something else without them:

```python
doc.set("services.db.version", "3.10")
doc.set("services.db.size", 1.5)
doc.set("services.db.debug", False)
doc.set("services.db.command", None)
doc.set("services.db.environment", {"LANG": "C", "PORT": "5432"})
print(doc.source("services.db"))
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

With `set`, a list or a dict replaces everything that was at the path. A comment inside can go with the old entries, and then
`doc.notes` says so. To change only some keys of a map, use `update`, which works as in a dict:

```python
env = doc.get("services.db.environment")
env["PORT"] = "5433"
env["TZ"] = "UTC"
doc.update("services.db.environment", env)
print(doc.source("services.db.environment"))
```

```text
LANG: C
PORT: "5433"
TZ: UTC
```

What is the same stays as it is written, with its comments, and new keys go to the end. A key that is not in the dict stays too. If one of
the values cannot be written, none is.

A list or a dict inside that is different, or has its keys in another order, is replaced as a whole: its comments go, `1.10` becomes `1.1`,
and a date becomes a text. To keep them, name the inner map in the path, as above.

A tag of your own programs, such as `!ENV` in `password: !ENV PASSWORD`, stays in front of the new value, and a note says so. With
`parse=True` in `set`, the new value comes without it.

## Read values

`get` gives a normal value of Python: a `str`, a number, `True`, `None`, a list or a dict. It is a copy, so a change in it does not change
the document. If the path is not there, you get the second argument, or without it an error. A key with nothing behind it is there, and
gives `None`. `paths` lists the single values at a path and below it:

```python
print(doc.get("services.web.replicas") + 1)
print(doc.get("services.web.ports"))
print(doc.get("services.web.volumes", []))
for entry in doc.paths("services[*].image"):
    print(entry.line, entry.path, entry.value)
```

```text
5
['8080:80', '8443:443']
[]
3 services.web.image nginx:1.29
10 services.db.image postgres:18
```

A number loses its form: `1.10` in a file is the number `1.1`. `doc.source(path)` gives the value as it is written there, and
`doc.set(other, doc.source(path), parse=True)` copies it like that.

A date is a `str`, and so are the words `yes` and `no`, [which some programs read as true and false](surprising-values.md). So a `no` counts
as true in an `if`.

## If something is wrong

A mistake in the file or in a path is a `confq.ConfqError`. A file that is no valid YAML gives one in `open`. If there is no file, it is the
usual `FileNotFoundError`, and a wrong argument is a `TypeError` or `ValueError`.

A call that stops changes nothing. The changes before it stay in `doc`, and `save` would write them:

```python
try:
    doc.set("services.web.image", "nginx:1.30")
    doc.set("services.web.replicas", "5")
except confq.ConfqError as error:
    print(error)
    print("look at line", error.line, "for", error.code)
print(doc.get("services.web.image"))
```

```text
compose.yml: services.web.replicas is a number and the new value is a text, so pass a number, or a text with change_type=True (line 4)
look at line 4 for other-type
nginx:1.30
```

Here, `5` without quotes was meant. The line counts in `doc.text`, with the changes so far. If you do not catch the error, the script ends
before `save`, and the file stays as it was. If you catch it, open the file again to drop the changes.

`set` and `update` stop in these cases, because nobody watches a script. The words on the right are their arguments, and only `set` has
`parse`:

| It stops at | If it is right |
|---|---|
| a text in place of a number, true or false | pass a number, such as `int(text)`, or a text with `change_type=True` |
| a text in place of a date | `parse=True` writes a date, and `change_type=True` a text |
| a single value in place of a whole list or map | `change_type=True` |
| a new key that is most likely a typo, such as `iamge` | `create=True` |
| a new key below one that is missing too, such as `cache.image` | `create=True` adds all of them |

Any other new key is added without a question. `doc.notes` is a list of what you may want to know about the changes, such as a new key, each
with a `message` and a `line`, which is `None` for a new key. If Kubernetes or Compose does not know the new key, or if it looks like a
typing mistake of a key of GitHub, GitLab, Helm or Kustomize, another note says so and
[names the one that was probably meant](changing-values.md#a-new-key-with-a-typing-mistake). Nothing is printed.

If a path leads to nothing, the error is a `confq.MissingError`, which is a `ConfqError` too:

```python
try:
    doc.delete("services.cache")
except confq.MissingError as error:
    print(error)
```

```text
compose.yml: there is nothing at services.cache: the keys are web, db (line 2)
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
| `wrong-value` | the new value cannot be written, such as `None` in TOML |
| `alias` | the value comes from an alias such as `*base`, so change it at the anchor |
| `template` | only a template action such as `{{ .Values.tag }}` knows the value |
| `file-changed` | somebody else has changed or removed the file since `open` |
| `not-written` | the file cannot be written, for example because it is read-only |
| `no-file` | `save` without a file |
| `no-program` | the program `confq` is missing, does not start or has another version |
| `not-possible` | the change would damage something else in the file, or confq cannot do it yet |

## Several documents

If only one document has a path, it is the one. If several have it, each call but `paths` stops and lists them. Choose one with
`document=`. It is a number, counted from 1, or `kind` and `metadata.name`:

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

```python
doc = confq.open("k8s.yml")
doc.set("spec.replicas", 2, document="Deployment/web")
doc.set("spec.replicas", 3, document=2)
for entry in doc.paths("[**].replicas"):  # however deep, in all documents
    print(entry.document, entry.value)
print(doc.get(["metadata", "labels", "app.kubernetes.io/version"]))  # a key with dots
```

```text
Deployment/web 2
Deployment/worker 3
1.9
```

[How to write a path](path-syntax.md) has more, such as `containers[name=web]`. In a path that is one text, a key with dots needs quotes:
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

```python
doc = confq.open("pyproject.toml")
doc.set("project.version", "1.5.0")
doc.set("project.dependencies[+]", "rich")
doc.set("tool.mypy.strict", True, create=True)
doc.save()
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

TOML has no null, so `None` is an error there. A date is a `str` here too, and `parse=True` reads a `str` as TOML. If you give a list or a
dict, only what is different changes here, also for a whole table such as `[project]`. The rest keeps its lines and comments, and a date
stays a date.
[The page about TOML](toml.md) has more.

## Good to know

- `confq.Config(text)` reads YAML or JSON without a file. `doc.text` is the whole text with all changes.
- `parse=True` reads a `str` as YAML. This is the way to write a date without quotes, or a value with a comment:
  `doc.set("since", "2026-01-02 # new", parse=True)`.
- Each call starts the program `confq`. That takes a few milliseconds, and in a large file longer. `[*]` changes many values in one call.
- In a Markdown file with the ending `.md`, only [the YAML at the top](markdown.md) is read and changed. `doc.text` is the whole page.
- A JSON file stays JSON, also with comments such as in a `tsconfig.json`. A comment goes only with an entry that is deleted or replaced.
- To delete several items of a list, go backwards, because the items behind a deleted one move up:
  `for entry in reversed(doc.paths("env")): ... doc.delete(entry.path)`.
- [`.env` files](env.md) and [INI files](ini.md) work too. `doc.get` gives every value as a `str`, and in `doc.paths()` the values of `.env`
  files, and of others that often hold passwords, such as `.npmrc`, are `None`.
- [Terraform files](terraform.md) work too. `doc.get` gives an expression such as `var.size` as the `str` `"${var.size}"`, and a block always
  in a list, as in the JSON of Terraform. `doc.set` takes the same, and `parse=True` reads a `str` as HCL.
- No message shows a value from the file, because it could be a password in a log.
- The module is new and [can change with every update](stability.md), so name a fixed version in your requirements.

The same is there [for JavaScript](javascript.md).

---

Next: [how to write a path](path-syntax.md)
