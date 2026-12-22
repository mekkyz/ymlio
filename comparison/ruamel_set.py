"""Changes one value with ruamel.yaml. Usage: ruamel_set.py FILE DOCUMENT PATH VALUE [INDENT_OF_MAPS INDENT_OF_LISTS]"""

import json
import re
import sys

from ruamel.yaml import YAML
from ruamel.yaml.scalarstring import ScalarString

file, document, path, value, *layout = sys.argv[1:]
path, value = json.loads(path), json.loads(value)
with open(file, encoding="utf-8", newline="") as stream:
    text = stream.read()

yaml = YAML()
if layout:
    maps, lists = map(int, layout)
    yaml.preserve_quotes = True
    yaml.width = 1_000_000
    yaml.indent(mapping=maps, sequence=lists + 2, offset=lists)
    yaml.explicit_start = bool(re.match(r"(\s*(#.*)?\n)*---", text))
    yaml.line_break = "\r\n" if "\r\n" in text else None

documents = list(yaml.load_all(text))
place = documents[int(document)]
*parents, last = path
for key in parents:
    place = place[key]
old = place[last]
place[last] = type(old)(value) if isinstance(old, ScalarString) else value

with open(file, "w", encoding="utf-8", newline="") as stream:
    yaml.dump_all(documents, stream)
