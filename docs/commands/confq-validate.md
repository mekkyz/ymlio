# confq validate

Compare files with the schemas of the programs that read them.

```text
confq validate FILE... [--schema FILE] [OPTIONS]
```

Names the line of each key or value that does not fit, and says what was probably meant. No message shows a value of your files, because it could be a password.

confq has these schemas inside and never goes online:

```text
Kubernetes 1.31 to 1.38   each object, by its apiVersion and kind
Compose                   files such as compose.yml
GitHub                    .github/workflows, action.yml, .github/dependabot.yml
GitLab                    .gitlab-ci.yml, *.gitlab-ci.yml and .gitlab/ci
Helm                      Chart.yaml
Kustomize 5.8             kustomization.yaml
```

A key of Kubernetes is only unknown if none of these versions has it. GitHub, GitLab, Helm and Kustomize get new keys at any time, so there a key that looks like no known one is only a note.

For other files, `--schema` names a JSON Schema, in JSON or YAML and in the drafts 4 to 2020-12. For your own kinds of Kubernetes, it names a CustomResourceDefinition or a folder with some. A file can also name its schema in a comment at its top:

```text
# yaml-language-server: $schema=schema.json
```

Next to a `values.yaml`, `values.schema.json` is the schema, as in Helm. Nothing is called missing there, because `--set` can bring it. Notes name what has no schema and what could not be compared.

It also finds a name that is nowhere in the file, where the program refuses that: a job in needs, a stage of GitLab, a volume of a pod, or a network of Compose. A Compose file that can belong to other files is left out, and so is a pipeline of GitLab with an include.

An object of Kubernetes without a name is found too. Only a Pod or a Job that is alone in its file can have none, because many programs start one from a file. Nothing is missing in patches of Kustomize, in tests of kuttl and Chainsaw, and where ytt adds something.

A comment such as `# confq: ignore unknown-key` allows a finding, as for lint, and in JSON `// confq: ignore unknown-key`.

If you name a folder, all `.yml` and `.yaml` files in it and below it are compared. The exit code is 1 if something does not fit, so a build server can stop there.

In a template (Helm, Jinja), only the keys and values that stand there are compared. What an action writes is not known, so nothing is called missing. A variable such as `${PORT}` and a placeholder such as `YOUR_KEY` or `<key>` can be any value. confq does not look at `format` in a schema, and not at the rules in the language CEL.

## Examples

For objects of Kubernetes, you only name the file or the folder:

<!-- file: k8s/web.yml -->
```yaml
apiVersion: apps/v1
kind: Deployment
metadata:
  name: web
spec:
  replcias: 2
  selector:
    matchLabels: {app: web}
  template:
    metadata:
      labels: {app: web}
    spec:
      containers:
        - name: web
          image: nginx:1.29
          ports:
            - containerPort: "80"
---
apiVersion: example.com/v1
kind: Shop
```

```console
$ confq validate k8s
note: 1 object without a schema, not compared: example.com/v1 Shop
k8s/web.yml:6:3: replcias is no key of spec in a Deployment. Did you mean replicas? (unknown-key)
k8s/web.yml:17:30: spec.template.spec.containers[0].ports[0].containerPort is a text, but it has to be a whole number. Remove the quotes. (wrong-type)
2 findings in 1 file, compared with Kubernetes 1.31 to 1.38
```

If you have the CustomResourceDefinition of such a kind, `--schema` takes it as it is, or a folder with many. This fetches them all from a
cluster:

<!-- not run: needs a cluster -->
```sh
kubectl get crds -o yaml > crds.yaml
confq validate k8s --schema crds.yaml
helm template . | confq validate -
```

The files of Compose, GitHub, GitLab, Helm and Kustomize are known by their names. In a pipeline of GitLab, the stages and jobs have to be there too:

<!-- file: .gitlab-ci.yml -->
```yaml
stages: [build, test]

build:
  stage: biuld
  script:
    - make
    - echo Done: make
unit:
  stage: test
  needs: [build]
  scirpt: make test
```

```console
$ confq validate .gitlab-ci.yml
.gitlab-ci.yml:4:10: build.stage is no stage of this file. Did you mean build? (unknown-name)
.gitlab-ci.yml:7:7: build.script[1] is a map, but it has to be a text or a list. If the colon belongs to the text, write the whole text in quotes. (wrong-type)
.gitlab-ci.yml:11:3: scirpt is no key of unit. Did you mean script? (unknown-key)
3 findings in 1 file, compared with the schema for GitLab CI/CD
```

For your own files, you can write a JSON Schema. This one knows three keys:

<!-- file: schema.json -->
```json
{
  "type": "object",
  "additionalProperties": false,
  "required": ["image"],
  "properties": {
    "image": {"type": "string"},
    "ports": {"type": "array", "items": {"type": "string"}},
    "restart": {"enum": ["no", "always", "on-failure"]}
  }
}
```

<!-- file: web.yml -->
```yaml
image: nginx:1.29
port: ["80:80"]
restart: allways
```

```console
$ confq validate web.yml --schema schema.json
web.yml:2:1: port is no key of this file. Did you mean ports? (unknown-key)
web.yml:3:10: restart has a value that is not allowed. Did you mean always? (wrong-value)
2 findings in 1 file, compared with schema.json
```

`--ignore` leaves out rules, and `--format` writes JSON, SARIF or notes for a pull request on GitHub:

```console
$ confq validate web.yml --schema schema.json --ignore wrong-value --format github
::error file=web.yml,line=2,col=1,title=unknown-key::port is no key of this file. Did you mean ports?
1 finding in 1 file, compared with schema.json
```

A comment allows one finding, with the name of its rule. `# confq: ignore file unknown-key` counts for the whole file:

<!-- file: api.yml -->
```yaml
image: nginx:1.29
port: 80 # confq: ignore unknown-key # our own tool reads it
```

```console
$ confq validate api.yml --schema schema.json
no findings in 1 file, compared with schema.json
```

Many schemas are at [schemastore.org](https://www.schemastore.org). Download one and name it, or write a comment into the file:

<!-- not run: needs the internet -->
```sh
curl -fLO https://json.schemastore.org/pre-commit-config.json
confq validate .pre-commit-config.yaml --schema pre-commit-config.json
```

## Flags

### `--schema`

`--schema <FILE>`

A JSON Schema, or CustomResourceDefinitions.

### `--format`

`--format <FORMAT>`

How to show it: text, json, github, gitlab or sarif.

### `--language`

`--language <NAME>`

What standard input is, such as toml or env.

### `--ignore`

`--ignore <RULE,...>`

Leave out the findings of these rules.

### `--exclude`

`--exclude <NAME,...>`

Leave out files and folders with these names, also patterns and paths such as `charts/*/templates`.
