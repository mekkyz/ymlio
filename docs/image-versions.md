# Update an image tag in YAML from a script or GitHub Actions

`confq set` writes the new tag of an image into your manifests and leaves every other line alone, with its comments.

In a Compose file it is one line:

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: ghcr.io/shop/web:1.9.2 # set by the release
    ports: ["8080:80"]
```

```console
$ confq set compose.yml services.web.image ghcr.io/shop/web:1.10.0
changed compose.yml (1 line changed, 3 stay exactly as they are)
$ grep image compose.yml
    image: ghcr.io/shop/web:1.10.0 # set by the release
```

In a Kubernetes Deployment the containers are a list:

<!-- file: k8s/web/deployment.yaml -->
```yaml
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
```

So you pick one by its name. The quotes around the path keep your shell away from the brackets:

```console
$ confq set k8s/web/deployment.yaml 'spec.template.spec.containers[name=web].image' ghcr.io/shop/web:1.10.0
changed k8s/web/deployment.yaml (1 line changed, 11 stay exactly as they are)
$ tail -n 5 k8s/web/deployment.yaml
      containers:
        - name: web
          image: ghcr.io/shop/web:1.10.0   # set by the release
        - name: log
          image: fluent/fluent-bit:3.1.0
```

## One image in all manifests

A container that collects the logs often runs next to every program. Here a Deployment in `k8s/cart/all.yaml` and a CronJob in
`k8s/report.yaml` have it too. Name the folder, and `set` changes the image in all `.yml` and `.yaml` files below it. `[**]` is any depth,
because the containers of a CronJob are deeper than those of a Deployment:

<!-- run
mkdir -p k8s/cart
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
-->
```console
$ confq set k8s '[**].containers[name=log].image' fluent/fluent-bit:3.1.9
k8s/cart/all.yaml:12        spec.template.spec.containers[1].image                   changed
k8s/report.yaml:13          spec.jobTemplate.spec.template.spec.containers[0].image  changed
k8s/web/deployment.yaml:12  spec.template.spec.containers[1].image                   changed
3 values in 3 files changed
$ confq get k8s '[**].image' | sort -u
fluent/fluent-bit:3.1.9
ghcr.io/shop/cart:2.0.3
ghcr.io/shop/web:1.10.0
```

The second command lists every image of the folder, also those of containers that run before the others. To change these too, run `set`
again with `initContainers` in place of `containers`.

To see where a version is used, ask with `--path`:

```console
$ confq get --path k8s '[**].image' --where '[**].image=fluent/fluent-bit:3.1.9'
k8s/cart/all.yaml:12	spec.template.spec.containers[1].image
k8s/report.yaml:13	spec.jobTemplate.spec.template.spec.containers[0].image
k8s/web/deployment.yaml:12	spec.template.spec.containers[1].image
```

Templates with lines such as `{{- if }}` are left out, and `set` names them. The exit code is still 0, so let the script look for the old
version with `grep -r fluent-bit:3.1.0 k8s` too.

## A release with many images

If all your images get the same new tag, `--tag` keeps the name of each one. `*` stands for any letters, so `ghcr.io/shop/*` leaves the
images of others alone:

```console
$ confq set k8s '[**].image' 'ghcr.io/shop/*:2.1.0' --tag
k8s/cart/all.yaml:10        spec.template.spec.containers[0].image  changed
k8s/web/deployment.yaml:10  spec.template.spec.containers[0].image  changed
2 values in 2 files changed
$ confq get k8s '[**].image' | sort -u
fluent/fluent-bit:3.1.9
ghcr.io/shop/cart:2.1.0
ghcr.io/shop/web:2.1.0
```

Only a text can be an image, so a number, `true` or `actions/checkout@v4` at the same path stays. The rest depends on what is there now:

- **A variable in the name:** `${REGISTRY}/web:2.0` becomes `${REGISTRY}/web:2.1.0`. The name is compared as it is written, so `*/web` fits
  here and `ghcr.io/shop/*` does not.
- **A variable as the tag**, such as `web:${TAG}`, or as all of it, such as `${IMAGE}`: the image stays as it is, and a note counts them.
- **The tag in a key of its own**, such as `tag: "2.0"` below `image: ghcr.io/shop/web`: the image stays too, with a note. Set `tag` itself.
- **A digest** (`@sha256:…`): it goes with the old tag, because it belongs to the old image. If the image has the new tag already, the digest
  stays too. To pin the new image, write its digest behind the tag.

If no image has this name, the exit code is 2. `--tag` never adds a key, so a wrong path is an error too.

## Helm and Kustomize

There the version is a value of its own. In a chart it is in `values.yaml` and `Chart.yaml`:

<!-- file: chart/values.yaml -->
```yaml
image:
  repository: ghcr.io/shop/web
  tag: "1.9" # set by the release
```

<!-- file: chart/Chart.yaml -->
```yaml
apiVersion: v2
name: shop
version: 0.4.2
appVersion: "1.9"
```

```console
$ confq set chart/values.yaml image.tag 1.10
note: chart/values.yaml: line 3: the old value is a text, so 1.10 is written as a text too, use --yaml if it is something else
changed chart/values.yaml (1 line changed, 2 stay exactly as they are)
$ cat chart/values.yaml
image:
  repository: ghcr.io/shop/web
  tag: "1.10" # set by the release
$ confq set chart/Chart.yaml version 0.5.0 appVersion 1.10
note: chart/Chart.yaml: line 4: the old value is a text, so 1.10 is written as a text too, use --yaml if it is something else
changed chart/Chart.yaml (2 lines changed, 2 stay exactly as they are)
```

For Kustomize it is `newTag` in `kustomization.yaml`:

<!-- file: kustomization.yaml -->
```yaml
images:
  - name: ghcr.io/shop/web
    newTag: "1.9"
```

```console
$ confq set kustomization.yaml 'images[name=ghcr.io/shop/web].newTag' 1.10
note: kustomization.yaml: line 3: the old value is a text, so 1.10 is written as a text too, use --yaml if it is something else
changed kustomization.yaml (1 line changed, 2 stay exactly as they are)
```

If the image also has a `digest`, delete it, because a new tag does nothing next to it.

Without quotes `1.10` would be the number 1.1. Then Helm writes an image with the tag 1.1, and Kustomize stops with
[an error](surprising-values.md#cannot-unmarshal-number-into-go-struct-field). Here the old value was a text, so the new one is written as a
text too. If yours is still a number, add `--text`.

Kustomize has a command for this, `kustomize edit set image ghcr.io/shop/web:1.10`. It is shorter and adds the image if it is not in the
list yet. But it writes the whole file anew, so comments can get lost or move to another place, also outside of the list.
[The page about this command](kustomize-edit.md) shows how to do it in another folder, or for all overlays at once.

## Only the tag

If the script knows the new version but not the name of the image, `--tag` with a `*` as the name keeps it:

```console
$ confq set compose.yml services.web.image '*:1.11.0' --tag
compose.yml:3  services.web.image  changed
changed compose.yml (1 line changed, 3 stay exactly as they are)
$ confq get compose.yml services.web.image
ghcr.io/shop/web:1.11.0
```

## A whole workflow

You start this one by hand, or your build starts it with `gh workflow run` when the image is ready. It writes the version into the
manifests and pushes a commit. The step `mekkyz/confq` only installs the program here:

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
      - uses: mekkyz/confq@v1.7.1
      - env:
          VERSION: ${{ inputs.version }}
        run: |
          confq set k8s 'spec.template.spec.containers[name=web].image' "ghcr.io/shop/web:$VERSION"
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
$ confq set chart/values.yaml imageTag 1.10.0 && echo "exit code $?"
note: chart/values.yaml: imageTag is a new key
changed chart/values.yaml (1 line added, 3 stay exactly as they are)
exit code 0
$ cat chart/values.yaml
image:
  repository: ghcr.io/shop/web
  tag: "1.10" # set by the release
imageTag: 1.10.0
```

So give the script the same path once more with `--where`. Then `set` changes only what is there, and stops if somebody renames the key:

```console
$ confq set chart/values.yaml image.version 1.10.0 --where image.version || echo "exit code $?"
error: chart/values.yaml: no document has image.version
exit code 2
```

Without `--where`, `set` stops only if letters inside of a longer name are wrong, such as `imgae` for `image`. With a wrong end, such as
`replica` for `replicas`, or in a short name, such as `tga` for `tag`, it adds a new key. So look at `--dry-run` once while you write the
script.

---

Next: [check your files on every push](github-actions.md)
