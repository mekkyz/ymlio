# ymlio edit

Open one part in your editor and put it back.

```text
ymlio edit FILE PATH [OPTIONS]
ymlio edit FILE:LINE[:COLUMN] [OPTIONS]
```

## Description

```text
Lines that you do not change stay the same.

The editor is the one in $VISUAL or $EDITOR. An editor with its own window has to
wait, for example EDITOR="code --wait". If the text is not valid YAML, you can
edit it again or give up. FILE is only written when everything fits. If FILE was
changed in the meantime, or the editor ended with an error, FILE stays as it is
and your text is kept in a file next to it.

FILE:LINE is the value on this line. If several documents (---) have the path,
--document chooses one. In a template (Helm, Jinja), only parts without a
template action can be edited.
```

## Examples

```sh
ymlio edit compose.yml services.web
ymlio edit compose.yml:4
EDITOR="code --wait" ymlio edit all.yml '"database.yml".production'
ymlio edit k8s.yml metadata --document Pod/a
```

## Flags

```text
      --document <NUMBER|NAME>  One of several documents: a number, or a
                                name such as Deployment/web
  -h, --help                    Show this help
```
