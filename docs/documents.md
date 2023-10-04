# Split a Kubernetes manifest with many documents

`ymlio split` writes every document of a manifest, the parts between the `---` lines, into its own file. `ymlio combine` puts them back.
You can also leave the file in one piece and change one of its documents.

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

## One file for each document

Kubernetes objects are called `kind-name.yml`, other documents `document-1.yml`:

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

`--name` takes a pattern with paths in it. The names become lower case:

```console
$ ymlio split k8s.yml -o objects --name '{metadata.name}/{kind}.yml'
created objects/web/deployment.yml
created objects/worker/deployment.yml
created objects/web/service.yml
the way back: ymlio combine objects --into k8s.yml --name '{metadata.name}/{kind}.yml'
```

Use the same `--name` for the way back. [More about the way back](way-back.md#rules), such as new and deleted parts.

Without the old file, `--documents` writes a new one with `---` between the parts:

```console
$ ymlio combine objects/web --documents --stdout
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
spec:
  replicas: 1 # enough for now
---
apiVersion: v1
kind: Service
metadata:
  name: web
spec:
  type: NodePort
```

`kubectl get deployments -o yaml` prints one document with a list. `ymlio split - --at items` makes a file of each item.

## Change one document

If only one document has the path, `get`, `set` and `edit` use that one. If several have it, ymlio lists them and changes nothing:

```console
$ ymlio get k8s.yml spec.type
NodePort
$ ymlio set k8s.yml spec.replicas 3
error: k8s.yml: 2 documents have this path, choose one with --document:
  1   Deployment/web     line 1
  2   Deployment/worker  line 8

  tip: ymlio set k8s.yml spec.replicas 3 --document Deployment/web
```

`--document` picks one by kind and name, or by number, starting with 1. `--all-documents` changes every document that has the path:

```console
$ ymlio set k8s.yml spec.replicas 3 --document Deployment/web
changed k8s.yml (1 line changed, 19 stay exactly as they are)
$ ymlio get k8s.yml spec.replicas --document 1
3
$ ymlio set k8s.yml spec.replicas 0 --all-documents
changed k8s.yml (2 lines changed, 18 stay exactly as they are)
```

`--where` picks documents by a value in them, also in many files at once:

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

## Other ways

- If you only want to apply the parts, you do not have to put them back: `kubectl apply -f k8s/` reads a whole folder.
- [kubectl-slice](https://github.com/patrickdappollonio/kubectl-slice) can pick objects by kind and name while it splits.
- [Kustomize](https://kustomize.io) and Helm are made for the same objects with different values, such as test and production.
