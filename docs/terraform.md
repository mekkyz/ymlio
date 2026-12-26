# Change Terraform files and keep everything else

confq also reads and changes the files of Terraform and OpenTofu, with the same paths as in YAML. Only the value that you name changes. Every
comment, every blank and the order of the lines stay. The examples use these two files:

<!-- file: main.tf -->
```hcl
# The shop, ask Ada before you change it
terraform {
  required_providers {
    aws = {
      source  = "hashicorp/aws"
      version = "~> 6.0" # the same as in the network project
    }
  }
}

module "vpc" {
  source  = "terraform-aws-modules/vpc/aws"
  version = "6.4.0"
  cidr    = var.cidr
}

resource "aws_security_group" "web" {
  name   = "web"
  vpc_id = module.vpc.vpc_id
  tags   = { Team = "shop" }

  ingress {
    from_port   = 80
    to_port     = 80
    protocol    = "tcp"
    cidr_blocks = ["0.0.0.0/0"]
  }

  ingress {
    from_port   = 443
    to_port     = 443
    protocol    = "tcp"
    cidr_blocks = ["0.0.0.0/0"] # everybody
  }
}
```

<!-- file: terraform.tfvars -->
```hcl
region = "eu-west-1"
cidr   = "10.0.0.0/16"
sizes = {
  web    = "t3.small" # enough until Christmas
  worker = "t3.large"
}
```

## Raise a version

```console
$ confq set main.tf terraform.required_providers.aws.version '~> 6.2' --dry-run
--- main.tf
+++ main.tf (changed)
@@ -3,7 +3,7 @@
   required_providers {
     aws = {
       source  = "hashicorp/aws"
-      version = "~> 6.0" # the same as in the network project
+      version = "~> 6.2" # the same as in the network project
     }
   }
 }
dry run, nothing was written (1 line changed, 34 stay exactly as they are)
$ confq set main.tf module.vpc.version 6.5.0
changed main.tf (1 line changed, 34 stay exactly as they are)
```

A pattern in quotes changes all files below this folder that have the value, or none of them:

```console
$ confq set '**/*.tf' terraform.required_providers.aws.version '~> 6.2'
main.tf:6  terraform.required_providers.aws.version  changed
1 value in 1 file changed
```

It leaves out folders with a dot in front, such as `.terraform` with the modules that were downloaded. Afterwards, `terraform init -upgrade`
writes the new version into `.terraform.lock.hcl`.

## Change a value in terraform.tfvars

```console
$ confq set terraform.tfvars sizes.web t3.medium
changed terraform.tfvars (1 line changed, 5 stay exactly as they are)
$ confq get terraform.tfvars sizes.web
t3.medium
```

Such a file often has passwords in it, so the messages of `set`, `delete` and `lint` never show a value of the file. `get`, `paths`, `diff`, `log` and
`--dry-run` do, because this is what they are for.

## Change one of several equal blocks

Choose the block by a value in it, or by its number. The first one is `[0]`, and `[*]` is every one. All of this also works if there is only
one block, so a script does not break when a second one comes.

```console
$ confq set main.tf 'resource.aws_security_group.web.ingress[from_port=443].cidr_blocks[0]' 10.0.0.0/8
changed main.tf (1 line changed, 34 stay exactly as they are)
$ confq get main.tf 'resource.aws_security_group.web.ingress[1]'
from_port   = 443
to_port     = 443
protocol    = "tcp"
cidr_blocks = ["10.0.0.0/8"] # everybody
$ confq get main.tf 'resource.aws_security_group.web.ingress[*].from_port'
80
443
```

## The path of a block

The type and the names of a block are the first steps of the path:

| In the file | The path |
|---|---|
| `terraform { required_version = … }` | `terraform.required_version` |
| `variable "size" { default = … }` | `variable.size.default` |
| `resource "aws_instance" "web" { ami = … }` | `resource.aws_instance.web.ami` |
| the second `ingress { from_port = … }` in it | `resource.aws_instance.web.ingress[1].from_port` |
| `tags = { "app/part" = … }` in it | `resource.aws_instance.web.tags."app/part"` |

`confq paths main.tf` lists all paths, and `main.tf:14` means the value on line 14.

## Add something

A new name goes behind the last one in its block, a new key to the end of its map, and `[+]` adds an item to a list or one more block:

```console
$ confq set main.tf resource.aws_security_group.web.tags.Env prod
note: main.tf: resource.aws_security_group.web.tags.Env is a new key
changed main.tf (1 line changed, 34 stay exactly as they are)
$ confq set main.tf 'resource.aws_security_group.web.ingress[+]' '{ from_port = 22, to_port = 22, protocol = "tcp" }' --dry-run
note: main.tf: resource.aws_security_group.web.ingress[2] is a new block
--- main.tf
+++ main.tf (changed)
@@ -31,5 +31,11 @@
     to_port     = 443
     protocol    = "tcp"
     cidr_blocks = ["10.0.0.0/8"] # everybody
+  }
+
+  ingress {
+    from_port = 22
+    to_port   = 22
+    protocol  = "tcp"
   }
 }
dry run, nothing was written (6 lines added, 35 stay exactly as they are)
```

`--create` adds a block that is not there yet, behind the last one of its type or at the end of the file:

```console
$ confq set main.tf resource.aws_s3_bucket.logs.bucket my-logs --create
note: main.tf: resource.aws_s3_bucket.logs is a new block
changed main.tf (4 lines added, 35 stay exactly as they are)
$ confq get main.tf resource.aws_s3_bucket.logs
bucket = "my-logs"
```

`get` shows what is in this block. A shorter name shows all blocks below it:

```console
$ confq get main.tf resource.aws_s3_bucket
resource "aws_s3_bucket" "logs" {
  bucket = "my-logs"
}
```

Inside of a resource, only its provider knows if a name such as `versioning` is a block or a map. confq takes it from the rest of the file. If
the name is new there, it stops and names both ways:

```console
$ confq set main.tf resource.aws_s3_bucket.logs.versioning.enabled true --create
error: main.tf: resource.aws_s3_bucket.logs.versioning is not there, and it is not clear if it is a block or a map

  tip: write resource.aws_s3_bucket.logs.versioning[+] for a block, or set resource.aws_s3_bucket.logs.versioning to a whole map such as '{ enabled = ... }'
$ confq set main.tf 'resource.aws_s3_bucket.logs.versioning[+].enabled' true --create
note: main.tf: resource.aws_s3_bucket.logs.versioning is a new block
changed main.tf (4 lines added, 39 stay exactly as they are)
```

## Give a block new contents

For a block that is there, the new value is everything that should be in it. What stays the same keeps its lines and comments, and a note
counts the comments that go with the rest:

```console
$ confq set main.tf 'resource.aws_security_group.web.ingress[0]' '{ from_port = 80, to_port = 80, protocol = "tcp", self = true }' --dry-run
--- main.tf
+++ main.tf (changed)
@@ -23,7 +23,7 @@
     from_port   = 80
     to_port     = 80
     protocol    = "tcp"
-    cidr_blocks = ["0.0.0.0/0"]
+    self        = true
   }
 
   ingress {
dry run, nothing was written (1 line added, 1 removed, 42 stay exactly as they are)
```

A map such as `tags` works in the same way if each of its entries has a line of its own, and so does a list: the items that stay keep their
lines and comments.

For all blocks with one name, the value is a list: `ingress '[{ … }, { … }]'`.

## As JSON, for a script

`--format json` works for `get` and `paths`. An expression looks as in the JSON files of Terraform itself:

```console
$ confq get main.tf module.vpc --format json
[
  {"file": "main.tf", "document": null, "path": "module.vpc", "line": 11, "type": "seq", "value": null, "data": [{"source": "terraform-aws-modules/vpc/aws", "version": "6.5.0", "cidr": "${var.cidr}"}]}
]
```

A block is always in a list, also if it is the only one with its name, as `terraform show -json` and hcl2json write it. With `[0]` at the end,
the path leads to the block itself. The type of a value such as `var.cidr` alone is `expression`.

`set` takes such JSON as well. So a script can read a block, change it and write it back, and only the difference changes in the file. A single
block can be a list or a map there:

```console
$ confq get main.tf 'module.vpc[0]' --format json > vpc.json
$ python3 -c 'import json; vpc = json.load(open("vpc.json"))[0]["data"]; vpc["cidr"] = "${var.new_cidr}"; print(json.dumps(vpc))' > new.json
$ confq set main.tf module.vpc "$(cat new.json)" --dry-run
--- main.tf
+++ main.tf (changed)
@@ -11,7 +11,7 @@
 module "vpc" {
   source  = "terraform-aws-modules/vpc/aws"
   version = "6.5.0"
-  cidr    = var.cidr
+  cidr    = var.new_cidr
 }
 
 resource "aws_security_group" "web" {
dry run, nothing was written (1 line changed, 42 stay exactly as they are)
```

## A text or an expression

- A text stays a text and gets its quotes back.
- In place of anything else, and for a new name, `var.size`, `lookup(var.a, "b")`, `[1, 2]`, `true` and `5` are written as they are. Any other
  words, such as `t3.large` or `~> 6.0`, become a text in quotes. A note says so if an expression becomes a text.
- The same is true for the words in a new map or list: `{Name: web, Env: var.env}` becomes `{Name: "web", Env: var.env}`, and a note counts them.
- A `.tfvars` file can only have values, so `var.size` is a text there.
- `--text` always writes a text, also with `${` in it. `--yaml` always writes the value as it is, as in the language of the file.
- JSON with a map in it is written in the language of the file: `{"Env": "${var.env}"}` becomes `{ Env = var.env }`.
- An expression is one value for confq. It is not calculated, and `${ }` in a text stays as it is written.
- A value that is no valid expression, such as `var.size +`, is refused.

## What was changed, and by whom

`diff` compares what two files mean. Another layout, as after `terraform fmt`, is no difference:

```console
$ sed 's/ = /   =   /; s/6\.5\.0/6.6.0/' main.tf > new.tf
$ confq diff main.tf new.tf
~ module.vpc.version: "6.5.0" -> "6.6.0"
```

A file has no difference to its own JSON either, as hcl2json writes it: `confq diff main.tf main.tf.json`.

`confq log main.tf module.vpc.version` lists every commit that changed this version ([more](log.md)). `confq lint '**/*.tf'` finds mistakes and
keys that are in a map twice.

## Other files with this language

confq reads files that end with `.tf`, `.tofu`, `.tfvars`, `.hcl` or `.nomad`, also with `.example` behind it. So it can also change
`terragrunt.hcl`, `docker-bake.hcl` and the files of Packer, Nomad and TFLint. A folder still means only its YAML files.

<!-- not run: needs files of other programs -->
```sh
confq set docker-bake.hcl target.app.platforms '["linux/amd64", "linux/arm64"]'
confq set web.nomad job.web.group.app.count 3
confq set '**/terragrunt.hcl' terraform.source 'git::https://example.com/modules.git//vpc?ref=v1.2.0'
```

Before a file is written, the new text is read twice, by confq and by [hcl-edit](https://crates.io/crates/hcl-edit), which was written by other
people. Both have to find every value at the same place.

## What does not work

- confq does not format. A new line gets the layout of the line above it, but if its name is longer, the lines above stay as they are.
  `terraform fmt` puts all `=` below each other.
- All other commands, such as `rename` and `sort`, and the interactive view say that they cannot read these files, and change nothing. But
  `combine` takes the whole file as a text, and `merge` with three files joins its lines as git does.
- Standard input (`-`) has no name, so say what it is with [`--language tf`](formats.md#standard-input). Without it, it is read as YAML,
  and only `diff` reads it like the other file.
- The old form from before Terraform 0.12 with names in quotes, such as `"a" = 1` in a block, cannot be read.
- `.tf.json` files are JSON and no HCL. confq reads them [as JSON](json.md).

---

Next: [how to write a path](path-syntax.md)
