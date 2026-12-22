# Update an image tag in YAML from a script or GitHub Actions

`ymlio set` writes the new tag of an image into your manifests and leaves every other line alone, with its comments.

<!-- run
mkdir -p k8s/web k8s/cart chart
cat > compose.yml <<'Y'
services:
  web:
    image: ghcr.io/shop/web:1.9.2 # set by the release
    ports: ["8080:80"]
Y
cat > k8s/web/deployment.yaml <<'Y'
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
spec:
  template:
    spec:
      containers:
        - name: web
          image: ghcr.io/shop/web:1.9.2   # set by the release
        - name: log
          image: fluent/fluent-bit:3.1.0
Y
cat > k8s/cart/all.yaml <<'Y'
apiVersion: apps/v1
kind: Deployment
metadata:
  name: cart
spec:
  template:
    spec:
      containers:
        - name: cart
          image: ghcr.io/shop/cart:2.0.3
        - name: log
          image: fluent/fluent-bit:3.1.0
---
apiVersion: v1
kind: Service
metadata:
  name: cart
Y
cat > k8s/report.yaml <<'Y'
apiVersion: batch/v1
kind: CronJob
metadata:
  name: report
spec:
  schedule: "0 3 * * *"
  jobTemplate:
    spec:
      template:
        spec:
          containers:
            - name: log
              image: fluent/fluent-bit:3.1.0
Y
printf 'image:\n  repository: ghcr.io/shop/web\n  tag: "1.9" # set by the release\n' > chart/values.yaml
printf 'apiVersion: v2\nname: shop\nversion: 0.4.2\nappVersion: "1.9"\n' > chart/Chart.yaml
printf 'images:\n  - name: ghcr.io/shop/web\n    newTag: "1.9"\n' > kustomization.yaml
-->
In a Compose file it is one line:

```console
$ ymlio set compose.yml services.web.image ghcr.io/shop/web:1.10.0
changed compose.yml (1 line changed, 3 stay exactly as they are)
$ grep image compose.yml
    image: ghcr.io/shop/web:1.10.0 # set by the release
```

In a Kubernetes Deployment the containers are a list, so you pick one by its name. The quotes around the path keep your shell away from the
brackets:

```console
$ ymlio set k8s/web/deployment.yaml 'spec.template.spec.containers[name=web].image' ghcr.io/shop/web:1.10.0
changed k8s/web/deployment.yaml (1 line changed, 11 stay exactly as they are)
$ tail -n 5 k8s/web/deployment.yaml
      containers:
        - name: web
          image: ghcr.io/shop/web:1.10.0   # set by the release
        - name: log
          image: fluent/fluent-bit:3.1.0
```

## One image in all manifests

A container that collects the logs often runs next to every program. Then name the folder, and `set` changes the image in all `.yml` and
`.yaml` files below it that have this path:

```console
$ ymlio set k8s 'spec.template.spec.containers[name=log].image' fluent/fluent-bit:3.1.9
k8s/cart/all.yaml:12        spec.template.spec.containers[1].image  fluent/fluent-bit:3.1.0 -> fluent/fluent-bit:3.1.9
k8s/web/deployment.yaml:12  spec.template.spec.containers[1].image  fluent/fluent-bit:3.1.0 -> fluent/fluent-bit:3.1.9
2 values in 2 files changed, 1 file has no such value
$ grep -rn fluent-bit:3.1.0 k8s
k8s/report.yaml:13:              image: fluent/fluent-bit:3.1.0
```

`grep` still finds the old version in a CronJob, because its containers are one level deeper. The first path fits Deployments, StatefulSets
and DaemonSets, a CronJob needs its own:

```console
$ ymlio set k8s 'spec.jobTemplate.spec.template.spec.containers[name=log].image' fluent/fluent-bit:3.1.9
k8s/report.yaml:13  spec.jobTemplate.spec.template.spec.containers[0].image  fluent/fluent-bit:3.1.0 -> fluent/fluent-bit:3.1.9
1 value in 1 file changed, 2 files have no such value
```

Containers that run before the others are below `initContainers` in place of `containers`. Templates with lines such as `{{- if }}` are left
out, and `set` names them. In all these cases the exit code is 0, so let the script run the `grep` too.

## Helm and Kustomize

There the version is a value of its own, in `values.yaml`, `Chart.yaml` or `kustomization.yaml`:

```console
$ ymlio set chart/values.yaml image.tag 1.10
note: chart/values.yaml: line 3: the old value is a text, so 1.10 is written as a text too, use --yaml if it is something else
changed chart/values.yaml (1 line changed, 2 stay exactly as they are)
$ ymlio set chart/Chart.yaml version 0.5.0 appVersion 1.10
note: chart/Chart.yaml: line 4: the old value is a text, so 1.10 is written as a text too, use --yaml if it is something else
changed chart/Chart.yaml (2 lines changed, 2 stay exactly as they are)
$ ymlio set kustomization.yaml 'images[name=ghcr.io/shop/web].newTag' 1.10
note: kustomization.yaml: line 3: the old value is a text, so 1.10 is written as a text too, use --yaml if it is something else
changed kustomization.yaml (1 line changed, 2 stay exactly as they are)
$ cat chart/values.yaml
image:
  repository: ghcr.io/shop/web
  tag: "1.10" # set by the release
```

Without quotes `1.10` would be the number 1.1, and Kubernetes would look for an image with the tag 1.1. Here the old value was a text, so
the new one is written as a text too. If yours is still a number, add `--text`.

Kustomize has a command for this, `kustomize edit set image ghcr.io/shop/web:1.10`. It is shorter and adds the image if it is not in the
list yet. But it writes the list anew, so comments in it get lost or move to another place.

## Only the tag

If the script knows the new version but not the name of the image, read the old value first. In bash and zsh, `${image%:*}` is the part
before the last colon. This does not fit an image with a digest (`@sha256:`), or one without a tag whose registry has a port.

```console
$ image=$(ymlio get compose.yml services.web.image); ymlio set compose.yml services.web.image "${image%:*}:1.11.0"
changed compose.yml (1 line changed, 3 stay exactly as they are)
$ ymlio get compose.yml services.web.image
ghcr.io/shop/web:1.11.0
```

## A whole workflow

You start this one by hand, or your build starts it with `gh workflow run` when the image is ready. It writes the version into the
manifests and pushes a commit. The step `mekkyz/ymlio` only installs the program here:

<!-- file: .github/workflows/new-version.yml -->
```yaml
name: new version
on:
  workflow_dispatch:
    inputs:
      version:
        description: Version of the image, such as 1.10.0
        required: true
permissions: { contents: write }
jobs:
  set:
    runs-on: ubuntu-latest
    steps:
      - uses: actions/checkout@v7
      - uses: mekkyz/ymlio@v1.0.0
      - env:
          VERSION: ${{ inputs.version }}
        run: |
          ymlio set k8s 'spec.template.spec.containers[name=web].image' "ghcr.io/shop/web:$VERSION"
          git config user.name "github-actions[bot]"
          git config user.email "41898282+github-actions[bot]@users.noreply.github.com"
          git diff --quiet || { git commit --all --message "web $VERSION" && git push; }
```

- The version comes in through `env`, because a text that is put straight into `run` could carry commands with it.
- `set` also ends with exit code 0 if the version was there already. So `git diff --quiet` decides whether there is something to commit.
- GitHub does not start other workflows for a commit that a workflow pushed with its own token. If one has to follow, give
  `actions/checkout` another token.

## Without a script

If the new tag comes from a registry and not from your own build, other programs look there and change the file for you:
[Renovate](https://docs.renovatebot.com/docker/) opens a pull request, and
[Flux](https://fluxcd.io/flux/guides/image-update/) and [Argo CD Image Updater](https://argocd-image-updater.readthedocs.io/) can write to git
from inside the cluster.

## What can go wrong

If the last key of the path is missing, `set` adds it. A wrong path can then look like a success, as here with `imageTag` in place of
`image.tag`:

```console
$ ymlio set chart/values.yaml imageTag 1.10.0 && echo "exit code $?"
note: chart/values.yaml: imageTag is a new key
changed chart/values.yaml (1 line added, 3 stay exactly as they are)
exit code 0
$ cat chart/values.yaml
image:
  repository: ghcr.io/shop/web
  tag: "1.10" # set by the release
imageTag: 1.10.0
```

`set` stops if letters inside of a longer name are wrong, such as `imgae` for `image`. With a wrong end, such as `replica` for `replicas`,
or in a short name, such as `tga` for `tag`, it adds a new key. So look at `--dry-run` once while you write the script, or let the script
run `ymlio get` with the same path first. That fails if there is nothing:

```console
$ ymlio get chart/values.yaml image.version || echo "exit code $?"
error: chart/values.yaml: there is nothing at image.version: the keys are repository, tag (line 2)
exit code 2
```

---

Next: [check your files on every push](github-actions.md)
