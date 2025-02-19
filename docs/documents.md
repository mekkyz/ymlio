# Split a Kubernetes YAML file into multiple files

`ymlio split` writes each object of a Kubernetes manifest into its own file, and `ymlio combine` puts the files back into it.

In YAML, the text between two `---` lines is called a document, and here each document is one object. If you only want to change one of
them, you can also [leave the file in one piece](#change-one-document). Other programs [can split too](#other-programs-that-split).

<!-- file: k8s.yml -->
```yaml
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
spec:
  replicas: 1 # enough for now
---
apiVersion: apps/v1
kind: Deployment
metadata:
  name: worker
spec:
  replicas: 2
---
apiVersion: v1
kind: Service
metadata:
  name: web
spec:
  type: ClusterIP
```

## One file for each object

```console
$ ymlio split k8s.yml -o k8s
created k8s/deployment-web.yml
created k8s/deployment-worker.yml
created k8s/service-web.yml
the way back: ymlio combine k8s --into k8s.yml
$ ymlio set k8s/service-web.yml spec.type NodePort
changed k8s/service-web.yml (1 line changed, 5 stay exactly as they are)
$ ymlio combine k8s --into k8s.yml
replaced: document 3 (line 15) with k8s/service-web.yml
changed k8s.yml (1 line changed, 19 stay exactly as they are)
```

If you only want to apply the parts, you do not have to put them back, because `kubectl apply -f k8s/` reads a whole folder. If the parts
and the file stay side by side, read [what happens when somebody changes the file](way-back.md#the-parts-win) and
[what happens when a part is deleted](way-back.md#new-renamed-and-deleted-parts).

## Other names for the files

`--name` takes a pattern. It knows `{kind}`, `{name}`, `{namespace}`, `{key}` and `{index}`, and any path in the object, such as
`{metadata.labels.app}`. `{kind}` becomes lower case, a name stays as it is. A `/` in the pattern makes folders, and then `kubectl` needs
`-R` to read them:

```console
$ ymlio split k8s.yml -o objects --name '{metadata.name}/{kind}.yml'
created objects/web/deployment.yml
created objects/worker/deployment.yml
created objects/web/service.yml
the way back: ymlio combine objects --into k8s.yml --name '{metadata.name}/{kind}.yml'
```

Give `check` and `combine` the same `--name`. If two objects would get the same name, ymlio writes nothing and says which ones. With
`{index}`, the number of the document, every name is different:

```console
$ ymlio split k8s.yml -o numbered --name '{kind}.yml'
error: k8s.yml: line 1 and line 8 give the same file deployment.yml

  tip: change one of the keys or use a name pattern with more parts, such as {namespace}/{kind}-{name}.yml
$ ymlio split k8s.yml -o numbered --name '{index}-{kind}.yml'
created numbered/1-deployment.yml
created numbered/2-deployment.yml
created numbered/3-service.yml
the way back: ymlio combine numbered --into k8s.yml --name '{index}-{kind}.yml'
```

## A new manifest from single files

If there is no `k8s.yml` to put the parts back into, `--documents` makes a new one, with `---` between the objects. `-o web.yml` writes it
into a file, and with `--stdout` you can send it straight to `kubectl apply -f -`:

```console
$ ymlio combine objects/web --documents --stdout | grep -e --- -e kind
kind: Deployment
---
kind: Service
```

## One object, or a list from kubectl

A file with a single object has no `---`, so ymlio takes it for a normal YAML file and makes a file of each key. A chart that renders only
one object is such a case. Here `service.yml` has only the Service from above. `--by document` tells ymlio what you want:

<!-- run
ymlio get k8s.yml '' --document 3 > service.yml
-->
```console
$ ymlio split service.yml -o parts --dry-run
create     parts/apiVersion.yml
create     parts/kind.yml
create     parts/metadata.yml
create     parts/spec.yml
$ ymlio split service.yml -o parts --by document
created parts/service-web.yml
the way back: ymlio combine parts --into service.yml --by document
```

`kubectl get deployments -o yaml` prints one object too, with all the others in a list called `items`. In short:

<!-- file: list.yml -->
```yaml
apiVersion: v1
kind: List
items:
  - kind: Deployment
    metadata: {name: web}
  - kind: Deployment
    metadata: {name: worker}
```

Take the list apart:

```console
$ ymlio split list.yml -o deployments --at items --name '{metadata.name}.yml'
created deployments/web.yml
created deployments/worker.yml
the way back: ymlio combine deployments --into list.yml --at items --name '{metadata.name}.yml'
```

## Other programs that split

If you do not want to put the files back, one of these can be enough:

- [kubectl-slice](https://github.com/patrickdappollonio/kubectl-slice) is made for Kubernetes: `kubectl-slice -f k8s.yml -o k8s`. It can
  leave out objects by kind and name.
- [yq](https://github.com/mikefarah/yq) takes the name from an expression: `yq -s '.kind + "-" + .metadata.name' k8s.yml`. It
  [removes most blank lines](yq-blank-lines.md), and if two objects get the same name, only the last one is left.
- `helm template . --output-dir k8s` writes one file for each template of a chart, without any other program. A template with three objects
  stays one file.
- `csplit -z k8s.yml '/^---/' '{*}'` is there on nearly every Linux. The files are called `xx00`, `xx01` and so on, and `cat xx*` joins them
  again. For more than 100 objects add `-n 3`, or the order is wrong.

## Change one document

If only one document has the path, `get`, `set` and `edit` use that one. If several have it, ymlio lists them and changes nothing:

```console
$ ymlio get k8s.yml spec.type
NodePort
$ ymlio set k8s.yml spec.replicas 3
error: k8s.yml: 2 documents have this path, choose one with --document:
  1   Deployment/web     line 6
  2   Deployment/worker  line 13

  tip: ymlio set k8s.yml spec.replicas 3 --document Deployment/web
```

`--document` picks one by kind and name, or by its number. `--all-documents` changes every document that has the path. A path with `[*]`
or `[**]` does not need this flag, because it is always about all documents:

```console
$ ymlio set k8s.yml spec.replicas 3 --document Deployment/web
changed k8s.yml (1 line changed, 19 stay exactly as they are)
$ ymlio get k8s.yml spec.replicas --document 1
3
$ ymlio set k8s.yml spec.replicas 0 --all-documents
k8s.yml:6   spec.replicas  changed
k8s.yml:13  spec.replicas  changed
changed k8s.yml (2 lines changed, 18 stay exactly as they are)
```

`--where` picks documents by a value in them, also [in many files at once](changing-values.md#in-many-files-at-once):

```console
$ ymlio set k8s.yml spec.replicas 2 --where kind=Deployment --where metadata.name=web --dry-run
--- k8s.yml
+++ k8s.yml (changed)
@@ -3,7 +3,7 @@
 metadata:
   name: web
 spec:
-  replicas: 0 # enough for now
+  replicas: 2 # enough for now
 ---
 apiVersion: apps/v1
 kind: Deployment
dry run, nothing was written (1 line changed, 19 stay exactly as they are)
```

`--where` compares texts, so `--where spec.replicas=1` finds the number `1` and also `"1"` in quotes. `--where spec.replicas` picks the
documents that have this key, `--without spec.replicas` those that do not, and `--without kind=Deployment` those of another kind.

## Delete an object

`ymlio delete` removes keys and items, but no whole document. Take the file apart, remove the part, and put the rest back:

```console
$ ymlio split k8s.yml -o apart
created apart/deployment-web.yml
created apart/deployment-worker.yml
created apart/service-web.yml
the way back: ymlio combine apart --into k8s.yml
$ rm apart/service-web.yml
$ ymlio combine apart --into k8s.yml --delete
removed: document 3 (line 15), because apart/service-web.yml is gone
changed k8s.yml (7 lines removed, 13 stay exactly as they are)
```

---

Next: [update an image version from a script](image-versions.md)
