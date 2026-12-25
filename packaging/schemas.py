#!/usr/bin/env python3
"""Writes the schemas that are built into confq into crates/confq/schemas, and beside each what an editor says about its keys. Needs
the internet.

schemas.py            all of them
schemas.py --check    fails if one of the files would change
"""

import functools
import json
import pathlib
import re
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
RUNNERS = EDITORS.replace("workflow-parser/src/", "languageservice/src/value-providers/default.ts")
# commits of December 2026
GITLAB = (
    "https://gitlab.com/gitlab-org/gitlab-foss/-/raw/961fc44a21062e613d70d4828894cba8bb728275/app/assets/javascripts/editor/schema/ci.json"
)
STORE = "https://raw.githubusercontent.com/SchemaStore/schemastore/c45ff7293dc43ced7cd03d4a5b4144c37ae312a4/src/schemas/json/"
# the types of its own code, because its documentation leaves keys out
KUSTOMIZE = "https://raw.githubusercontent.com/kubernetes-sigs/kustomize/api/v0.21.3/"
KUSTOMIZE_FILES = """configmapargs fieldspec generatorargs generatoroptions helmchartargs image kustomization kvpairsources labels
objectmeta patch patchargs patchstrategicmerge replacement replacementfield replica secretargs selector sortoptions typemeta var"""
SWAGGER = "https://raw.githubusercontent.com/kubernetes/kubernetes/{}/api/openapi-spec/swagger.json"
# only the code has the words that a value can be
CODE = "https://raw.githubusercontent.com/kubernetes/kubernetes/{}/pkg/generated/openapi/zz_generated.openapi.go"

# what the text of swagger.json says, but not its type
SPECIAL = {
    "io.k8s.apimachinery.pkg.util.intstr.IntOrString": {"type": ["string", "integer"]},
    "io.k8s.apimachinery.pkg.api.resource.Quantity": {"type": ["string", "number"]},
}
# what only confq reads
OWN = ("x-for-go", "x-grows", "x-null-is-nothing", "x-other-names", "x-words")
KEPT = ("type", "required", "properties", "additionalProperties", "items", "$ref")


@functools.cache
def read(address):
    with urllib.request.urlopen(address, timeout=60) as answer:
        return answer.read().decode("utf-8-sig")


def download(address):
    return json.loads(read(address))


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
        elif key not in ("$comment", "$id", "title", "description", "markdownDescription", "examples", "default", "deprecated", "tsType"):
            if not key.startswith("x-") or key in OWN:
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
        own = {key: {} for key in sorted(set(keys_in(definitions, event)))}
        if types:
            own["types"] = one_or_many({"x-words": sorted(set(types))})
        events[name] = {"$ref": "#/definitions/event"}
        if own:
            events[name] = {"allOf": [events[name], {"properties": own}]}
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


def keys_in(definitions, schema):
    """The keys of a map in one of its forms."""
    yield from schema.get("properties", {})
    if "$ref" in schema:
        yield from keys_in(definitions, definitions[schema["$ref"].removeprefix("#/definitions/")])
    for form in schema.get("anyOf", []):
        yield from keys_in(definitions, form)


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


# the programs are not as strict, or a variable can stand there
LIMITS = ("dependencies", "format", "maximum", "maxItems", "maxLength", "minimum", "minItems", "minLength", "minProperties", "pattern")
LIMITS += ("else", "if", "not", "then", "uniqueItems")
NAMED = ("definitions", "patternProperties", "properties")


def without_limits(schema):
    """Only the keys, the types and the words. Several forms can fit then, so `oneOf` is `anyOf`."""
    if isinstance(schema, list):
        return [without_limits(entry) for entry in schema]
    if not isinstance(schema, dict):
        return schema
    kept = {}
    for key, value in schema.items():
        if key in NAMED:
            kept[key] = {name: without_limits(entry) for name, entry in value.items()}
        elif key in ("enum", "const", "required"):
            kept[key] = value
        elif key not in LIMITS:
            kept["anyOf" if key == "oneOf" else key] = without_limits(value)
    if ".*" in kept.get("patternProperties", {}):
        kept["additionalProperties"] = kept.pop("patternProperties")[".*"]
    return kept


def parts(schema):
    """A schema and all that are in it."""
    if isinstance(schema, list):
        for entry in schema:
            yield from parts(entry)
    elif isinstance(schema, dict):
        yield schema
        for key, value in schema.items():
            yield from parts(list(value.values()) if key in NAMED else value if key not in ("enum", "required") else [])


def gitlab_with_words():
    """GitLab takes a key without a value as if it was not there, and `extends` can bring what is missing in a job."""
    schema = without_limits(download(GITLAB))
    definitions = schema["definitions"]
    job = definitions["job_template"]
    del job["anyOf"]
    # a tag, not a key
    for part in [*parts(schema)]:
        part.get("properties", {}).pop("!reference", None)
    in_lists = [part["items"] for part in parts(schema) if isinstance(part.get("items"), dict)]
    kept = [id(part) for part in parts(in_lists + [definitions["include_item"], definitions["spec_include_item"]])]
    for part in parts(schema):
        if id(part) not in kept:
            part.pop("required", None)
    words = [form["const"] for form in definitions["retry_errors"]["anyOf"]]
    definitions["retry_errors"] = {"type": "string", "x-words": words}
    # a list in a list is one list
    for part in list(parts(schema)):
        items = part.get("items", {})
        forms = [form for form in items.get("anyOf", [dict(items)]) if form.get("type") != "array"]
        if items and items.get("type") != "string" and "enum" not in items:
            rest = items if "anyOf" in items else {}
            part["items"] = rest | {"anyOf": [*forms, {"type": "array"}]}
    # another key with a dot can have anything
    is_job = [{"required": [key]} for key in ("extends", "script")]
    hidden = {"if": {"type": "object", "anyOf": is_job}, "then": {"$ref": "#/definitions/job_template"}}
    return with_needed_in(schema | {"x-grows": True, "x-null-is-nothing": True, "patternProperties": {"^[.]": hidden}})


def target_of(definitions, address):
    """What a `$ref` leads to. It can be a part of a definition."""
    steps = address.removeprefix("#/definitions/").split("/")
    return functools.reduce(lambda place, step: place[step], steps, definitions)


def with_needed_in(schema):
    """Without the definitions that nothing leads to, if the schema is more than a `$ref`."""
    needed_by = lambda part: dict.fromkeys(name.split("/")[0] for name in references(part))
    names = list(needed_by({key: value for key, value in schema.items() if key != "definitions"}))
    for name in names:
        names.extend(other for other in needed_by(schema["definitions"][name]) if other not in names)
    return schema | {"definitions": {name: schema["definitions"][name] for name in sorted(names)}}


def chart_with_words():
    """Helm reads a number as a text, only `helm lint` refuses it for the two versions. The schema does not know three old keys."""
    schema = without_limits(download(STORE + "chart.json"))
    keys = schema["properties"]
    keys["annotations"] = {"type": "object", "description": keys["annotations"].get("description", ""), "additionalProperties": TEXT}
    # Helm takes such a chart for one of Helm 2
    schema["required"].remove("apiVersion")
    del keys["maintainers"]["items"]["required"]
    dependency = keys["dependencies"]["items"]["properties"]
    dependency["repository"].pop("anyOf")
    dependency["enabled"] = {"type": "boolean", "deprecated": True}
    keys |= {name: {"type": "string", "deprecated": True} for name in ("engine", "tillerVersion")}
    for part in list(parts(schema)):
        if part.get("type") == "string" and "enum" not in part and part not in (keys["version"], keys["appVersion"]):
            part["type"] = ["string", "number", "boolean"]
    return schema | {"x-grows": True, "x-null-is-nothing": True}


def dependabot_with_words():
    """GitHub no longer has `reviewers`, and adds package managers at any time."""
    schema = without_limits(download(STORE + "dependabot-2.0.json"))
    del schema["allOf"]
    definitions = schema["definitions"]
    update = definitions["update"]
    ways = [[{"required": [key]} for key in keys] for keys in (("schedule", "multi-ecosystem-group"), ("directory", "directories"))]
    update["allOf"] = [{"anyOf": way} for way in ways]
    update["properties"]["reviewers"] = {"type": "array", "deprecated": True}
    kinds = definitions["package-ecosystem-values"]["enum"]
    update["properties"]["package-ecosystem"] = update["properties"]["package-ecosystem"] | {"type": "string", "x-words": kinds}
    del update["properties"]["package-ecosystem"]["anyOf"]
    zones = definitions["timezone"]
    zones["x-words"] = zones.pop("enum")
    for part in parts(schema):
        if "allOf" in part and not any(part["allOf"]):
            del part["allOf"]
    return with_needed_in(schema | {"x-grows": True})


def types_of_go(addresses):
    """The structs of Go files, each with its keys and the schemas for them, and the structs that are a part of it."""
    structs, name, comment = {}, None, []
    for line in "\n".join(read(address) for address in addresses).splitlines():
        if start := re.match(r"type (\w+) (\w+)", line):
            name, comment = start[1], []
            structs[name] = {"parts": [], "keys": {}, "kind": start[2]}
        elif note := re.match(r"\t// ?(.*)", line):
            comment.append(note[1])
        elif part := re.match(r'\t(?:\w+\.)?(\w+)\s+`json:",inline', line):
            structs[name]["parts"].append(part[1])
        elif field := re.match(r'\t\w+\s+(\S+)\s+`json:"([^",]+)', line):
            text = "\n".join(comment)
            about = {"deprecated": True} if "Deprecated" in text or text.startswith("Older") else {}
            if not text.startswith(("MetaData is a pointer", "TODO")):
                about["description"] = text
            structs[name]["keys"][field[2]] = schema_of_go(field[1]) | about
            comment = []
        else:
            comment = []
    return structs


def schema_of_go(kind):
    kind = kind.removeprefix("*")
    if kind.startswith("[]"):
        return {"type": "array", "items": schema_of_go(kind[2:])}
    if kind.startswith("map["):
        values = kind.split("]", 1)[1]
        return {"type": "object"} if values == "interface{}" else {"type": "object", "additionalProperties": schema_of_go(values)}
    simple = {"string": "string", "bool": "boolean", "int": "integer", "int64": "integer"}
    return {"type": simple[kind]} if kind in simple else {"$ref": "#/definitions/" + kind}


def kustomize_with_words():
    """Kustomize reads JSON as Go does: capital letters do not matter in a key, and null and an empty text are nothing. But a number is no text."""
    places = [f"api/types/{name}.go" for name in KUSTOMIZE_FILES.split()] + ["kyaml/resid/gvk.go", "kyaml/resid/resid.go"]
    structs = types_of_go([KUSTOMIZE + place for place in places])

    def keys(name):
        inner = {key: value for part in structs[name]["parts"] for key, value in keys(part).items()}
        return inner | structs[name]["keys"]

    definitions = {
        name: {"type": "object", "properties": keys(name), "additionalProperties": False}
        if struct["kind"] == "struct"
        else {"type": struct["kind"]}
        for name, struct in structs.items()
    }
    root = definitions["Kustomization"]["properties"]
    root["kind"]["enum"] = ["Kustomization", "Component"]
    version = lambda name: {"properties": {"apiVersion": {"enum": ["kustomize.config.k8s.io/" + name]}}}
    is_component = {"properties": {"kind": {"enum": ["Component"]}}, "required": ["kind"]}
    definitions["Kustomization"] |= {"if": is_component, "then": version("v1alpha1"), "else": version("v1beta1")}
    root["buildMetadata"]["items"]["x-words"] = ["originAnnotations", "transformerAnnotations", "managedByLabel"]
    definitions["SortOrder"]["enum"] = ["legacy", "fifo"]
    for name in ("HelmChart", "HelmChartArgs"):
        definitions[name]["properties"]["valuesMerge"]["enum"] = ["merge", "override", "replace"]
    for name in ("ConfigMapArgs", "SecretArgs"):
        definitions[name]["properties"]["behavior"] |= {"x-words": ["create", "replace", "merge"]}
    schema = {"$ref": "#/definitions/Kustomization", "definitions": definitions}
    return with_needed_in(schema | {"x-for-go": True, "x-grows": True, "x-null-is-nothing": True})


def words_in(schema):
    """The words that stand in the schema itself."""
    found = {}

    def look(part, place):
        if isinstance(part, list):
            for index, entry in enumerate(part):
                look(entry, f"{place}/{index}")
        elif isinstance(part, dict):
            for key, value in part.items():
                if key in NAMED:
                    if key == "properties":
                        found[place] = {name: described(entry) for name, entry in value.items()}
                    for name, entry in value.items():
                        look(entry, f"{place}/{key}/{name}")
                elif key not in ("enum", "required", "x-words"):
                    look(value, f"{place}/{key}")

    def described(value):
        target = target_of(schema["definitions"], value["$ref"]) if "$ref" in value else {}
        texts = [entry[key] for entry in (value, target) for key in ("markdownDescription", "description") if entry.get(key)]
        text = re.sub(r"\s*\[Learn [Mm]ore\]\([^)]*\)\.?", "", texts[0]) if texts else ""
        return shortened(text) if text else "", [], not value.get("deprecated")

    look(schema, "")
    return found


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


# Compose names the words of these keys only in quotes in its texts
WITH_WORDS = ("condition", "endpoint_mode", "failure_action", "mode", "network", "network_mode", "propagation", "pull_policy", "restart")
LONGEST = 300


def shortened(text):
    """The first two sentences, without lists and links."""
    text = re.split(r"\n\s*[*-] |\n\s*\n", text.strip())[0]
    text = re.sub(r"\[([^\]]+)\]\([^)]+\)", r"\1", " ".join(text.split()))
    sentences = re.split(r"(?<=[.!?])(?<!e\.g\.)(?<!i\.e\.)\s+(?=[A-Z`\"'])", text)
    sentences = [one for one in sentences if "http" not in one or one == sentences[0]][:2]
    text = " ".join(sentences)
    if len(text) > LONGEST:
        text = sentences[0]
    return text if len(text) <= LONGEST else text[:LONGEST].rsplit(" ", 1)[0] + " ..."


def words_of_kubernetes(schema):
    """The newest version that knows a key describes it. A key that is gone since then is not offered."""
    found = {}
    for version in KUBERNETES:
        for name, definition in download(SWAGGER.format(version))["definitions"].items():
            if short(name) in schema["definitions"]:
                keys = found.setdefault("/definitions/" + short(name), {})
                keys.update({key: (*about[:2], False) for key, about in keys.items()})
                for key, value in definition.get("properties", {}).items():
                    # they mean the same in every object
                    if key not in ("apiVersion", "kind") and value.get("description"):
                        keys[key] = (shortened(value["description"]), [], True)
    place = key = None
    for line in read(CODE.format(KUBERNETES[-1])).splitlines():
        if start := re.match(r"func schema_(?:k8sio_api|pkg_apis|k8sio_apimachinery_pkg_apis)_(\w+)\(", line):
            place = "/definitions/" + start[1].replace("_", ".")
        elif start := re.match(r'\t{5}"([^"]+)": \{$', line):
            key = start[1]
        elif words := re.match(r"\t+Enum: +\[\]interface\{\}\{(.*)\},$", line):
            words = [word for word in re.findall(r'"([^"]*)"', words[1]) if word]
            if key in found.get(place, {}):
                found[place][key] = (found[place][key][0], words, found[place][key][2])
    return found


def words_of_compose(_):
    source, found = download(COMPOSE), {}

    def look(schema, place):
        if isinstance(schema, list):
            for index, entry in enumerate(schema):
                look(entry, f"{place}/{index}")
        elif isinstance(schema, dict):
            if isinstance(schema.get("properties"), dict):
                found[place] = {key: described(key, value) for key, value in schema["properties"].items()}
            for key, value in schema.items():
                look(value, f"{place}/{key}")

    def described(key, value):
        target = source["$defs"].get(value.get("$ref", "").removeprefix("#/$defs/"), {})
        text = value.get("description") or target.get("description", "")
        words = re.findall(r"'([a-z_-]+)'", text) if key in WITH_WORDS and "enum" not in value else []
        return shortened(text), words, True

    look(source, "")
    return found


def words_of_github(addresses, schema):
    """A key is only offered if both programs of GitHub know it, because one of them also has what is only an experiment."""
    sources = [download(address)["definitions"] for address in reversed(addresses)]
    labels = re.findall(r'^  "([\w.-]+)",?$', read(RUNNERS), re.MULTILINE)
    labels = sorted((label for label in labels if label != "codespaces-prebuild"), key=lambda label: not label.endswith("-latest"))
    found = {}

    def texts(source, name):
        """The text for each key in a definition and in its forms."""
        definition, known = source.get(name, {}), {}
        for key, value in definition.get("mapping", {}).get("properties", {}).items():
            value = value if isinstance(value, dict) else {"type": value}
            known[key] = value.get("description") or source.get(value["type"], {}).get("description", "")
        inner = definition.get("sequence", {}).get("item-type")
        for other in definition.get("one-of", []) + ([inner] if inner else []):
            known = texts(source, other) | known
        return known

    def look(part, place, name):
        if isinstance(part, list):
            for index, entry in enumerate(part):
                look(entry, f"{place}/{index}", name)
        elif isinstance(part, dict):
            known = [texts(source, name) for source in sources]
            for key in part["properties"] if isinstance(part.get("properties"), dict) else []:
                text = next((one[key] for one in known if one.get(key)), "")
                is_runner = key == "runs-on" or name == "runs-on-mapping" and key == "labels"
                is_offered = all(key in one for one in known)
                found.setdefault(place, {})[key] = (shortened(text), labels if is_runner else [], is_offered)
            for key, value in part.items():
                look(value, f"{place}/{key}", name)

    for name, definition in schema["definitions"].items():
        look(definition, f"/definitions/{name}", name)
    # the keys of an event are only the ones that are for it
    events = sources[0].get("on-mapping-strict", {}).get("mapping", {}).get("properties", {})
    for name, event in events.items():
        place = f"/definitions/on-mapping-strict/properties/{name}"
        look(schema["definitions"]["on-mapping-strict"]["properties"][name], place, event if isinstance(event, str) else event["type"])
    return found


def words(found):
    """Each place in the schema on a line. Below it are its keys, each with a text and the words that the value can be. A minus is
    before a key that an editor does not offer."""
    rows = []
    for place, keys in found.items():
        known = [(key, *about) for key, about in sorted(keys.items()) if any(about[:2]) or not about[2]]
        if known:
            rows.append(place)
            for key, text, words, is_offered in known:
                rows.append("\t".join([f"{' ' if is_offered else '-'}{key}", text] + ([" ".join(words)] if words else [])))
    return "\n".join(rows) + "\n"


def with_own_words(schema):
    return without_words(schema), lambda _: words_in(schema)


def main():
    is_check = sys.argv[1:] == ["--check"]
    schemas = {
        "kubernetes": (kubernetes(), words_of_kubernetes),
        "compose": (compose(), words_of_compose),
        "github-workflow": (workflow(), functools.partial(words_of_github, WORKFLOW)),
        "github-action": (github(ACTION, "action-root"), functools.partial(words_of_github, ACTION)),
        "gitlab-ci": with_own_words(gitlab_with_words()),
        "helm-chart": with_own_words(chart_with_words()),
        "kustomization": with_own_words(kustomize_with_words()),
        "github-dependabot": with_own_words(dependabot_with_words()),
    }
    files = {f"{name}.json": lines(schema) for name, (schema, _) in schemas.items()}
    files |= {f"{name}-words.txt": words(find(schema)) for name, (schema, find) in schemas.items()}
    for name, text in files.items():
        place = FOLDER / name
        if is_check and place.read_text() != text:
            sys.exit(f"{place} is not what this script writes")
        if not is_check:
            place.parent.mkdir(exist_ok=True)
            place.write_text(text)
            print(f"{place.name}: {len(text)} bytes")


if __name__ == "__main__":
    main()
