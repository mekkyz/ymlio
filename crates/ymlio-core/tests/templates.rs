//! Templates of Helm and Jinja: values without an action can be changed, everything else is refused.

use ymlio_core::{Editor, File, ReadAs, Result, SetOptions, SplitOptions, combine, parse};

const HELM: &str = r##"{{- /* a chart of {{ nobody }} */}}
{{- $name := dict
  "a" 1
  "b" "}}"
}}
{{- if .Values.enabled }}
apiVersion: apps/v1
kind: Deployment
metadata:
  name: {{ include "web.name" . }}-web # the name
  labels: {{- include "web.labels" . | nindent 4 }}
    tier: front # fixed
  annotations:
    checksum: 'abc'
{{ toYaml .Values.annotations | indent 4 }}
spec:
  {{- if .Values.autoscaling }}
  replicas: 1
  {{- else }}
  replicas: {{ .Values.replicas }}
  {{- end }}
  paused: false   # {{ .Values.reason }}
  strategy:
    type: Recreate
  {{- with .Values.selector }}
  selector: {{ toYaml . | nindent 4 }}
  {{- end }}
  template:
    spec:
      containers:
        - name: web
          image: "nginx:1.25"
          {{ .Values.key }}: 1
          args: [--port, "80", {{ .Values.port }}]
          env:
            {{- range $key, $value := .Values.env }}
            - name: {{ $key }}
            {{- end }}
          resources:
{{ toYaml .Values.resources | indent 12 }}
          command:
            - run
          {{- end }}
      volumes:
        - name: data
          emptyDir:
          {{- if .Values.size }}{{ end }}
        - name: text
---
kind: ConfigMap
data:
  fixed.txt: |
    first
    second
{{- if .Values.more }}
  mixed.txt: |
    first
{{- if .Values.x }}
    second
{{- end }}
  open.txt: |
    first
{{ .Files.Get "open.txt" | indent 4 }}
{{- end }}
  last: |-
    end
"##;

const JINJA: &str = r##"{# the first {{ comment }} #}
users:
{%- for user in users %}
  - name: {{ user.name }}
    shell: /bin/bash
{%- endfor %}
port: 80
{% if debug %}
level: debug
{% else %}
level: info
{% endif %}
title: "{{ title }}"
"##;

fn set(text: &str, document: usize, path: &str, value: &str) -> Result<String> {
    let tree = parse(text).valid()?;
    let mut editor = Editor::new(&tree)?;
    let options = SetOptions {
        read_as: ReadAs::Yaml,
        creates_path: false,
    };
    editor.set(document, &path.parse()?, value, options)?;
    Ok(editor.finish()?.text)
}

#[test]
fn a_text_over_several_lines_belongs_to_its_action() {
    let text = "a: 1\nb: [{{ \"x\n  y\" ~ \"}}, 5\" }}]\n";
    let tree = parse(text).valid().unwrap();
    let mut editor = Editor::new(&tree).unwrap();
    editor
        .set(0, &"a".parse().unwrap(), "2", SetOptions::default())
        .unwrap();
    assert_eq!(editor.text(), text.replace("a: 1", "a: 2"));
    assert!(tree.find(0, &"b[1]".parse().unwrap()).is_err());
}

#[test]
fn values_without_an_action_can_be_read() {
    for (text, document, path, expected) in [
        (HELM, 0, "kind", "Deployment"),
        (HELM, 0, "metadata.labels.tier", "front"),
        (HELM, 0, "metadata.annotations.checksum", "'abc'"),
        (HELM, 0, "spec.paused", "false"),
        (HELM, 0, "spec.strategy", "type: Recreate\n"),
        (HELM, 0, "spec.template.spec.containers[0].image", "\"nginx:1.25\""),
        (HELM, 0, "spec.template.spec.containers[0].args[1]", "\"80\""),
        (HELM, 0, "spec.template.spec.containers[0].command", "- run\n"),
        (HELM, 0, "spec.template.spec.volumes[1]", "name: text\n"),
        (HELM, 1, "kind", "ConfigMap"),
        (HELM, 1, "data.\"fixed.txt\"", "|\n  first\n  second\n"),
        (HELM, 1, "data.last", "|-\n  end\n"),
        (JINJA, 0, "users[0].shell", "/bin/bash"),
        (JINJA, 0, "port", "80"),
    ] {
        let shown = parse(text).valid().and_then(|tree| tree.get(document, &path.parse()?));
        let shown = shown.unwrap_or_else(|problem| panic!("{path}: {problem}"));
        assert_eq!(shown.text, expected, "{path}");
    }
}

#[test]
fn what_only_the_template_knows_is_refused() {
    for (text, document, path, expected) in [
        (
            HELM,
            0,
            "",
            "the document: the template action {{- /* a chart of {{ nobody }} */}} on line 1 belongs to this value",
        ),
        (
            HELM,
            0,
            "metadata.name",
            "metadata.name: the template action {{ include \"web.name\" . }} on line 10 belongs",
        ),
        (HELM, 0, "metadata.labels", "on line 11"),
        (
            HELM,
            0,
            "metadata.annotations",
            "on line 15 can add something to this value",
        ),
        (
            HELM,
            0,
            "spec.replicas",
            "appears twice, on line 18 and on line 20, and only the template decides",
        ),
        (HELM, 0, "spec.selector", "on line 26"),
        (
            HELM,
            0,
            "spec.template.spec.containers[0].args",
            "{{ .Values.port }} on line 34",
        ),
        (HELM, 0, "spec.template.spec.containers[0].args[2]", "on line 34"),
        (HELM, 0, "spec.template.spec.containers[0].env", "on line 36"),
        (HELM, 0, "spec.template.spec.containers[0].resources", "on line 40"),
        (HELM, 1, "data.\"mixed.txt\"", "{{- if .Values.x }} on line 58"),
        (HELM, 1, "data.\"open.txt\"", "on line 63"),
        (
            "a: &x\n{{ include \"x\" . }}\nb: 1\n",
            0,
            "a",
            "on line 2 can add something to this value",
        ),
        (
            "a:\n  !x\n  {{- include \"x\" . }}\nb: 1\n",
            0,
            "a",
            "on line 3 can add something to this value",
        ),
        (
            HELM,
            0,
            "spec.template.spec.containers[0].resources.limits",
            "resources: the template action {{ toYaml .Values.resources | indent 12 }} on line 40",
        ),
        (
            JINJA,
            0,
            "users[0].name.first",
            "users[0].name: the template action {{ user.name }} on line 4",
        ),
        (JINJA, 0, "users", "on line 3"),
        (JINJA, 0, "users[0].name", "on line 4"),
        (JINJA, 0, "level", "on line 9 and on line 11"),
        (JINJA, 0, "title", "on line 13"),
    ] {
        let tree = parse(text).valid().unwrap_or_else(|problem| panic!("{problem}"));
        let path = path.parse().unwrap_or_else(|problem| panic!("{problem}"));
        let read = tree.get(document, &path).map(|shown| shown.text);
        let shown = tree.edit_text(document, &path);
        let edited = Editor::new(&tree).and_then(|mut editor| {
            editor.replace(document, &path, "1\n")?;
            Ok(editor.text().to_string())
        });
        let deleted = Editor::new(&tree).and_then(|mut editor| {
            editor.delete(document, &path)?;
            Ok(editor.text().to_string())
        });
        for (what, result) in [
            ("get", read),
            ("set", set(text, document, &path.to_string(), "1")),
            ("show", shown),
            ("replace", edited),
        ] {
            let problem = result.err().unwrap_or_else(|| panic!("{what} {path} is accepted"));
            assert!(problem.message.contains(expected), "{what} {path}: {problem}");
        }
        assert!(deleted.is_err(), "{path} can be deleted");
    }
}

#[test]
fn a_change_leaves_every_action_as_it_is() {
    for ending in ["\n", "\r\n"] {
        for (text, document, path, value, before, after) in [
            (HELM, 0, "spec.paused", "true", "paused: false ", "paused: true "),
            (HELM, 0, "metadata.annotations.checksum", "def", "'abc'", "'def'"),
            (
                HELM,
                0,
                "spec.template.spec.containers[0].image",
                "nginx:1.29",
                "nginx:1.25",
                "nginx:1.29",
            ),
            (
                HELM,
                0,
                "spec.template.spec.containers[0].args[1]",
                "\"8080\"",
                "\"80\"",
                "\"8080\"",
            ),
            (
                HELM,
                0,
                "spec.template.spec.containers[0].command[0]",
                "stop",
                "- run",
                "- stop",
            ),
            (
                HELM,
                0,
                "spec.strategy",
                "{type: RollingUpdate}",
                "\n    type: Recreate",
                " {type: RollingUpdate}",
            ),
            (
                HELM,
                0,
                "spec.strategy.type",
                "a: 1\nb: 2",
                "type: Recreate",
                "type:\n      a: 1\n      b: 2",
            ),
            (
                HELM,
                0,
                "spec.template.spec.volumes[0].emptyDir",
                "{}",
                "emptyDir:",
                "emptyDir: {}",
            ),
            (
                HELM,
                1,
                "data.\"fixed.txt\"",
                "|\n  new\n",
                "|\n    first\n    second\n{{- if .Values.more",
                "|\n    new\n{{- if .Values.more",
            ),
            (HELM, 1, "data.last", "done", "|-\n    end", "done"),
            (JINJA, 0, "port", "8080", "port: 80", "port: 8080"),
            (JINJA, 0, "users[0].shell", "/bin/zsh", "/bin/bash", "/bin/zsh"),
        ] {
            let with_ending = |text: &str| text.replace('\n', ending);
            let found = set(&with_ending(text), document, path, value);
            let found = found.unwrap_or_else(|problem| panic!("{path}: {problem}"));
            assert_eq!(found, with_ending(&text.replacen(before, after, 1)), "{path}");
        }
    }
}

/// The second branch is a list, so adding or removing keys would break it.
#[test]
fn a_branch_of_another_shape_is_never_damaged() {
    let text = "spec:\n  {{- if .x }}\n  a: 1\n  {{- else }}\n  - b\n  {{- end }}\nend: 1\n";
    assert_eq!(set(text, 0, "spec.a", "2").unwrap(), text.replace("a: 1", "a: 2"));
    assert_eq!(set(text, 0, "end", "2").unwrap(), text.replace("end: 1", "end: 2"));
    for path in ["spec", "spec.c"] {
        assert_eq!(set(text, 0, path, "2").unwrap_err().code, "template-action", "{path}");
    }
    let tree = parse(text);
    let deleted = Editor::new(&tree).and_then(|mut editor| editor.delete(0, &"spec.a".parse()?).map(drop));
    assert_eq!(deleted.unwrap_err().code, "template-action");
}

#[test]
fn new_actions_are_refused() {
    let text = "{{- if .x }}\na: 1\nb: {c: 1}\n{{ include \"more\" . }}\n{{- end }}\n";
    for value in [
        "{{ .Values.x }}",
        "\"{{ .Values.x }}\"",
        "x # {{ .Values.x }}",
        "'{% if x %}'",
    ] {
        let problem = set(text, 0, "a", value)
            .err()
            .unwrap_or_else(|| panic!("{value} is accepted"));
        assert!(
            problem.message.contains("which would start a new template action"),
            "{value}: {problem}"
        );
    }
    // the output of the action after it would join a map or block text, but not a closed value
    for value in ["x: 1", "|\n  x"] {
        let problem = set(text, 0, "b", value)
            .err()
            .unwrap_or_else(|| panic!("{value} is accepted"));
        assert!(
            problem.message.contains("{{ include \"more\" . }} on line 4"),
            "{value}: {problem}"
        );
    }
    assert_eq!(set(text, 0, "b", "[x]"), Ok(text.replace("{c: 1}", "[x]")));
    assert_eq!(set(text, 0, "b.c", "'{#'"), Ok(text.replace("c: 1", "c: '{#'")));
}

#[test]
fn a_new_key_needs_a_place_that_can_be_read() {
    let add = |text: &str, path: &str| -> Result<String> {
        let tree = parse(text).valid()?;
        let pointer = format!("/{}", path.replace('.', "/"));
        let patch = format!("[{{op: add, path: {pointer}, value: 9}}]");
        Ok(Editor::new(&tree)?.patch(0, &patch)?.text().to_string())
    };
    let definition = "{{ define \"x\" }}\nb: 2\n{{ x }}\n  d: 1\n{{ end }}\n";
    for (text, path, expected) in [
        (definition, "b", "the definition around line 4 cannot be read"),
        ("a: {{ x }}\n", "a.c", "the template action {{ x }} on line 1"),
        ("- {{ x }}\n", "[0].c", "the template action {{ x }} on line 1"),
        (
            "{{ include \"x\" . }}\n",
            "b",
            "the template action {{ include \"x\" . }} on line 1",
        ),
        (
            "# c\n{{- include \"x\" . }}\n",
            "b",
            "the template action {{- include \"x\" . }} on line 2",
        ),
    ] {
        for changed in [set(text, 0, path, "9"), add(text, &path.replace("[0]", "0"))] {
            let problem = changed.err().unwrap_or_else(|| panic!("{text:?} is changed"));
            assert!(problem.message.contains(expected), "{text:?}: {problem}");
        }
    }
    let tree = parse(definition).valid().unwrap();
    let problem = tree.find(0, &"b".parse().unwrap()).unwrap_err();
    assert!(
        problem.message.starts_with("the definition around line 4 "),
        "{problem}"
    );
    for text in [
        "{{/* a: b: c */}}\n",
        "{{- if .x }}\n{{- end }}\n",
        "{{ define \"x\" }}{{ end }}\n",
    ] {
        assert_eq!(set(text, 0, "b", "9"), Ok(format!("{text}b: 9\n")));
    }
}

#[test]
fn a_change_never_starts_an_action() {
    let delete = |text: &str, path: &str| -> Result<String> {
        let tree = parse(text).valid()?;
        let mut editor = Editor::new(&tree)?;
        editor.delete(0, &path.parse()?)?;
        Ok(editor.finish()?.text)
    };
    for (text, expected) in [
        (
            "{a: 1, {% if x %}b: 2{% endif %}, c: 3}\n",
            "{ {% if x %}b: 2{% endif %}, c: 3}\n",
        ),
        ("{a: 1, {{ x }}: 2, b: 3}\n", "{ {{ x }}: 2, b: 3}\n"),
    ] {
        assert_eq!(delete(text, "a"), Ok(expected.into()));
    }
    let text = "a: {{ x }}y\nb: [1]\n";
    assert_eq!(
        set(text, 0, "b[0]", "? {c: 1}\n: 2"),
        Ok(text.replace("[1]", "[{ {c: 1}: 2}]"))
    );
}

#[test]
fn a_parser_without_templates_does_not_judge_them() {
    let text = "a: 1\n---\nb{{\n---\n\t: c}}\n";
    let changed = set(text, 0, "a", "2").unwrap_or_else(|problem| panic!("{problem}"));
    assert_eq!(changed, text.replace('1', "2"));
}

#[test]
fn a_template_can_be_edited_but_not_taken_apart() {
    let tree = parse(HELM).valid().unwrap_or_else(|problem| panic!("{problem}"));
    let path = "spec.template.spec.containers[0].command".parse().unwrap_or_default();
    assert_eq!(tree.edit_text(0, &path), Ok("- run\n".to_string()));
    let changed = Editor::new(&tree).and_then(|mut editor| {
        editor.replace(0, &path, "- run\n# again\n- stop\n")?;
        Ok(editor.finish()?.text)
    });
    let expected = HELM.replace("- run\n", "- run\n            # again\n            - stop\n");
    assert_eq!(changed, Ok(expected));
    // the comment next to this value has an action, the value has none
    let problem = tree.edit_text(0, &"spec.paused".parse().unwrap_or_default()).err();
    assert!(problem.is_some_and(|problem| problem.message.contains("on line 22 is in a comment of this value")));
    let problem = tree.plan_split(&SplitOptions::default()).err();
    assert!(problem.is_some_and(|problem| problem.message.contains("stays in one piece")));
}

#[test]
fn a_template_comes_back_from_a_combined_text() {
    let files = [
        File::yaml("a.yaml", HELM),
        File::yaml("b.yml", "x: 1\n"),
        File::yaml("c.yml", JINJA),
    ];
    let combined = combine(&files).unwrap_or_else(|problem| panic!("{problem}"));
    let tree = parse(&combined.text)
        .valid()
        .unwrap_or_else(|problem| panic!("{problem}"));
    let plan = tree
        .plan_split(&SplitOptions::default())
        .unwrap_or_else(|problem| panic!("{problem}"));
    for (planned, file) in plan.files().iter().zip(&files) {
        assert_eq!((&planned.name, &planned.part.text), (&file.name, &file.text));
    }
}
