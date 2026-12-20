# Files with several documents

A YAML file can have several documents with `---` between them, which is common for Kubernetes.

<!-- file: k8s.yml -->
```yaml
kind: Deployment
metadata:
  name: web
spec:
  replicas: 1
---
kind: Deployment
metadata:
  name: worker
spec:
  replicas: 2
---
kind: Service
metadata:
  name: web
spec:
  type: ClusterIP
```

If only one document has the path, `get`, `set` and `edit` use that one:

```console
$ ymlio get k8s.yml spec.type
ClusterIP
```

If several have it, ymlio lists them and changes nothing:

```console
$ ymlio set k8s.yml spec.replicas 3
error: k8s.yml: 2 documents have this path, choose one with --document:
  1   Deployment/web     line 1
  2   Deployment/worker  line 7

  tip: ymlio set k8s.yml spec.replicas 3 --document Deployment/web
```

`--document` picks one by kind and name, or by number, starting with 1:

```console
$ ymlio set k8s.yml spec.replicas 3 --document Deployment/web
changed k8s.yml (1 line changed, 16 stay exactly as they are)
$ ymlio get k8s.yml spec.replicas --document 1
3
```

`--all-documents` changes every document that has the path:

```console
$ ymlio set k8s.yml spec.replicas 0 --all-documents
changed k8s.yml (2 lines changed, 15 stay exactly as they are)
$ grep replicas k8s.yml
  replicas: 0
  replicas: 0
```

`--where` picks documents by a value in them, also in many files at once:

```console
$ ymlio set k8s.yml spec.replicas 2 --where kind=Deployment --where metadata.name=web --dry-run
--- k8s.yml
+++ k8s.yml (changed)
@@ -2,7 +2,7 @@
 metadata:
   name: web
 spec:
-  replicas: 0
+  replicas: 2
 ---
 kind: Deployment
 metadata:
this is only a trial, nothing was written (1 line changed, 16 stay exactly as they are)
```

## One file for each document

`split` names Kubernetes objects `kind-name.yml` and others `document-1.yml`. `--name` takes a pattern with paths in it, and the names
become lower case:

```console
$ ymlio split k8s.yml -o k8s --name '{metadata.name}/{kind}.yml'
created k8s/web/deployment.yml
created k8s/worker/deployment.yml
created k8s/web/service.yml
the way back: ymlio combine k8s --into k8s.yml --name '{metadata.name}/{kind}.yml'
$ ymlio set k8s/web/service.yml spec.type NodePort
changed k8s/web/service.yml (1 line changed, 4 stay exactly as they are)
$ ymlio combine k8s --into k8s.yml --name '{metadata.name}/{kind}.yml'
replaced: document 3 (line 13) with k8s/web/service.yml
changed k8s.yml (1 line changed, 16 stay exactly as they are)
```

Without the old file, `--documents` writes a new one with `---` between the parts:

```console
$ ymlio combine k8s/web --documents --stdout
kind: Deployment
metadata:
  name: web
spec:
  replicas: 0
---
kind: Service
metadata:
  name: web
spec:
  type: NodePort
```
