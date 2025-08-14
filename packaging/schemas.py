#!/usr/bin/env python3
"""Writes the schemas that are built into ymlio into crates/ymlio/schemas. Needs the internet.

schemas.py            all of them
schemas.py --check    fails if one of the files would change
"""

import json
import pathlib
import sys
import urllib.request

FOLDER = pathlib.Path(__file__).resolve().parent.parent / "crates/ymlio/schemas"
KUBERNETES = ["v1.31.0", "v1.32.0", "v1.33.0", "v1.34.0", "v1.35.0", "v1.36.0", "v1.37.0", "v1.38.0"]
STORE = "https://raw.githubusercontent.com/SchemaStore/schemastore/95eb9b7b31bb14d7000fbf75bdba10e170e0eda2/src/schemas/json/"
OTHERS = {
    "compose.json": "https://raw.githubusercontent.com/compose-spec/compose-spec/"
    "2109aa20513b6aa60c40c994b7b1496911734187/schema/compose-spec.json",
    "github-workflow.json": STORE + "github-workflow.json",
    "github-action.json": STORE + "github-action.json",
}
SWAGGER = "https://raw.githubusercontent.com/kubernetes/kubernetes/{}/api/openapi-spec/swagger.json"

# what the text of swagger.json says, but not its type
SPECIAL = {
    "io.k8s.apimachinery.pkg.util.intstr.IntOrString": {"type": ["string", "integer"]},
    "io.k8s.apimachinery.pkg.api.resource.Quantity": {"type": ["string", "number"]},
}
KEPT = ("type", "required", "properties", "additionalProperties", "items", "$ref")


def download(address):
    with urllib.request.urlopen(address, timeout=60) as answer:
        return json.load(answer)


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


def merged(schemas):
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
    required = set.intersection(*(set(schema.get("required", [])) for schema in schemas))
    result.pop("required", None)
    if required:
        result["required"] = sorted(required)
    return result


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


def as_github_reads_it(name, schema):
    """The schemas of SchemaStore ask for more than GitHub does, see action_yaml.json in actions/runner and workflow-v1.0.json in
    actions/languageservices."""
    if name == "github-workflow.json":
        for job in ("normalJob", "reusableWorkflowCallJob"):
            del schema["definitions"][job]["properties"]["strategy"]["required"]
    if name == "github-action.json":
        schema["required"] = ["runs"]
        (entry,) = schema["properties"]["inputs"]["patternProperties"].values()
        del entry["required"]
        entry["properties"]["default"] = {"type": ["string", "number", "boolean"]}
        for outputs in ("outputs", "outputs-composite"):
            (entry,) = schema["definitions"][outputs]["patternProperties"].values()
            entry["required"].remove("description")
    return schema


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
    definitions = {name: merged(schemas) for name, schemas in found.items()}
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
    files = {"kubernetes.json": kubernetes()}
    files |= {name: as_github_reads_it(name, without_words(download(address))) for name, address in OTHERS.items()}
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
