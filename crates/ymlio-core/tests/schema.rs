//! What the comparison with a JSON Schema finds.
#![allow(clippy::unwrap_used, clippy::indexing_slicing, reason = "a test may panic")]

use ymlio_core::parse;
use ymlio_core::schema::{Draft, Schema};

/// Each finding as `LINE:COLUMN MESSAGE FIX (RULE)`.
fn findings(schema: &str, text: &str) -> Vec<String> {
    let schema = parse(schema).valid().unwrap();
    let schema = Schema::new(&[("", &schema)], Draft::Seven).unwrap();
    let tree = parse(text).valid().unwrap();
    let found = (0..tree.documents().len()).flat_map(|document| schema.check(&tree, document));
    let line = |finding: ymlio_core::lint::Finding<_>| {
        let (place, rule): (_, ymlio_core::schema::Rule) = (finding.place, finding.rule);
        format!(
            "{}:{} {} {} ({rule})",
            place.line, place.column, finding.message, finding.fix
        )
    };
    found.map(line).collect()
}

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

#[test]
fn no_message_shows_a_value() {
    let text = "image: {hunter2: hunter3}\nports: hunter2\nreplicas: hunter2\nrestart: hunter2\nname: HUNTER2 hunter2\n\
                labels: {a: [hunter2]}\nbuild: {context: [hunter2]}\n";
    let found = findings(SERVICE, text);
    assert_eq!(found.len(), 8, "{found:#?}");
    assert!(!found.concat().to_lowercase().contains("hunter"), "{found:#?}");
}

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
fn one_form_that_fits_is_enough() {
    let schema = "properties: {a: {not: {anyOf: [{$ref: 'other.json'}, {type: string}]}}}\n";
    let expected = "1:1 a is not allowed like this. Remove it, or what does not go with it. (forbidden)";
    assert_eq!(findings(schema, "a: x\n"), [expected]);
    assert_eq!(findings(schema, "a: 1\n"), [""; 0]);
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
    // very deep, and a list that contains itself
    let deep = format!("a: {}{}\n", "[".repeat(5000), "]".repeat(5000));
    assert_eq!(findings(lists, &deep), [""; 0]);
    findings("additionalProperties: {enum: [1], uniqueItems: true}\n", &deep);
    assert_eq!(findings(lists, "a: &a [*a, *a]\n"), [""; 0]);
}
