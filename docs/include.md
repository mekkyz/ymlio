# How to include one YAML file in another

YAML itself has no include. Many programs have their own way, and for the others you can put one file together before the program reads it.

An anchor does not help, because an alias such as `*name` only finds `&name` in the same file.

## Programs that can do it

| Program | What to write |
|---|---|
| [Docker Compose](https://docs.docker.com/reference/compose-file/include/) | `include` with the paths of other Compose files |
| [GitLab CI](https://docs.gitlab.com/ci/yaml/includes/) | `include`, also with a pattern such as `configs/*.yml` |
| [GitHub Actions](https://docs.github.com/en/actions/how-tos/reuse-automations/reuse-workflows) | no include, but `uses` starts another workflow as a job |
| [Azure Pipelines](https://learn.microsoft.com/en-us/azure/devops/pipelines/process/templates) | `template` |
| [Home Assistant](https://www.home-assistant.io/docs/configuration/splitting_configuration/) | `!include` for a file, `!include_dir_named` and others for a folder |
| [ESPHome](https://esphome.io/components/packages.html) | `!include`, and `packages` to merge several files |
| [Ansible](https://docs.ansible.com/ansible/latest/playbook_guide/playbooks_reuse.html) | `import_tasks` and `include_tasks`, `include_vars` for values |
| [OpenAPI](https://swagger.io/docs/specification/v3_0/using-ref/) | `$ref` with the path of a file. [`redocly split`](https://redocly.com/docs/cli/commands/split) takes a large description apart, and [`redocly bundle`](https://redocly.com/docs/cli/commands/bundle) puts it together |
| [Kustomize](https://kubectl.docs.kubernetes.io/references/kustomize/kustomization/resource/) | `resources` |
| [Prometheus](https://prometheus.io/docs/prometheus/latest/configuration/configuration/) | `scrape_config_files` and `rule_files` |
| [Spring Boot](https://docs.spring.io/spring-boot/reference/features/external-config.html) | `spring.config.import` |
| [Symfony](https://symfony.com/doc/current/configuration.html) | `imports` |
| [Traefik](https://doc.traefik.io/traefik/providers/file/) | `directory` of the file provider |

`kubectl` needs no include, because `kubectl apply -f k8s/` reads all YAML and JSON files in a folder. With `-R` it also reads those in the
folders below it.

`!include` only works in programs that know it. Others, such as a normal script with PyYAML, stop with
`could not determine a constructor for the tag '!include'`. For Python there is
[pyyaml-include](https://pypi.org/project/pyyaml-include/).

## A program that reads only one file

If your program has nothing of that kind, such as [pre-commit](https://github.com/pre-commit/pre-commit/issues/1203), keep the parts in a
folder and write them into the one file with a command. Here each job gets its own file:

<!-- file: config.yml -->
```yaml
# read by the server when it starts
port: 8080

jobs:
  backup:
    hour: 3   # the shop is closed
    command: ./backup.sh

  report:
    hour: 5
    command: ./report.sh
```

`split` makes the parts, and `--at` says which key to take apart:

```console
$ confq split config.yml --at jobs -o jobs
created jobs/backup.yml
created jobs/report.yml
the way back: confq combine jobs --into config.yml --at jobs
$ cat jobs/backup.yml
hour: 3   # the shop is closed
command: ./backup.sh
```

From now on you change the files in `jobs`. `combine` writes them into `config.yml`, and a new file becomes a new entry:

```console
$ printf 'hour: 6\ncommand: ./mail.sh\n' > jobs/mail.yml
$ confq combine jobs --into config.yml --at jobs
new: jobs.mail from jobs/mail.yml
changed config.yml (4 lines added, 11 stay exactly as they are)
$ cat config.yml
# read by the server when it starts
port: 8080

jobs:
  backup:
    hour: 3   # the shop is closed
    command: ./backup.sh

  report:
    hour: 5
    command: ./report.sh

  mail:
    hour: 6
    command: ./mail.sh
```

Everything else in `config.yml` stays as it was. Put `config.yml` and the parts into git, and let
[a commit hook or your build server](github-actions.md#do-a-file-and-its-parts-still-match) notice if somebody forgot to run `combine`. If a
person changes `config.yml` itself, [the parts win](way-back.md#the-parts-win).

## With yq

[yq](https://github.com/mikefarah/yq) can load a file into another one. Here `main.yml` has everything except for the jobs:

<!-- file: main.yml -->
```yaml
# read by the server when it starts
port: 8080
```

The command names each file:

<!-- not run: needs yq -->
```sh
yq '.jobs.backup = load("jobs/backup.yml") | .jobs.report = load("jobs/report.yml") |
  .jobs.mail = load("jobs/mail.yml")' main.yml > new.yml &&
  mv new.yml config.yml
```

`config.yml` is written anew each time, so nobody has to edit it. If yq stops with an error, the old one stays. The comments of all files
are kept, but [most blank lines are not](yq-blank-lines.md).

---

Next: [split a Docker Compose file](way-back.md)
