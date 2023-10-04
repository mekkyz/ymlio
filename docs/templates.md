# Change values in Helm and Jinja templates

A Helm or Jinja template is usually not valid YAML, because of lines such as `{{- if .Values.enabled }}`. `ymlio get`, `set` and `edit`
work anyway, as long as there is no template action in the value itself.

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

ymlio does not run the template, so it does not know what an action writes. If it is not sure, it stops and says why.

A value with an action in it, or with one after it that can add lines:

```console
$ ymlio get deployment.yaml metadata.labels
error: deployment.yaml: metadata.labels: the template action {{- include "web.labels" . | nindent 4 }} on line 6 belongs to this value, so only the template decides what it is

  tip: change the template itself
$ ymlio set deployment.yaml metadata.name web
error: deployment.yaml: metadata.name: the template action {{ .Release.Name }} on line 5 belongs to this value, so only the template decides what it is

  tip: change the template itself
```

A key that appears twice, as with `if` and `else`:

```console
$ ymlio get deployment.yaml spec.replicas
error: deployment.yaml: the key spec.replicas appears twice, on line 9 and on line 11, and only the template decides which one counts

  tip: change it in the template yourself
```

A new value with an action in it:

```console
$ ymlio set deployment.yaml spec.strategy.type '{{ .Values.strategy }}'
error: deployment.yaml: the new value has {{ in it, which would start a new template action

  tip: write it into the template yourself
```

`split`, because it could separate an `if` from its `end`:

```console
$ ymlio split deployment.yaml -o parts
error: deployment.yaml: this is a template and stays in one piece, because a cut could leave an if or a range without its end

  tip: split what the template produces
```

## Good to know

- A file that is valid YAML is read as normal YAML, even with `{{ }}` in some values. Only a value that is just `{{ name }}` without
  quotes still counts as an action.
- `[0]` counts the items as they are in the file. An `if` or a `range` around them can change how many the template produces.
- `ymlio combine` keeps a template as a text below `__RAW`, and `ymlio split` writes it back byte for byte.
- `ymlio lint` does not check templates. Check what they produce: `helm template . | ymlio lint -`.
- ymlio cannot read templates with `<% %>`, with an action that is never closed, or with indentation that only fits after the template
  has run. It says so and shows no repair.
