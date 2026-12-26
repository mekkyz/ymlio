# Change values in Helm and Jinja templates

`confq get`, `set` and `edit` work in a template too, although lines such as `{{- if .Values.enabled }}` are not valid YAML.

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
$ confq get deployment.yaml spec.strategy.type
Recreate
$ confq set deployment.yaml spec.revisionHistoryLimit 3
note: deployment.yaml: this is a template, so only one of the two parsers could check the change
changed deployment.yaml (1 line changed, 15 stay exactly as they are)
$ grep revisionHistoryLimit deployment.yaml
  revisionHistoryLimit: 3   # enough to go back
```

In most charts the version of an image is in `values.yaml`, and it is easier to [change it there](image-versions.md#helm-and-kustomize).

If you name a folder, `set` leaves out templates with lines such as `{{- if }}`. It names them, but the exit code is still 0, so change
each of them by its own name, as here. There you need the path of one value. A path with `[*]` is refused, because only the running
template knows all entries.

## What confq refuses

confq does not run the template, so it cannot know what an action writes. It leaves a value with an action in it alone:

```console
$ confq get deployment.yaml metadata.labels
error: deployment.yaml: metadata.labels: the template action {{- include "web.labels" . | nindent 4 }} on line 6 belongs to this value, so only the template decides what it is

  tip: change the template itself
$ confq set deployment.yaml metadata.name web
error: deployment.yaml: metadata.name: the template action {{ .Release.Name }} on line 5 belongs to this value, so only the template decides what it is

  tip: change the template itself
```

The same goes for a key that appears twice, as with `if` and `else`:

```console
$ confq get deployment.yaml spec.replicas
error: deployment.yaml: the key spec.replicas appears twice, on line 9 and on line 11, and only the template decides which one counts

  tip: change it in the template yourself
```

In a template with such lines, you cannot write a new action with `set`, and `split` does not take it apart, because a cut could separate an
`if` from its `end`:

```console
$ confq set deployment.yaml spec.strategy.type '{{ .Values.strategy }}'
error: deployment.yaml: the new value has {{ in it, which would start a new template action

  tip: write it into the template yourself
$ confq split deployment.yaml -o parts
error: deployment.yaml: this is a template and stays in one piece, because a cut could leave an if or a range without its end

  tip: split what the template produces
```

`confq rename` also gives a key another name if its value is an action, such as `image` in `image: {{ .Values.image }}`. It stops if the
action is in the key. A key that is there twice, such as in `if` and in `else`, needs its line: `confq rename deployment.yaml:9 tag`. The
second one cannot get the same name, so change that one in an editor.

`[0]` is the first item of a list as you see it in the template. If there is an `if` or a `range` around it, the first item of the result
can be another one.

A file for Ruby on Rails with a line such as `<% if %>` cannot be read at all. `<%= %>` as a value, as in most `database.yml` files, is a
normal text for confq.

## Check what the template produces

`confq lint` names the first line of a template that is probably a mistake, such as one with a tab, one space too few or a missing colon. It
also looks at the lines that your values turn off. It is a [note, not a finding](lint.md#templates), because only the running template can
tell for sure:

<!-- file: service.yaml -->
```yaml
kind: Service
spec:
  type: {{ .Values.service.type }}
  {{- if .Values.service.nodePort }}
    nodePort: {{ .Values.service.nodePort }}
  {{- end }}
```

```console
$ confq lint service.yaml
note: service.yaml: template, not everything is checked (line 4 only becomes YAML when the template runs)
note: service.yaml:5:5: probably a mistake: this line has 4 spaces, so it is read as a part of the value on line 3. Use 2 spaces, like the keys before it, because the text of every branch has to fit the text around it. This is a template, so only its result can tell for sure.
no findings in 0 files
```

It also has notes about values such as `no` without quotes, and about a key that is twice in one map. What an action writes is not
checked. Let Helm fill it in and check the result. The `-` stands for standard input:

<!-- not run: needs Helm and a chart -->
```sh
helm template . | confq lint -
```

---

Next: [compare what two versions of a chart produce](diff.md#two-versions-of-a-chart)
