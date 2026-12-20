# Template files

Files of Helm, Jinja and other Go templates are often not valid YAML, because lines such as `{{- if .Values.enabled }}` stand between the
values. `ymlio get`, `set` and `edit` work on them anyway, as long as the value itself has no template action in it.

<!-- file: deployment.yaml -->
```yaml
{{- if .Values.enabled }}
apiVersion: apps/v1
kind: Deployment
metadata:
  name: {{ .Release.Name }}-web
  labels: {{- include "web.labels" . | nindent 4 }}
spec:
  {{- if .Values.autoscaling }}
  replicas: 1
  {{- else }}
  replicas: {{ .Values.replicas }}
  {{- end }}
  revisionHistoryLimit: 5   # enough to go back
  strategy:
    type: Recreate
{{- end }}
```

```console
$ ymlio get deployment.yaml spec.strategy.type
Recreate
$ ymlio set deployment.yaml spec.revisionHistoryLimit 3
note: deployment.yaml: this is a template, so only one of the two parsers could check the change
changed deployment.yaml (1 line changed, 15 stay exactly as they are)
$ grep revisionHistoryLimit deployment.yaml
  revisionHistoryLimit: 3   # enough to go back
```

## What ymlio refuses

ymlio does not run the template, so it does not know what an action writes. If it cannot be sure, it stops and says why. The file
stays as it is.

A value with an action in it, or with one behind it that can add lines to it:

```console
$ ymlio get deployment.yaml metadata.labels
error: deployment.yaml: metadata.labels: the template action {{- include "web.labels" . | nindent 4 }} on line 6 belongs to this value, so only the template decides what it is

  tip: change the template itself
$ ymlio set deployment.yaml metadata.name web
error: deployment.yaml: metadata.name: the template action {{ .Release.Name }} on line 5 belongs to this value, so only the template decides what it is

  tip: change the template itself
```

A key that is there twice, which is usual with `if` and `else`:

```console
$ ymlio get deployment.yaml spec.replicas
error: deployment.yaml: the key spec.replicas is there twice, on line 9 and on line 11, and only the template decides which one counts

  tip: change it in the template yourself
```

A new value with an action in it:

```console
$ ymlio set deployment.yaml spec.strategy.type '{{ .Values.strategy }}'
error: deployment.yaml: the new value has {{ in it, which would start a new template action

  tip: write it into the template yourself
```

`split`, because a cut could take an `if` apart from its `end`:

```console
$ ymlio split deployment.yaml -o parts
error: deployment.yaml: this is a template and stays in one piece, because a cut could leave an if or a range without its end

  tip: split what the template produces
```

## Good to know

- A file that is valid YAML is read as normal YAML, also if it has `{{ }}` in some values. A value that is only `{{ name }}` without
  quotes counts as an action there too, so `set` does not replace it by accident.
- After every change ymlio compares all actions with the ones before. They have to be the same, word by word and in the same order.
- `[0]` counts the items of a list as they stand in the file. With an `if` or a `range` around an item, the result of the template can
  have another number of them.
- `ymlio combine` keeps a template as a text below `__RAW`. `ymlio split` gives it back byte for byte.
- `ymlio lint` names templates and does not check them. `helm template . | ymlio lint -` checks what they produce.
- An action that has no end (`}}`), a template whose indentation only fits after it has run, and templates with `<% %>` cannot be
  read. ymlio says so and shows no possible repair, because that could break what the template produces.
