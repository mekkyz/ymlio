#!/usr/bin/env python3
"""Writes the schemas that are built into confq into crates/confq/schemas. Needs the internet.

schemas.py            all of them
schemas.py --check    fails if one of the files would change
"""

import json
import pathlib
import sys
import urllib.request

FOLDER = pathlib.Path(__file__).resolve().parent.parent / "crates/confq/schemas"
KUBERNETES = ["v1.31.0", "v1.32.0", "v1.33.0", "v1.34.0", "v1.35.0", "v1.36.0", "v1.37.0", "v1.38.0"]
COMPOSE = (
    "https://raw.githubusercontent.com/compose-spec/compose-spec/2109aa20513b6aa60c40c994b7b1496911734187/schema/compose-spec.json"
)
# what GitHub itself reads these files with: the runner, and the parser behind the editors
RUNNER = "https://raw.githubusercontent.com/actions/runner/55f52e57985ab40b2bce0e5747564787525abaae/src/"
EDITORS = "https://raw.githubusercontent.com/actions/languageservices/8e5973b4c9a14ebd526a44799823ac168dbcd291/workflow-parser/src/"
WORKFLOW = [RUNNER + "Sdk/WorkflowParser/workflow-v1.0.json", EDITORS + "workflow-v1.0.json"]
ACTION = [RUNNER + "Runner.Worker/action_yaml.json", EDITORS + "action-v1.0.json"]
SWAGGER = "https://raw.githubusercontent.com/kubernetes/kubernetes/{}/api/openapi-spec/swagger.json"

# what the text of swagger.json says, but not its type
SPECIAL = {
    "io.k8s.apimachinery.pkg.util.intstr.IntOrString": {"type": ["string", "integer"]},
    "io.k8s.apimachinery.pkg.api.resource.Quantity": {"type": ["string", "number"]},
}
KEPT = ("type", "required", "properties", "additionalProperties", "items", "$ref")


def download(address):
    with urllib.request.urlopen(address, timeout=60) as answer:
        return json.loads(answer.read().decode("utf-8-sig"))


def short(name):
    """`io.k8s.api.apps.v1.Deployment` is `apps.v1.Deployment`."""
    for start in ("io.k8s.api.", "io.k8s.apimachinery.pkg.apis.", "io.k8s.apimachinery.pkg.", "io.k8s."):
        name = name.removeprefix(start)
    return name.replace("apiextensions-apiserver.pkg.apis.", "").replace("kube-aggregator.pkg.apis.", "")


def stripped(schema):
    """Without descriptions and formats, and with the short names."""
    kept = {key: schema[key] for key in KEPT if key in schema}
    if "$ref" in kept:
        return {"$ref": "#/definitions/" + short(kept["$ref"].removeprefix("#/definitions/"))}
    for key in ("items", "additionalProperties"):
        if key in kept:
            kept[key] = stripped(kept[key])
    if "properties" in kept:
        kept["properties"] = {name: stripped(value) for name, value in kept["properties"].items()}
        kept.setdefault("additionalProperties", False)
    return kept


def merged(kind, schemas):
    """Knows a key if one version has it, and requires it only if all versions do."""
    result = dict(schemas[-1])
    properties = {}
    for schema in schemas:
        for name, value in schema.get("properties", {}).items():
            forms = properties.setdefault(name, [])
            if value not in forms:
                forms.append(value)
    if properties:
        result["properties"] = {
            name: forms[0] if len(forms) == 1 else {"anyOf": forms} for name, forms in sorted(properties.items())
        }
        result["additionalProperties"] = False
    required = needed(kind, set.intersection(*(set(schema.get("required", [])) for schema in schemas)))
    result.pop("required", None)
    if required:
        result["required"] = sorted(required)
    return result


def needed(name, required):
    """Without the keys that the API server does not miss: it reads nothing as an empty text, false or an empty list, and ignores a
    status."""
    if name.endswith(("Status", "Condition")) and not name.endswith("MatchCondition"):
        return []
    empty = {
        "CustomResourceDefinitionVersion": ("served", "storage"),
        "HTTPHeader": ("value",),
        "LimitRangeSpec": ("limits",),
        "SleepAction": ("seconds",),
        "Sysctl": ("value",),
    }
    others = ("items",) if name.endswith("List") else empty.get(name.rsplit(".", 1)[-1], ())
    return [key for key in required if key not in others]


def without_words(schema):
    """Without what is only for people. A key can have such a name too."""
    if isinstance(schema, list):
        return [without_words(entry) for entry in schema]
    if not isinstance(schema, dict):
        return schema
    kept = {}
    for key, value in schema.items():
        if key in ("properties", "patternProperties", "definitions", "$defs", "dependencies"):
            kept[key] = {name: without_words(entry) for name, entry in value.items()}
        elif key in ("enum", "const", "required", "$schema"):
            kept[key] = value
        elif key not in ("$comment", "$id", "title", "description", "examples", "default", "deprecated", "tsType"):
            if not key.startswith("x-"):
                kept[key] = without_words(value)
    return kept


def compose():
    return without_unique(without_words(download(COMPOSE)))


def without_unique(schema):
    """Compose takes the last of two equal items before it looks at the schema."""
    if isinstance(schema, dict):
        return {key: without_unique(value) for key, value in schema.items() if key != "uniqueItems"}
    return [without_unique(entry) for entry in schema] if isinstance(schema, list) else schema


# GitHub reads a number, true or nothing as a text
TEXT = {"type": ["string", "number", "boolean", "null"]}
FILLED = {"type": ["string", "number", "boolean"], "minLength": 1}
SIMPLE = {
    "any": {},
    "boolean": {"type": "boolean"},
    "mapping": {"type": "object"},
    "non-empty-string": FILLED,
    "null": {"type": "null"},
    "number": {"type": "number"},
    "scalar": TEXT,
    "sequence": {"type": "array"},
    "string": TEXT,
}


def github(addresses, root):
    """Turns the definitions of GitHub into a JSON Schema that fits if one of them does. GitHub adds keys at any time, and `x-grows`
    makes a note of a key that nobody knows, not a finding."""
    sources = [download(address)["definitions"] for address in addresses]
    names, definitions = [root], {}
    for name in names:
        if name not in definitions:
            forms = [one_form(source, name) for source in sources if name in source]
            forms = [form for index, form in enumerate(forms) if form not in forms[:index]]
            definitions[name] = forms[0] if len(forms) == 1 else united(forms)
            names.extend(references(definitions[name]))
    return {"$ref": f"#/definitions/{root}", "x-grows": True, "definitions": dict(sorted(definitions.items()))}


def workflow():
    """GitHub also runs what its definitions do not have: `cache-mode`, and events with other keys or without a value."""
    schema = github(WORKFLOW, "workflow-root-strict")
    definitions = schema["definitions"]
    for name in ("workflow-root-strict", "job-factory", "workflow-job"):
        definitions[name]["properties"]["cache-mode"] = {"enum": ["read", "write", "write-only", "none"]}
    filters = ["branches", "branches-ignore", "names", "paths", "paths-ignore", "tags", "tags-ignore", "types", "versions", "workflows"]
    events = definitions["on-mapping-strict"]["properties"]
    for name, event in events.items():
        if name in ("schedule", "workflow_call", "workflow_dispatch"):
            continue
        types = [word for part in names_in(definitions, event) for word in part]
        events[name] = {"$ref": "#/definitions/event"}
        if types:
            own = {"properties": {"types": one_or_many({"x-words": sorted(set(types))})}}
            events[name] = {"allOf": [events[name], own]}
    definitions["event"] = {
        "type": ["object", "null"],
        "properties": {key: one_or_many({}) for key in filters},
        "additionalProperties": {},
        "x-other-names": [],
    }
    names = definitions["on-string-strict"]
    definitions["on-string-strict"] = TEXT | {"x-words": names["enum"]}
    return with_needed(schema)


def one_or_many(word):
    return {"anyOf": [TEXT | word, {"type": "array", "items": TEXT | word}]}


def names_in(definitions, schema):
    """The lists of words in a schema and in the ones that it refers to."""
    if isinstance(schema, dict):
        yield from [schema["enum"]] if "enum" in schema else []
        if "$ref" in schema:
            yield from names_in(definitions, definitions[schema["$ref"].removeprefix("#/definitions/")])
        for value in schema.values():
            yield from names_in(definitions, value)
    elif isinstance(schema, list):
        for value in schema:
            yield from names_in(definitions, value)


def with_needed(schema):
    """Without the definitions that nothing leads to."""
    names = [schema["$ref"].removeprefix("#/definitions/")]
    for name in names:
        names.extend(other for other in references(schema["definitions"][name]) if other not in names)
    return schema | {"definitions": {name: schema["definitions"][name] for name in sorted(names)}}


def one_form(source, name):
    definition = source[name]
    if "allowed-values" in definition:
        return {"enum": definition["allowed-values"]}
    if "one-of" in definition:
        return united([reference(source, other) for other in definition["one-of"]])
    if "sequence" in definition:
        return {"type": "array", "items": reference(source, definition["sequence"]["item-type"])}
    if "mapping" in definition:
        mapping = definition["mapping"]
        properties = {
            key: value if isinstance(value, dict) else {"type": value}
            for key, value in mapping.get("properties", {}).items()
        }
        schema = {
            "type": "object",
            "properties": {key: reference(source, value["type"]) for key, value in properties.items()},
            "required": sorted(key for key, value in properties.items() if value.get("required")),
            "additionalProperties": False,
        }
        if "loose-value-type" in mapping:
            schema["additionalProperties"] = reference(source, mapping["loose-value-type"])
        known = source.get(name + "-strict", {}).get("mapping", {}).get("properties", {})
        if schema["additionalProperties"] == {} and properties:
            schema["x-other-names"] = sorted(set(known) - set(properties))
        return {key: value for key, value in schema.items() if value or key == "additionalProperties"}
    if "string" in definition:
        rules = definition["string"]
        if "constant" in rules:
            return {"enum": [rules["constant"]]}
        return FILLED if rules.get("require-non-empty") else TEXT
    (kind,) = definition.keys() & SIMPLE.keys()
    return SIMPLE[kind]


def reference(source, name):
    """Simple values stand where they are used."""
    if name not in source:
        return SIMPLE[name]
    form = one_form(source, name) if not {"mapping", "sequence", "one-of"} & source[name].keys() else {}
    return form or {"$ref": f"#/definitions/{name}"}


def united(forms):
    """One schema for several forms, with all words in one list."""
    parts = [part for form in forms for part in form.get("anyOf", [form])]
    words = [word for part in parts for word in part.get("enum", [])]
    maps = [part for part in parts if "properties" in part]
    lists = [part for part in parts if "items" in part]
    parts = [part for part in parts if part not in maps + lists and "enum" not in part and not (part == FILLED and TEXT in parts)]
    if lists:
        parts.append({"type": "array", "items": united([part["items"] for part in lists])})
    if maps:
        parts.append(one_map(maps))
    if words:
        parts.append({"enum": list(dict.fromkeys(words))})
    parts = [part for index, part in enumerate(parts) if part not in parts[:index]]
    return parts[0] if len(parts) == 1 else {"anyOf": parts}


def one_map(forms):
    """Knows a key if one form has it, and requires it only if all do."""
    if len(forms) == 1:
        return forms[0]
    first = {key: value for key, value in forms[0].items() if key != "required"}
    keys = dict.fromkeys(key for form in forms for key in form["properties"])
    first["properties"] = {
        key: united([form["properties"][key] for form in forms if key in form["properties"]]) for key in keys
    }
    required = set.intersection(*(set(form.get("required", [])) for form in forms))
    names = {name for form in forms for name in form.get("x-other-names", [])} - set(keys)
    others = {"required": sorted(required), "x-other-names": sorted(names)}
    return first | {key: value for key, value in others.items() if value}


def references(schema):
    if isinstance(schema, dict):
        if isinstance(schema.get("$ref"), str):
            yield schema["$ref"].removeprefix("#/definitions/")
        for value in schema.values():
            yield from references(value)
    elif isinstance(schema, list):
        for value in schema:
            yield from references(value)


def kubernetes():
    versions = [download(SWAGGER.format(version))["definitions"] for version in KUBERNETES]
    found, kinds = {}, {}
    for version in versions:
        for name, schema in version.items():
            found.setdefault(short(name), []).append(SPECIAL.get(name) or stripped(schema))
            for kind in schema.get("x-kubernetes-group-version-kind", []):
                # others, such as DeleteOptions, are in no file
                if "metadata" in schema.get("properties", {}) and name.endswith("." + kind["kind"]):
                    group = kind["group"] + "/" if kind["group"] else ""
                    kinds[f"{group}{kind['version']} {kind['kind']}"] = short(name)
    definitions = {name: merged(name, schemas) for name, schemas in found.items()}
    needed, open_names = set(), list(kinds.values())
    while open_names:
        name = open_names.pop()
        if name not in needed:
            needed.add(name)
            open_names.extend(references(definitions[name]))
    first, last = (version.removeprefix("v").removesuffix(".0") for version in (KUBERNETES[0], KUBERNETES[-1]))
    return {
        "title": f"Kubernetes {first} to {last}",
        "kinds": dict(sorted(kinds.items())),
        "definitions": {name: definitions[name] for name in sorted(needed)},
    }


def lines(schema):
    """JSON with each definition on a line of its own, so that a change can be read."""
    tight = lambda value: json.dumps(value, separators=(",", ":"), ensure_ascii=False)
    parts = []
    for key, value in schema.items():
        if key in ("definitions", "$defs", "kinds", "properties"):
            rows = ",\n".join(f"{tight(name)}:{tight(entry)}" for name, entry in value.items())
            parts.append(f"{tight(key)}:{{\n{rows}\n}}")
        else:
            parts.append(f"{tight(key)}:{tight(value)}")
    return "{\n" + ",\n".join(parts) + "\n}\n"


def main():
    is_check = sys.argv[1:] == ["--check"]
    files = {
        "kubernetes.json": kubernetes(),
        "compose.json": compose(),
        "github-workflow.json": workflow(),
        "github-action.json": github(ACTION, "action-root"),
    }
    for name, schema in files.items():
        place, text = FOLDER / name, lines(schema)
        if is_check and place.read_text() != text:
            sys.exit(f"{place} is not what this script writes")
        if not is_check:
            place.parent.mkdir(exist_ok=True)
            place.write_text(text)
            print(f"{place.name}: {len(text)} bytes")


if __name__ == "__main__":
    main()
