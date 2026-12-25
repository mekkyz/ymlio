//! What the comparison with a JSON Schema finds.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

use confq_core::lint::Finding;
use confq_core::parse;
use confq_core::schema::{Compared, Draft, Kinds, Role, Rule, Schema, defines_kinds};

/// `LINE:COLUMN MESSAGE FIX (RULE)`
fn line(finding: &Finding<Rule>) -> String {
    let place = finding.place;
    format!(
        "{}:{} {} {} ({})",
        place.line, place.column, finding.message, finding.fix, finding.rule
    )
}

fn findings(schema: &str, text: &str) -> Vec<String> {
    let schema = parse(schema).valid().unwrap();
    let schema = Schema::new(&[("", &schema)], Draft::Seven).unwrap();
    let tree = parse(text).valid().unwrap();
    let found = (0..tree.documents().len()).flat_map(|document| schema.check(&tree, document));
    found.map(|finding| line(&finding)).collect()
}

#[cfg(feature = "patterns")]
const SERVICE: &str = "type: object
additionalProperties: false
required: [image]
properties:
  image: {type: string}
  ports: {type: array, items: {type: [string, integer]}, uniqueItems: true, maxItems: 3}
  replicas: {type: integer, minimum: 1, maximum: 9}
  restart: {enum: ['no', always, on-failure]}
  name: {type: string, pattern: '^[a-z-]+$', maxLength: 8}
  labels: {type: object, additionalProperties: {type: string}}
  build:
    oneOf:
      - {type: string}
      - {type: object, properties: {context: {type: string}, target: {type: string}}, additionalProperties: false}
";

#[cfg(feature = "patterns")]
#[test]
fn each_finding_says_what_is_wrong_and_what_helps() {
    for (text, expected) in [
        ("image: x\nports: [80, 80:80]\nreplicas: 2\nrestart: no\nbuild: .\n", ""),
        (
            "image: x\nreplica: 2\n",
            "2:1 replica is no key of this file. Did you mean replicas? (unknown-key)",
        ),
        (
            "ports: []\n",
            "1:1 This file needs the key image. Add it. (missing-key)",
        ),
        // said only once
        (
            "imgae: x\n",
            "1:1 imgae is no key of this file. Did you mean image? (unknown-key)",
        ),
        (
            "image: 1.10\n",
            "1:8 image is a number, but it has to be a text. Write it in quotes. (wrong-type)",
        ),
        (
            "image:\n",
            "1:7 image is empty, but it has to be a text. Add the value, or remove the key. (wrong-type)",
        ),
        (
            "image: x\nreplicas: '2'\n",
            "2:11 replicas is a text, but it has to be a whole number. Remove the quotes. (wrong-type)",
        ),
        (
            "image: x\nreplicas: 0\n",
            "2:11 replicas is too small. It has to be at least 1. (wrong-number)",
        ),
        (
            "image: x\nreplicas: 10\n",
            "2:11 replicas is too large. It has to be at most 9. (wrong-number)",
        ),
        (
            "image: x\nports: 80\n",
            "2:8 ports is a number, but it has to be a list. Write it as an item, with a dash in front. (wrong-type)",
        ),
        (
            "image: x\nports:\n  - 80\n  - {a: 1}\n",
            "4:5 ports[1] is a map, but it has to be a text or a whole number. Look for a wrong indentation or a typing \
             mistake. (wrong-type)",
        ),
        (
            "image: x\nports: [1, 2, 1]\n",
            "2:15 ports[2] is the same as item [0]. Remove one of them. (same-item)",
        ),
        (
            "image: x\nports: [1, 2, 3, 4]\n",
            "2:1 ports has the wrong number of items. Allowed: at most 3. (wrong-length)",
        ),
        (
            "image: x\nrestart: allways\n",
            "2:10 restart has a value that is not allowed. Did you mean always? (wrong-value)",
        ),
        (
            "image: x\nrestart: secret\n",
            "2:10 restart has a value that is not allowed. Allowed: no, always, on-failure. (wrong-value)",
        ),
        (
            "image: x\nname: Web\n",
            "2:7 name does not have the form that the schema wants. Look for blanks, capital letters and signs. (wrong-form)",
        ),
        (
            "image: x\nname: abcdefghi\n",
            "2:7 name has the wrong number of letters. Allowed: at most 8. (wrong-length)",
        ),
        (
            "image: x\nlabels:\n  a: 1\n  b: x\n",
            "3:6 labels.a is a number, but it has to be a text. Write it in quotes. (wrong-type)",
        ),
        (
            "image: x\nlabels:\nname: y\n",
            "2:8 labels is empty, but it has to be a map. If the next line belongs to it, indent that line more. Otherwise add \
             the value, or remove the key. (wrong-type)",
        ),
        // the map is meant, not the text
        (
            "image: x\nbuild:\n  contxt: .\n",
            "3:3 contxt is no key of build. Did you mean context? (unknown-key)",
        ),
        (
            "image: x\nbuild: [a]\n",
            "2:8 build is a list, but it has to be a text or a map. Write keys with a colon, without the dashes. (wrong-type)",
        ),
    ] {
        assert_eq!(findings(SERVICE, text).join("\n"), expected, "{text}");
    }
}

/// Like the built-in schemas for GitHub.
const GROWING: &str = "x-grows: true
type: object
additionalProperties: false
properties:
  on:
    type: object
    properties:
      push: {type: [object, 'null'], properties: {branches: {}}, additionalProperties: {}, x-other-names: [paths]}
      pull: {type: 'null'}
  kind: {type: string, x-words: [opened, closed]}
  steps:
    type: array
    items:
      anyOf:
        - {type: object, properties: {run: {}, shell: {}}, required: [run], additionalProperties: false}
        - {type: object, properties: {uses: {}, with: {}}, required: [uses], additionalProperties: false}
  access:
    anyOf:
      - {type: object, properties: {read: {enum: [all, none]}}, additionalProperties: false}
      - {enum: [read-all, write-all]}
";

#[test]
fn a_schema_can_leave_room_for_keys_that_come_later() {
    for (text, expected) in [
        ("on: {push: {anything: 1, branches: [a]}, pull: }\nkind: moved\n", ""),
        (
            "later: 1\nsteps: [{new: 1, run: x}, {new: 1}]\naccess: {read: all}\n",
            "",
        ),
        (
            "on: {push: {path: 1}}\n",
            "1:13 path is no key of on.push. Did you mean paths? (unknown-key)",
        ),
        (
            "on: {push: {pull: 1}}\n",
            "1:13 pull is no key of on.push. It is a key of on, so look at the indentation. (unknown-key)",
        ),
        (
            "kind: opend\n",
            "1:7 kind has a value that is not allowed. Did you mean opened? (wrong-value)",
        ),
        (
            "steps: [{wiht: 1, uses: x}]\n",
            "1:10 wiht is no key of steps[0]. Did you mean with? (unknown-key)",
        ),
        (
            "steps: [{steps: 1, uses: x}]\n",
            "1:10 steps is no key of steps[0]. It is a key of this file, so look at the indentation. (unknown-key)",
        ),
        (
            "access: {read: alll}\n",
            "1:16 access.read has a value that is not allowed. Did you mean all? (wrong-value)",
        ),
    ] {
        assert_eq!(findings(GROWING, text).join("\n"), expected, "{text}");
    }
    let tree = parse(GROWING);
    let schema = Schema::new(&[("", &tree)], Draft::Seven).unwrap();
    let file = parse("later: 1\nsteps: [{newer: 1}, {newer: 1}]\n");
    schema.check(&file, 0);
    let notes: Vec<String> = schema.notes().into_iter().map(|note| note.message).collect();
    let expected = "these keys are not known in this version of confq, so they are not checked: later, newer";
    assert_eq!(notes, [expected]);
    let notes = schema.new_keys(&file);
    let places: Vec<_> = notes.iter().map(|note| note.place.unwrap()).collect();
    let places: Vec<_> = places.iter().map(|place| (place.line, place.column)).collect();
    assert_eq!(places, [(1, 1), (2, 10), (2, 22)]);
    let expected = "newer is a key that this version of confq does not know, so it is not checked";
    assert_eq!(notes[1].message, expected);
}

#[cfg(feature = "patterns")]
#[test]
fn no_message_shows_a_value() {
    let text = "image: {hunter2: hunter3}\nports: hunter2\nreplicas: hunter2\nrestart: hunter2\nname: HUNTER2 hunter2\n\
                labels: {a: [hunter2]}\nbuild: {context: [hunter2]}\n";
    let found = findings(SERVICE, text);
    assert_eq!(found.len(), 8, "{found:#?}");
    assert!(!found.concat().to_lowercase().contains("hunter"), "{found:#?}");
}

#[cfg(feature = "patterns")]
#[test]
fn the_nearest_form_is_meant() {
    let schema = "properties:
  step:
    anyOf:
      - {type: object, required: [run], properties: {run: {type: string}, shell: {type: string}}, additionalProperties: false}
      - {type: object, required: [uses], properties: {uses: {type: string}, with: {type: object}}, additionalProperties: false}
  volume:
    oneOf:
      - {type: object, properties: {kind: {const: disk}, size: {type: integer}}, required: [kind]}
      - {type: object, properties: {kind: {const: secret}, name: {type: string}}, required: [kind]}
  size: {anyOf: [{type: integer}, {type: string, pattern: '^[0-9]+Mi$'}]}
  mode: {anyOf: [{enum: [a, b]}, {enum: [c]}]}
";
    for (text, expected) in [
        (
            "step: {uses: x, wiht: {}}\n",
            "1:17 wiht is no key of step. Did you mean with? (unknown-key)",
        ),
        (
            "step: {rnu: x, shell: x}\n",
            "1:8 rnu is no key of step. Did you mean run? (unknown-key)",
        ),
        (
            "volume: {kind: disk, size: x}\n",
            "1:28 volume.size is a text, but it has to be a whole number. Look for a wrong indentation or a typing mistake. \
             (wrong-type)",
        ),
        (
            "size: big\n",
            "1:7 size is a text, but it has to be a whole number. Look for a wrong indentation or a typing mistake. (wrong-type)",
        ),
        (
            "step: {run: x, shell: x, uses: x}\n",
            "1:26 uses is no key of step. It belongs to another form of this map. (unknown-key)",
        ),
        (
            "step: {usse: x}\n",
            "1:8 usse is no key of step. Did you mean uses? (unknown-key)",
        ),
        // wrong in all forms, so no form is meant
        (
            "volume: {kind: secrett, size: x}\n",
            "1:16 volume.kind has a value that is not allowed. Did you mean secret? (wrong-value)",
        ),
        (
            "volume: {kind: x, name: 1}\n",
            "1:16 volume.kind has a value that is not allowed. Allowed: disk, secret. (wrong-value)",
        ),
        (
            "mode: d\n",
            "1:7 mode has a value that is not allowed. Allowed: a, b, c. (wrong-value)",
        ),
    ] {
        assert_eq!(findings(schema, text).join("\n"), expected, "{text}");
    }
}

#[test]
fn what_nobody_knows_is_no_finding() {
    let schema = "additionalProperties: false
patternProperties: {'(a)\\1': {type: string}}
properties:
  x: {oneOf: [{$ref: 'other.json'}, {type: string}]}
  y: {not: {$ref: 'other.json'}}
  z: {if: {$ref: 'other.json'}, then: {type: integer}, else: {type: 'null'}}
  n: {type: integer}
";
    let text = "x: a\ny: a\nz: a\nunknown: 1\nn: !include n.yml\n";
    assert_eq!(findings(schema, text), [""; 0]);
    let schema = parse(schema).valid().unwrap();
    let schema = Schema::new(&[("dir/schema.json", &schema)], Draft::Seven).unwrap();
    assert_eq!(Vec::from_iter(schema.missing_files()), ["dir/other.json"]);
}

#[test]
fn not_makes_no_mistake_of_what_nobody_knows() {
    for (unknown, value) in [
        ("{not: {$ref: nowhere.json}}", "1"),
        ("{contains: {$ref: nowhere.json}}", "[1]"),
        (
            "{contains: {$ref: nowhere.json}, minContains: 0, maxContains: 0}",
            "[1]",
        ),
        ("{propertyNames: {$ref: nowhere.json}}", "{b: 1}"),
    ] {
        let draft = "$schema: https://json-schema.org/draft/2020-12/schema";
        let schema = format!("{draft}\nproperties: {{a: {{not: {unknown}}}}}\n");
        assert_eq!(findings(&schema, &format!("a: {value}\n")), [""; 0], "{unknown}");
    }
    assert_eq!(findings("not: {$ref: '#'}\n", "a: 1\n"), [""; 0]);
}

#[test]
fn in_a_template_only_what_stands_there_is_compared() {
    let schema = "type: object
additionalProperties: false
required: [kind, name]
properties:
  kind: {const: Service}
  name: {type: string}
  replicas: {type: integer}
  labels: {type: object, minProperties: 2, additionalProperties: {type: string}}
  ports: {type: array, minItems: 2, uniqueItems: true, items: {type: integer}}
  size: {oneOf: [{type: object, required: [a]}, {type: object, required: [b]}]}
";
    let template = "kind: {{ .Values.kind }}
{{- if .Values.x }}
replicas: {{ .Values.replicas }}
replica: 1
{{- else }}
replicas: two
{{- end }}
labels:
  {{- include \"labels\" . | nindent 2 }}
  a: 1
{{ .key }}: x
ports:
  {{- range .Values.ports }}
  - 80
  - {{ . }}
  - 80
  {{- end }}
size:
  {{- toYaml .Values.size | nindent 2 }}
  c: 1
";
    let expected = [
        "4:1 replica is no key of this file. Did you mean replicas? (unknown-key)",
        "6:11 replicas is a text, but it has to be a whole number. Look for a wrong indentation or a typing mistake. \
         (wrong-type)",
        "10:6 labels.a is a number, but it has to be a text. Write it in quotes. (wrong-type)",
    ];
    assert_eq!(findings(schema, template), expected);
    // YAML takes these braces for a map
    let braces = "kind: {{ kind }}\nname: \"{{ name }}\"\nreplicas: \"{{ count }}\"\n{{ key }}: 1\n";
    assert_eq!(findings(schema, braces), [""; 0]);
}

#[test]
fn what_is_for_another_version_of_kubernetes_is_left_out() {
    let schema = "properties: {backend: {properties: {service: {}}, additionalProperties: false}}\n";
    let with = |check: &str| {
        format!(
            "backend:\n  {{{{- if {check} }}}}\n  service: a\n  {{{{- else }}}}\n  serviceName: a\n  {{{{- end }}}}\n"
        )
    };
    for check in [
        ".Capabilities.APIVersions.Has \"networking.k8s.io/v1\"",
        "semverCompare \">=1.19\" $version",
    ] {
        assert_eq!(findings(schema, &with(check)), [""; 0], "{check}");
    }
    assert_eq!(findings(schema, &with(".Values.new")).len(), 1);
    // the whole map is in the block
    let whole = "{{- if .Capabilities.KubeVersion }}\nbackend:\n  services: a\n{{- end }}\n";
    assert_eq!(findings(schema, whole).len(), 1);
}

#[test]
fn a_template_can_leave_the_form_open() {
    let form = |kind: &str, key: &str| {
        format!("{{properties: {{kind: {{enum: [{kind}]}}, {key}: {{type: array}}}}, additionalProperties: false}}")
    };
    let schema = format!("anyOf: [{}, {}]\n", form("A", "ports"), form("B", "rules"));
    let expected = "2:1 prots is no key of this file. Did you mean ports? (unknown-key)";
    for (text, expected) in [
        ("kind: A\nprots: []\n{{- if .x }}\n{{- end }}\n", vec![expected]),
        ("kind: {{ .kind }}\nprots: []\n", vec![]),
        (
            "{{- if .x }}\nkind: A\n{{- else }}\nkind: C\n{{- end }}\nprots: []\n",
            vec![],
        ),
        (
            "{{- if .x }}\nkind: A\n{{- else }}\nkind: B\n{{- end }}\nprots: []\n",
            vec![],
        ),
        // the list can have items before this one
        ("kind: A\nports:\n  {{- include \"first\" . }}\n  name: x\n", vec![]),
        (
            "kind: A\nports: []\n{{- define \"labels\" }}\nprots: []\n{{- end }}\n",
            vec![],
        ),
    ] {
        assert_eq!(findings(&schema, text), expected, "{text}");
    }
}

#[test]
fn what_follows_an_else_belongs_to_another_list() {
    let schema = "additionalProperties: false\nproperties: {args: {type: array, items: {type: string}}, ports: {type: array, items: \
                  {type: integer}}, one: {type: array, items: {type: integer}}}\n";
    let text = "args:
  - a
{{- if .x }}
  - b
ports:
  - 1
{{- else }}
  - c
ports:
  - d
{{- end }}
one:
{{- if .x }}
  - 1
{{- else }}
  - e
{{- end }}
";
    let line = |place: &str, name: &str| {
        format!(
            "{place} {name} is a text, but it has to be a whole number. Look for a wrong indentation or a typing mistake. (wrong-type)"
        )
    };
    assert_eq!(
        findings(schema, text),
        [line("10:5", "ports[0]"), line("16:5", "one[1]")]
    );
}

#[test]
fn one_form_that_fits_is_enough() {
    let schema = "properties: {a: {not: {anyOf: [{$ref: 'other.json'}, {type: string}]}}}\n";
    let expected = "1:1 a is not allowed like this. Remove it, or what does not go with it. (forbidden)";
    assert_eq!(findings(schema, "a: x\n"), [expected]);
    assert_eq!(findings(schema, "a: 1\n"), [""; 0]);
}

#[cfg(feature = "patterns")]
#[test]
fn a_variable_can_be_any_value() {
    let schema =
        "properties: {a: {type: integer}, b: {enum: [x]}, c: {type: string, pattern: '^x$'}, d: {type: integer}}\n";
    assert_eq!(
        findings(schema, "a: ${PORT:-80}\nb: \"$NAME\"\nc: x${NAME}\nd: '${N}'\n"),
        [""; 0]
    );
    assert_eq!(findings(schema, "a: $5\nb: $x-y\nc: $\n").len(), 3);
    let closed = "additionalProperties: false\nproperties: {$ref: {type: string}}\n";
    assert_eq!(findings(closed, "$ref: 1\n$re: 1\n${key}: 1\n").len(), 2);
}

#[test]
fn a_text_or_a_list_is_no_schema() {
    for (text, is_schema) in [
        ("a text\n", false),
        ("- type: object\n", false),
        ("5\n", false),
        ("true\n", true),
        ("{}\n", true),
    ] {
        let tree = parse(text);
        assert_eq!(Schema::new(&[("", &tree)], Draft::Of2020).is_ok(), is_schema, "{text}");
    }
}

#[test]
fn a_placeholder_can_be_any_value() {
    let schema = "additionalProperties: false
properties: {a: {type: integer}, b: {type: string}, c: {type: array, items: {type: object}}, d: {type: boolean}}
";
    for text in [
        "a: YOUR_NUMBER\nd: X_1\n",
        "b: [YOUR_BASE64_KEY]\n",
        "b: {$IMAGE}\nc: {SUBST_ITEMS: \"\"}\n",
        "c: [SUBST_RULE]\nSUBST_MORE: \"\"\n",
        "a: <your number>\nd: <YOUR-SWITCH>\n",
    ] {
        assert_eq!(findings(schema, text), [""; 0], "{text}");
    }
    for text in [
        "a: NUMBER\n",
        "a: <>\n",
        "a: <b> c\n",
        "b: [YOUR_KEY, a]\n",
        "b: {YOUR_KEY: 1}\n",
        "NODE_ENV: x\n",
    ] {
        assert_eq!(findings(schema, text).len(), 1, "{text}");
    }
}

#[test]
fn words_that_programs_read_in_two_ways_fit_both() {
    let schema = "properties: {a: {type: boolean}, b: {type: string}, c: {enum: [true]}, d: {not: {type: boolean}}}\n";
    assert_eq!(findings(schema, "a: yes\nb: yes\nc: yes\nd: yes\n"), [""; 0]);
}

#[test]
fn keys_of_a_merge_key_count() {
    let schema = "additionalProperties: {type: object, required: [image], properties: {image: {}, restart: {}}, \
                  additionalProperties: false}\n";
    let text = "a: &a\n  image: x\n  restrat: x\nb:\n  <<: *a\n  image: y\n";
    let expected = "3:3 restrat is no key of a. Did you mean restart? (unknown-key)";
    assert_eq!(findings(schema, text), [expected]);
}

#[test]
fn no_file_takes_long() {
    // a schema that leads back to itself, and one whose parts double at every step
    let doubled: String = (0..60)
        .map(|step| {
            format!(
                "  s{step}: {{anyOf: [{{$ref: '#/definitions/s{}'}}, {{$ref: '#/definitions/s{}'}}]}}\n",
                step + 1,
                step + 1
            )
        })
        .collect();
    let doubled = format!("$ref: '#/definitions/s0'\ndefinitions:\n{doubled}  s60: {{type: integer}}\n");
    assert_eq!(findings("$ref: '#'\n", "a: 1\n"), [""; 0]);
    assert_eq!(findings("anyOf: [{$ref: '#'}, {$ref: '#'}]\n", "a\n"), [""; 0]);
    assert_eq!(findings(&doubled, "x\n").len(), 1);
    // each alias stands for ten others
    let bomb: String = (1..30)
        .map(|level| {
            format!(
                "a{level}: &a{level} [{}]\n",
                vec![format!("*a{}", level - 1); 10].join(", ")
            )
        })
        .collect();
    let bomb = format!("a0: &a0 [x]\n{bomb}");
    let lists = "additionalProperties: {$ref: '#/definitions/l'}\ndefinitions: {l: {anyOf: [{type: string}, {type: array, \
                 uniqueItems: false, items: {$ref: '#/definitions/l'}}]}}\n";
    assert_eq!(findings(lists, &bomb), [""; 0]);
    assert!(!findings("additionalProperties: {uniqueItems: true}\n", &bomb).is_empty());
    // a mistake at every place of a long map and a long list
    let item = "properties: {image: {}}, required: [image], additionalProperties: false";
    let long = format!("properties: {{a: {{additionalProperties: {{{item}}}}}, b: {{items: {{{item}}}}}}}\n");
    let entries: String = (0..20_000)
        .map(|number| format!("  k{number}: {{imag: x}}\n"))
        .collect();
    let items = "  - {imag: x}\n".repeat(20_000);
    assert_eq!(findings(&long, &format!("a:\n{entries}b:\n{items}")).len(), 40_000);
    // very deep, and a list that contains itself
    let deep = format!("a: {}{}\n", "[".repeat(5000), "]".repeat(5000));
    assert_eq!(findings(lists, &deep), [""; 0]);
    findings("additionalProperties: {enum: [1], uniqueItems: true}\n", &deep);
    assert_eq!(findings(lists, "a: &a [*a, *a]\n"), [""; 0]);
}

/// Each name stands for ten times the one before.
fn doubled(first: &str, next: impl Fn(&str) -> String) -> String {
    let line = |number: usize| {
        let ten = vec![format!("*x{number}"); 10].join(", ");
        format!("  x{}: &x{} {}\n", number + 1, number + 1, next(&ten))
    };
    format!("  x0: &x0 {first}\n{}", (0..12).map(line).collect::<String>())
}

#[test]
fn a_schema_that_contains_itself_comes_to_an_end() {
    assert_eq!(findings("&a {not: *a}\n", "a: 1\n"), [""; 0]);
    let many = doubled("{type: integer}", |ten| format!("{{anyOf: [{ten}]}}"));
    let schema = format!("definitions:\n{many}properties: {{a: *x12}}\n");
    assert_eq!(findings(&schema, "a: x\n").len(), 1);
    let all = doubled("{properties: {b: {type: integer}}}", |ten| {
        format!("{{allOf: [{ten}]}}")
    });
    let schema = format!("definitions:\n{all}properties: {{a: *x12}}\n");
    assert_eq!(findings(&schema, "a: {b: x}\n").len(), 1);
    // one wrong value that very many aliases lead to
    let lists = "additionalProperties: {$ref: '#/definitions/n'}\ndefinitions: {n: {type: [array, integer], items: {$ref: \
                 '#/definitions/n'}}}\n";
    let text = doubled("x", |ten| format!("[{ten}]"));
    assert_eq!(findings(lists, &text).len(), 1);
    // the address of a schema is the one of the place where it is written
    let schema = "$id: http://a.com/root.json
definitions:
  one: {$id: one/, properties: {p: &s {$id: s.json, type: integer}}}
  two: {$id: two/, properties: {p: *s}}
properties: {a: {$ref: one/s.json}}
";
    assert_eq!(findings(schema, "a: x\n").len(), 1);
}

#[test]
fn up_to_draft_7_nothing_beside_a_reference_counts() {
    let schema = |draft: &str| {
        format!(
            "$schema: '{draft}'\nproperties: {{a: {{$ref: '#/definitions/n', type: string}}}}\ndefinitions: {{n: {{type: integer}}}}\n"
        )
    };
    assert_eq!(
        findings(&schema("http://json-schema.org/draft-07/schema#"), "a: 1\n"),
        [""; 0]
    );
    let found = findings(&schema("https://json-schema.org/draft/2020-12/schema"), "a: 1\n");
    assert_eq!(
        found,
        ["1:4 a is a number, but it has to be a text. Write it in quotes. (wrong-type)"]
    );
}

#[test]
fn a_mistake_that_was_found_before_still_counts() {
    // the second look at the same schema has to give the same answer
    let schema = "definitions: {t: {type: string}}
properties:
  a: {allOf: [{$ref: '#/definitions/t'}, {not: {allOf: [{$ref: '#/definitions/t'}, {$ref: '#/definitions/t'}]}}]}
  b: {not: {anyOf: [{$ref: '#/definitions/t'}, {$ref: '#/definitions/t'}]}}
";
    assert_eq!(findings(schema, "b: 1\n"), [""; 0]);
    let found = findings(schema, "a: 1\n");
    assert_eq!(
        found,
        ["1:4 a is a number, but it has to be a text. Write it in quotes. (wrong-type)"]
    );
}

const KINDS: &str = "kinds: {apps/v1 Deployment: apps.Deployment, v1 Pod: core.Pod}
definitions:
  meta.v1.ObjectMeta: {type: object, properties: {name: {type: string}, labels: {type: object}}, additionalProperties: false}
  apps.Deployment:
    type: object
    required: [spec]
    additionalProperties: false
    properties:
      apiVersion: {type: string}
      kind: {type: string}
      metadata: {$ref: '#/definitions/meta.v1.ObjectMeta'}
      spec: {type: object, properties: {replicas: {type: integer}}, additionalProperties: false}
  core.Pod: {type: object}
";

const DEFINITION: &str = "apiVersion: apiextensions.k8s.io/v1
kind: CustomResourceDefinition
spec:
  group: example.com
  names: {kind: Shop}
  versions:
    - name: v1
      schema:
        openAPIV3Schema:
          type: object
          properties:
            spec:
              type: object
              required: [port]
              properties:
                port: {x-kubernetes-int-or-string: true}
                size: {type: integer, minimum: 1, exclusiveMinimum: true}
                note: {type: string, nullable: true}
                free: {type: object, x-kubernetes-preserve-unknown-fields: true, properties: {a: {type: string}}}
                properties: {type: object, properties: {not: {type: object, properties: {a: {type: string}}}}}
                one: {type: object, properties: {a: {}, b: {}}, oneOf: [{properties: {a: {}}, required: [a]}, {required: [b]}]}
";

fn compared(files: &[&str], text: &str) -> Compared {
    let files: Vec<_> = files.iter().map(|text| parse(text).valid().unwrap()).collect();
    let kinds = Kinds::new(&files.iter().collect::<Vec<_>>()).unwrap();
    let tree = parse(text);
    let mut all = Compared::default();
    for document in 0..tree.documents().len() {
        let one = kinds.check(&tree, document, Role::Whole);
        all.findings.extend(one.findings);
        all.without_schema.extend(one.without_schema);
        (all.objects, all.open, all.others) = (all.objects + one.objects, all.open + one.open, all.others + one.others);
    }
    all
}

#[test]
fn the_kind_says_which_schema_belongs_to_an_object() {
    let text = "apiVersion: apps/v1
kind: Deployment
metadata: {name: a, lables: {}}
spec: {replcias: 2}
---
apiVersion: v1
kind: List
items:
  - {apiVersion: apps/v1, kind: Deployment, specs: {}, metadata: {name: b}}
  - {apiVersion: shop.com/v1, kind: Shop}
---
# nothing
---
name: no object
";
    let found = compared(&[KINDS], text);
    let lines: Vec<_> = found.findings.iter().map(line).collect();
    let expected = [
        "3:21 lables is no key of metadata in a Deployment. Did you mean labels? (unknown-key)",
        "4:8 replcias is no key of spec in a Deployment. Did you mean replicas? (unknown-key)",
        "9:45 specs is no key of a Deployment. Did you mean spec? (unknown-key)",
    ];
    assert_eq!(lines, expected);
    assert_eq!((found.objects, found.open, found.others), (2, 0, 1));
    let without: Vec<_> = found
        .without_schema
        .iter()
        .map(|(kind, place)| (kind.as_str(), place.line))
        .collect();
    assert_eq!(without, [("shop.com/v1 Shop", 10)]);
}

#[test]
fn a_typing_mistake_comes_with_the_right_name() {
    let text = "apiVersion: apps/v1\nkind: Deployment\nspec: {replcias: 2, zebra: 1}\n";
    let found = compared(&[KINDS], text);
    let meant = found
        .findings
        .iter()
        .map(|finding| finding.meant().map(|meant| meant.name.as_str()));
    assert_eq!(meant.collect::<Vec<_>>(), [Some("replicas"), None]);
}

#[test]
fn nobody_can_add_a_kind_to_a_stable_version_of_kubernetes() {
    let lines = |files: &[&str], text: &str| -> (Vec<String>, usize) {
        let found = compared(files, text);
        (found.findings.iter().map(line).collect(), found.without_schema.len())
    };
    for (kind, meant) in [
        ("Deploymnt", "Deployment"),
        ("deployment", "Deployment"),
        ("Deployments", "Deployment"),
    ] {
        let text = format!("apiVersion: apps/v1\nkind: {kind}\nmetadata: {{name: {{{{ .x }}}}}}\n");
        let expected = format!("2:7 There is no such kind in apps/v1. Did you mean {meant}? (wrong-value)");
        assert_eq!(lines(&[KINDS], &text), (vec![expected], 0));
    }
    // OpenShift had other kinds in v1, and a beta version can have had more
    assert_eq!(lines(&[KINDS], "apiVersion: v1\nkind: Route\n"), (vec![], 1));
    let beta = KINDS.replace("apps/v1 ", "apps/v1beta1 ");
    assert_eq!(
        lines(&[&beta], "apiVersion: apps/v1beta1\nkind: Deploymnt\n"),
        (vec![], 1)
    );
    // a kind of another version is spelled right
    let both = KINDS.replace("v1 Pod:", "v1 Pod: core.Pod, batch/v1 Pods:");
    assert_eq!(lines(&[&both], "apiVersion: v1\nkind: Pods\n"), (vec![], 1));
    let own = "kind: CustomResourceDefinition
spec: {group: example.com, names: {kind: Shop}, versions: [{name: v1, schema: {openAPIV3Schema: {type: object}}}]}
";
    assert_eq!(
        lines(&[KINDS, own], "apiVersion: example.com/v1\nkind: Shp\n"),
        (vec![], 1)
    );
}

#[test]
fn the_api_server_adds_values_of_a_definition_before_it_compares() {
    let definition = "kind: CustomResourceDefinition
spec:
  group: a.com
  names: {kind: Shop}
  versions:
    - name: v1
      schema:
        openAPIV3Schema:
          type: object
          properties:
            metadata: {type: object, properties: {name: {type: string, maxLength: 5}}}
            spec:
              type: object
              required: [size, port]
              properties:
                size: {type: integer, default: 1}
                port: {type: integer}
                type: {type: string, default: ip}
              oneOf:
                - properties: {type: {enum: [ip]}}
                - properties: {type: {enum: [name]}}
              not: {properties: {type: {enum: [host]}}}
";
    let lines = |rest: &str| -> Vec<String> {
        let found = compared(
            &[KINDS, definition],
            &format!("apiVersion: a.com/v1\nkind: Shop\n{rest}\n"),
        );
        found.findings.iter().map(line).collect()
    };
    assert_eq!(lines("spec: {port: 1}"), [""; 0]);
    assert_eq!(lines("spec: {port: 1, type: name}"), [""; 0]);
    assert_eq!(lines("spec: {port: 1, type: host}").len(), 2);
    assert_eq!(
        lines("spec: {}"),
        ["3:1 spec needs the key port. Add it. (missing-key)"]
    );
    assert_eq!(lines("metadata: {name: a, labels: {}}"), [""; 0]);
    assert_eq!(lines("metadata: {name: abcdef, lables: {}}").len(), 2);
}

#[test]
fn a_list_of_objects_that_contains_itself_comes_to_an_end() {
    let wrong = "{apiVersion: apps/v1, kind: Deployment, spec: {}, specs: {}}";
    let list = |items: &str| format!("{{apiVersion: v1, kind: List, items: [{items}]}}");
    let text = format!("&a\napiVersion: v1\nkind: List\nitems: [*a, {wrong}]\n");
    assert_eq!(compared(&[KINDS], &text).findings.len(), 1);
    // an object has one place, however many aliases lead to it
    let text = doubled(wrong, list) + "  apiVersion: v1\n  kind: List\n  items: [*x12]\n";
    let found = compared(&[KINDS], &text);
    assert_eq!((found.findings.len(), found.objects), (1, 1));
    let deep = (0..20_000).fold(wrong.to_string(), |inner, _| list(&inner));
    assert_eq!(compared(&[KINDS], &deep).findings.len(), 1);
}

#[test]
fn a_mistake_in_each_of_many_objects_is_found_quickly() {
    let start = std::time::Instant::now();
    let documents = "apiVersion: apps/v1\nkind: Deployment\nspec: {replcias: 1}\n---\n".repeat(3_000);
    assert_eq!(compared(&[KINDS], &documents).findings.len(), 3_000);
    let items = "- {apiVersion: apps/v1, kind: Deployment, spec: {replcias: 1}}\n".repeat(20_000);
    let list = format!("apiVersion: v1\nkind: List\nitems:\n{items}");
    assert_eq!(compared(&[KINDS], &list).findings.len(), 20_000);
    assert!(start.elapsed().as_secs() < 30, "{:?}", start.elapsed());
}

#[test]
fn a_file_of_definitions_that_contains_itself_comes_to_an_end() {
    let shop = "{kind: CustomResourceDefinition, spec: {group: a.com, names: {kind: Shop}, versions: [{name: v1, schema: \
                {openAPIV3Schema: {type: object, properties: {size: {type: integer}}}}}]}}";
    let text = "apiVersion: a.com/v1\nkind: Shop\nsizes: 1\n";
    let own = format!("&a\nkind: List\nitems: [*a, {shop}]\n");
    assert_eq!(compared(&[&own], text).findings.len(), 1);
    let many = doubled(shop, |ten| format!("{{kind: List, items: [{ten}]}}")) + "  kind: List\n  items: [*x12]\n";
    assert_eq!(compared(&[&many], text).findings.len(), 1);
}

#[test]
fn null_is_no_value_for_kubernetes() {
    let start = "apiVersion: apps/v1\nkind: Deployment\n";
    let lines = |rest: &str| -> Vec<String> {
        let found = compared(&[KINDS], &format!("{start}{rest}"));
        found.findings.iter().map(line).collect()
    };
    let name = "metadata: {name: a, labels: null}\n";
    assert_eq!(lines(&format!("spec: {{replicas: null}}\n{name}")), [""; 0]);
    let expected = "4:6 spec is empty, but it has to be a map. Add the value, or remove the key. (wrong-type)";
    assert_eq!(lines(&format!("{name}spec:\n")), [expected]);
    assert_eq!(lines(&format!("spec: {{replica: null}}\n{name}")).len(), 1);
    let encrypted = "spec: {replicas: ENC[x]}\nsops: {version: 3}\nmetadata: {name: a, sops: 1}\n";
    assert_eq!(lines(encrypted).len(), 2, "{:?}", lines(encrypted));
    // a patch for Kustomize names only what changes
    assert_eq!(lines("$patch: delete\n"), [""; 0]);
}

#[test]
fn a_schema_can_be_for_a_program_in_go() {
    let schema = "x-for-go: true\nx-null-is-nothing: true\nproperties:\n  newName: {type: string}\n  is: {type: boolean}\nadditionalProperties: false\n";
    assert_eq!(findings(schema, "newname: a\nIS: true\n"), [""; 0]);
    assert_eq!(findings(schema, "NewName:\nis: ''\n"), [""; 0]);
    let expected = "1:10 newname is a list, but it has to be a text. Look for a wrong indentation or a typing mistake. (wrong-type)";
    assert_eq!(findings(schema, "newname: [a]\n"), [expected]);
    assert_eq!(findings(schema, "new_nam: a\n").len(), 1);
}

#[test]
fn a_schema_can_say_that_null_is_no_value() {
    let schema = "x-null-is-nothing: true\nproperties:\n  a: {type: list}\n  b: {type: string}\nrequired: [b]\nadditionalProperties: false\n"
        .replace("list", "array");
    assert_eq!(findings(&schema, "a:\nb: x\n"), [""; 0]);
    let expected = "2:3 b is empty, but it has to be a text. Add the value, or remove the key. (wrong-type)";
    assert_eq!(findings(&schema, "a: []\nb:\n"), [expected]);
    assert_eq!(findings(&schema, "b: x\nc:\n").len(), 1);
}

#[test]
fn nothing_is_missing_in_an_object_that_is_only_a_part() {
    let kinds = "kinds: {apps/v1 Deployment: D}
definitions:
  D: {properties: {spec: {type: object, required: [selector, template]}}}
";
    let start = "apiVersion: apps/v1\nkind: Deployment\nspec: ";
    for (spec, findings, parts) in [
        ("{replicas: 3}", 0, 1),
        ("{template: {spec: {}}}", 0, 1),
        // somebody forgot the selector
        ("{template: {metadata: {labels: {app: a}}}}", 1, 0),
        ("{selector: {}}", 1, 0),
        ("{selector: {}, template: {}}", 0, 0),
    ] {
        let tree = parse(kinds);
        let text = format!("{start}{spec}\n");
        let found = Kinds::new(&[&tree]).unwrap().check(&parse(&text), 0, Role::Whole);
        assert_eq!((found.findings.len(), found.parts.len()), (findings, parts), "{spec}");
    }
}

#[test]
fn a_definition_that_defines_nothing_is_a_patch() {
    let kinds = "kinds: {apiextensions.k8s.io/v1 CustomResourceDefinition: C}
definitions:
  C: {type: object, required: [spec], properties: {metadata: {}, spec: {type: object, required: [group, names], properties: {group: {},
    names: {}, conversion: {}}, additionalProperties: false}}}
";
    let start = "apiVersion: apiextensions.k8s.io/v1\nkind: CustomResourceDefinition\n";
    for (rest, expected) in [
        ("metadata: {annotations: {a: b}}\n", 0),
        ("spec: {conversion: {strategy: Webhook}, forOthers: 1}\n", 0),
        ("spec: {convresion: {strategy: Webhook}}\n", 1),
        ("spec: {group: a.com}\n", 1),
    ] {
        let found = compared(&[kinds], &format!("{start}{rest}"));
        assert_eq!(found.findings.len(), expected, "{rest}: {:?}", found.findings);
    }
}

#[test]
fn a_misspelled_version_or_kind_is_found() {
    for (text, expected) in [
        (
            "apiVesion: v1\nkind: Pod\nmetadata: {name: a}\n",
            "1:1 apiVesion is no key of an object of Kubernetes. Did you mean apiVersion? (unknown-key)",
        ),
        (
            "apiVersion: v1\nknid: Pod\nmetadata: {name: a}\n",
            "2:1 knid is no key of an object of Kubernetes. Did you mean kind? (unknown-key)",
        ),
        // of another program
        ("version: v7\nkind: role\nmetadata: {name: a}\n", ""),
        ("apiVesion: v1\nkind: Pod\n", ""),
    ] {
        let found = compared(&[KINDS], text);
        let lines: Vec<_> = found.findings.iter().map(line).collect();
        assert_eq!(lines.join("\n"), expected, "{text}");
    }
}

#[test]
fn a_template_that_writes_the_kind_leaves_the_object_out() {
    for start in [
        "apiVersion: {{ .v }}\nkind: Pod\n",
        "{{- if .x }}\nkind: Pod\n{{- else }}\nkind: Deployment\n{{- end }}\napiVersion: apps/v1\n",
    ] {
        let found = compared(&[KINDS], &format!("{start}specs: 1\n"));
        assert_eq!((found.findings.len(), found.objects, found.open), (0, 0, 1), "{start}");
    }
    let found = compared(
        &[KINDS],
        "apiVersion: {{ .v }}\nkind: Deployment\nmetadata: {name: a}\nspecs: 1\n",
    );
    assert_eq!((found.findings.len(), found.objects, found.open), (1, 1, 0));
}

#[test]
fn a_definition_of_a_kind_is_a_schema() {
    let list = format!(
        "kind: List\nitems:\n  - {}",
        DEFINITION.trim_end().replace('\n', "\n    ")
    );
    let text = "apiVersion: example.com/v1
kind: Shop
metadata: {name: a, lables: {}}
spec:
  port: http
  size: 1
  sizes: 2
  note: null
  free: {b: 1}
  properties: {not: {b: 1}}
  one: {a: 1, c: 1}
---
apiVersion: example.com/v1
kind: Shop
spec: {}
status: {}
";
    let expected = [
        "3:21 lables is no key of metadata in a Shop. Did you mean labels? (unknown-key)",
        "6:9 spec.size is too small. It has to be more than 1. (wrong-number)",
        "7:3 sizes is no key of spec in a Shop. The keys there are free, note, one, port, properties, size. (unknown-key)",
        "10:22 b is no key of spec.properties.not in a Shop. The only key there is a. (unknown-key)",
        "11:15 c is no key of spec.one in a Shop. The keys there are a, b. (unknown-key)",
        "15:1 spec needs the key port. Add it. (missing-key)",
        "16:1 status is no key of a Shop. The keys there are apiVersion, kind, metadata, spec. (unknown-key)",
    ];
    for definition in [DEFINITION, &list] {
        assert!(defines_kinds(&parse(definition)));
        let mut lines: Vec<_> = compared(&[KINDS, definition], text).findings.iter().map(line).collect();
        lines.sort_by_key(|line| line.split(':').next().unwrap().parse::<usize>().unwrap());
        assert_eq!(lines, expected);
    }
    assert!(!defines_kinds(&parse(KINDS)) && !defines_kinds(&parse(text)));
}

#[test]
fn deep_values_are_compared_to_the_end() {
    let list = |end: &str| format!("- {}{end}{}\n", "[".repeat(1000), "]".repeat(1000));
    assert_eq!(findings("uniqueItems: true\n", &(list("1") + &list("2"))), [""; 0]);
    assert_eq!(findings("uniqueItems: true\n", &(list("1") + &list("1"))).len(), 1);
    let map = |end: &str| format!("{}{end}{}\n", "{a: ".repeat(1000), "}".repeat(1000));
    let schema = format!("enum: [{}]\n", map("1").trim_end());
    assert_eq!(findings(&schema, &map("1")), [""; 0]);
    assert_eq!(findings(&schema, &map("2")).len(), 1);
}
