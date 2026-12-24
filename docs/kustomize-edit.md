# kustomize edit set image in another folder

`kustomize edit set image` only changes the `kustomization.yaml` of the folder you are in. With `ymlio set` you name the file, or all of
them at once.

<!-- file: overlays/prod/kustomization.yaml -->
```yaml
# production, ask Ada before you change it
resources:
  - ../../base

images:
  - name: ghcr.io/shop/web # behind the login
    newTag: "1.9"

  - name: ghcr.io/shop/db
    newTag: "17"
```

```console
$ ymlio set --text overlays/prod/kustomization.yaml 'images[name=ghcr.io/shop/web].newTag' 1.10
changed overlays/prod/kustomization.yaml (1 line changed, 9 stay exactly as they are)
$ grep -A 1 shop/web overlays/prod/kustomization.yaml
  - name: ghcr.io/shop/web # behind the login
    newTag: "1.10"
```

`--text` writes the version in quotes if it needs them. Without quotes, 1.10 is a number, and Kustomize stops with
`cannot unmarshal number`.

You can do it without ymlio too: `(cd overlays/prod && kustomize edit set image ghcr.io/shop/web:1.10)`. But then Kustomize writes the file
in its own layout. Version 5.8.3 sorts the images by name, and the comment `# behind the login` is gone.

## In every overlay, and with a digest

If an image has a tag and a digest, Kubernetes
[only uses the digest](https://kubernetes.io/docs/concepts/containers/images/#image-names). `kustomize edit` removes the old digest when
you set a tag, and `ymlio set` does not. Then the old program keeps running, so delete the digest too.

Here for all overlays at once. In `overlays/test` the image has a digest and no tag, and `overlays/dev` has no `images:` yet:

<!-- run
mkdir -p overlays/test overlays/dev
printf 'resources:\n  - ../../base\nimages:\n  - name: ghcr.io/shop/web\n    digest: sha256:24a0c4b4a4c0eb97a1aabb8e29f18e917d05abfe1b7a7c07857230879ce7d3d3\n' > overlays/test/kustomization.yaml
printf 'resources:\n  - ../../base\n' > overlays/dev/kustomization.yaml
-->
```console
$ ymlio get --path overlays 'images[*].digest'
overlays/test/kustomization.yaml:5	images[0].digest
$ ymlio set --text --create overlays 'images[*].newTag' 1.11 --where 'images[*].name=ghcr.io/shop/web'
overlays/prod/kustomization.yaml:7  images[0].newTag  changed
overlays/test/kustomization.yaml:6  images[0].newTag  new
2 values in 2 files changed, 1 file has nothing to change
$ ymlio delete overlays 'images[*].digest' --where 'images[*].name=ghcr.io/shop/web'
overlays/test/kustomization.yaml:5  images[0].digest  removed
1 value in 1 file changed, 1 file has nothing to change
```

The first line shows every digest. The other two change each overlay that has the image in its list, and a script can run them again. They
work for one file too, with its name in place of `overlays`. `--create` adds the tag to an image that has none yet, only a digest.

In a folder, ymlio looks at files that end with `.yml` or `.yaml`. If one of yours has the name `Kustomization`, name this file itself.

## The image is not in the list yet

`kustomize edit` adds it then, and ymlio stops, because the name could also be a typo:

```console
$ ymlio set --text overlays/prod/kustomization.yaml 'images[name=ghcr.io/shop/log].newTag' 2.0 || echo "exit code $?"
error: overlays/prod/kustomization.yaml: there is nothing at images[name=ghcr.io/shop/log]: the items have the name "ghcr.io/shop/web", "ghcr.io/shop/db" (line 6)
exit code 2
$ ymlio set overlays/prod/kustomization.yaml 'images[+]' '{name: ghcr.io/shop/log, newTag: "2.0"}'
changed overlays/prod/kustomization.yaml (2 lines added, 10 stay exactly as they are)
$ ymlio set overlays/dev/kustomization.yaml images '[{name: ghcr.io/shop/web, newTag: "1.11"}]'
note: overlays/dev/kustomization.yaml: images is a new key
changed overlays/dev/kustomization.yaml (1 line added, 2 stay exactly as they are)
```

`[+]` is a new item at the end of the list. The last line is for a file without `images:`.

## Other changes

Below each command of Kustomize is the one of ymlio. It works from anywhere, with `FILE` for the path of `kustomization.yaml`.

<!-- not run: FILE stands for any file -->
```sh
# kustomize edit set image 'web=shop/web:*'
ymlio set FILE 'images[name=web].newName' shop/web
# kustomize edit set image web@sha256:24a0...
ymlio set FILE 'images[name=web].digest' sha256:24a0...
# kustomize edit set replicas web=3
ymlio set FILE 'replicas[name=web].count' 3
# kustomize edit set namespace shop
ymlio set FILE namespace shop
```

A path with a name in brackets needs an item with this name. If it is missing, ymlio stops with exit code 2, and Kustomize adds it. When
you set a digest, Kustomize also removes the tag: `ymlio delete FILE 'images[name=web].newTag'`. With `:*`, as in the first one, it keeps
the tag and removes a digest: `ymlio delete FILE 'images[name=web].digest'`.

If the image has a `newName`, Kustomize also removes that when you set a tag or a digest. It stays with `'web=*:1.10'` or
`'web=*@sha256:24a0...'`, and with `ymlio set`.

---

Next: [update an image version from a script](image-versions.md)
