# Change a YAML file from Python

`import ymlio` changes values in a YAML file from a Python script. Every other byte of the file stays as it is, also comments, quotes and
line ends.

<!-- not run: loads from the internet -->
```sh
pip install ymlio
```

You need Python 3.8 or newer. The program `ymlio` comes with it.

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
import ymlio

doc = ymlio.open("compose.yml")
doc.set("services.web.image", "nginx:1.29")
doc.set("services.web.replicas", 4)
doc.set("services.web.ports[+]", "8443:443")  # a new item at the end of the list
doc.set("services[*].restart", "no")  # at every service, also where it is missing
doc.save()
```

Only `save` writes the file. Now it is:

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
    image: postgres:17
    restart: "no"
```

`doc.delete("services.db")` would remove a service, with everything below it. `set`, `delete` and `save` return nothing. To write another
file, write `doc.text` there.

## If you know ruamel.yaml

ruamel.yaml keeps the comments too, but it writes the whole file again. In the file above, it moves the items of `ports` and writes the text
`no` without quotes, which programs with YAML 1.1 read as false. The same steps with both:

| ruamel.yaml | ymlio |
|---|---|
| `data = yaml.load(file)` | `doc = ymlio.open("compose.yml")` |
| `data["services"]["web"]["image"]` | `doc.get("services.web.image")` |
| `data["services"]["web"]["image"] = "nginx:1.29"` | `doc.set("services.web.image", "nginx:1.29")` |
| `data["services"]["web"]["ports"].append("8443:443")` | `doc.set("services.web.ports[+]", "8443:443")` |
| `del data["services"]["db"]` | `doc.delete("services.db")` |
| `yaml.dump(data, file)` | `doc.save()` |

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
image: postgres:17
restart: "no"
version: "3.10"
size: 1.5
debug: false
command: null
environment:
  LANG: C
  PORT: "5432"
```

A list or a dict replaces everything that was at the path. A comment inside can go with the old entries, and `doc.notes` names its line. So
do not read a whole map, change it and write it back. Name the one entry: `services.db.environment.PORT`.

## Read values

`get` gives a normal value of Python: a `str`, a number, `True`, `None`, a list or a dict. It is a copy, so only `set` changes the document.
If the path is not there, you get the second argument, or without it an error. A key with nothing behind it is there, and gives `None`.
`paths` lists the single values at a path and below it:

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
10 services.db.image postgres:17
```

A number loses its form: `1.10` in a file is the number `1.1`. `doc.source(path)` gives the value as it is written there, and
`doc.set(other, doc.source(path), yaml=True)` copies it like that.

A date is a `str`, and so are the words `yes` and `no`, [which some programs read as true and false](surprising-values.md). So a `no` counts
as true in an `if`.

## If something is wrong

A mistake in the file or in a path is a `ymlio.Problem`. A file that is no valid YAML gives one in `open`. If there is no file, it is the
usual `FileNotFoundError`, and a wrong argument is a `TypeError` or `ValueError`.

A call that stops changes nothing. The changes before it stay in `doc`, and `save` would write them:

```python
try:
    doc.set("services.web.image", "nginx:1.30")
    doc.set("services.web.replicas", "5")
except ymlio.Problem as problem:
    print(problem)
    print("look at line", problem.line, "for", problem.code)
print(doc.get("services.web.image"))
```

```text
compose.yml: services.web.replicas is a number and the new value is a text, so pass a number, or a text with replace=True (line 4)
look at line 4 for other-type
nginx:1.30
```

Here, `5` without quotes was meant. The line counts in `doc.text`, with the changes so far. If you do not catch the error, the script ends
before `save`, and the file stays as it was. If you catch it, open the file again to drop the changes.

`set` stops in these cases, because nobody watches a script. The words on the right are arguments of `set`:

| It stops at | If it is right |
|---|---|
| a text in place of a number, true or false | pass a number, such as `int(text)`, or a text with `replace=True` |
| a text in place of a date | `yaml=True` writes a date, and `replace=True` a text |
| a single value in place of a whole list or map | `replace=True` |
| a new key that is most likely a typo, such as `iamge` | `create=True` |
| a new key below one that is missing too, such as `cache.image` | `create=True` adds all of them |

Any other new key is added without a question. `doc.notes` is a list of what you may want to know about the changes, such as a new key, each
with a `message` and a `line`. Nothing is printed.

If a path leads to nothing, the error is a `ymlio.Missing`, which is a `Problem` too:

```python
try:
    doc.delete("services.cache")
except ymlio.Missing as missing:
    print(missing)
```

```text
compose.yml: there is nothing at services.cache: the keys are web, db (line 2)
```

If somebody else has changed the file since `open`, `save` gives a `Problem` too and writes nothing.

Each problem has a `code`, one word that stays also when a message changes:

| `code` | What is wrong |
|---|---|
| `missing` | the path leads to nothing. The error is always a `ymlio.Missing` |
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
| `no-program` | the program `ymlio` is missing, does not start or has another version |
| `not-possible` | the change would damage something else in the file, or ymlio cannot do it yet |

## Several documents, and a key with a dot

If only one document has a path, it is the one. If several have it, `get`, `set` and `delete` stop and list them. Choose one with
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
doc = ymlio.open("k8s.yml")
doc.set("spec.replicas", 2, document="Deployment/web")
doc.set("spec.replicas", 3, document=2)
for entry in doc.paths("[**].replicas"):  # however deep, in all documents
    print(entry.document, entry.value)
label = "app.kubernetes.io/version"
print(doc.get(f'metadata.labels."{label}"'))  # a key with dots needs quotes
```

```text
Deployment/web 2
Deployment/worker 3
1.9
```

[How to write a path](path-syntax.md) has more, such as `containers[name=web]`.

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
doc = ymlio.open("pyproject.toml")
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

TOML has no null, so `None` is an error there. A whole table such as `[project]` cannot be replaced, only the values in it. A date is a `str`
here too, and `yaml=True` reads a `str` as TOML. [The page about TOML](toml.md) has more.

## Good to know

- `ymlio.Yaml(text)` is a YAML document without a file. `doc.text` is the whole text with all changes.
- `yaml=True` reads a `str` as YAML. This is the way to write a date without quotes, or a value with a comment:
  `doc.set("since", "2026-01-02 # new", yaml=True)`.
- Each call starts the program `ymlio`. That takes a few milliseconds, and in a large file longer. `[*]` changes many values in one call.
- A JSON file stays JSON, also with comments such as in a `tsconfig.json`. A comment goes only with the entry that is deleted.
- To delete several items of a list, go backwards, because the items behind a deleted one move up:
  `for entry in reversed(doc.paths("env")): ... doc.delete(entry.path)`.
- [`.env` files](env.md) and [INI files](ini.md) work too. `doc.get` gives every value as a `str`, and in `doc.paths()` the values are `None`.
- No message shows a value from the file, because it could be a password in a log.
- The module is new and [can change with every update](stability.md), so name a fixed version in your requirements.

The same is there [for JavaScript](javascript.md).

---

Next: [how to write a path](path-syntax.md)
