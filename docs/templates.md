# Change values in Helm and Jinja templates

`ymlio get`, `set` and `edit` work in a template too, although lines such as `{{- if .Values.enabled }}` are not valid YAML.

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

In most charts the version of an image is in `values.yaml`, and it is easier to [change it there](image-versions.md#helm-and-kustomize).

If you name a folder, `set` leaves out templates with lines such as `{{- if }}`. It names them, but the exit code is still 0, so change
each of them by its own name, as here. There you need the path of one value. A path with `[*]` is refused, because only the running
template knows all entries.

## What ymlio refuses

ymlio does not run the template, so it cannot know what an action writes. It leaves a value with an action in it alone:

```console
$ ymlio get deployment.yaml metadata.labels
error: deployment.yaml: metadata.labels: the template action {{- include "web.labels" . | nindent 4 }} on line 6 belongs to this value, so only the template decides what it is

  tip: change the template itself
$ ymlio set deployment.yaml metadata.name web
error: deployment.yaml: metadata.name: the template action {{ .Release.Name }} on line 5 belongs to this value, so only the template decides what it is

  tip: change the template itself
```

The same goes for a key that appears twice, as with `if` and `else`:

```console
$ ymlio get deployment.yaml spec.replicas
error: deployment.yaml: the key spec.replicas appears twice, on line 9 and on line 11, and only the template decides which one counts

  tip: change it in the template yourself
```

You cannot write a new action with `set`, and `split` does not take a template apart, because a cut could separate an `if` from its
`end`:

```console
$ ymlio set deployment.yaml spec.strategy.type '{{ .Values.strategy }}'
error: deployment.yaml: the new value has {{ in it, which would start a new template action

  tip: write it into the template yourself
$ ymlio split deployment.yaml -o parts
error: deployment.yaml: this is a template and stays in one piece, because a cut could leave an if or a range without its end

  tip: split what the template produces
```

`ymlio rename` also gives a key another name if its value is an action, such as `image` in `image: {{ .Values.image }}`. It stops if the
action is in the key. A key that is there twice, such as in `if` and in `else`, needs its line: `ymlio rename deployment.yaml:9 tag`. The
second one cannot get the same name, so change that one in an editor.

`[0]` is the first item of a list as you see it in the template. If there is an `if` or a `range` around it, the first item of the result
can be another one.

A file for Ruby on Rails with a line such as `<% if %>` cannot be read at all. `<%= %>` as a value, as in most `database.yml` files, is a
normal text for ymlio.

## Check what the template produces

In a template, `ymlio lint` only reports a merge conflict that git left, and a missing quote above the first line such as `{{- if }}`. Let
Helm fill it in and check the result. The `-` stands for standard input:

<!-- not run: needs Helm and a chart -->
```sh
helm template . | ymlio lint -
```

---

Next: [compare what two versions of a chart produce](diff.md#two-versions-of-a-chart)
