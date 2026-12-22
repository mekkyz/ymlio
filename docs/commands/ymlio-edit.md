# ymlio edit

Open one part in your editor and put it back.

```text
ymlio edit FILE PATH [OPTIONS]
ymlio edit FILE:LINE[:COLUMN] [OPTIONS]
```

Lines that you do not change stay the same.

The editor is the one in `$VISUAL` or, without it, in `$EDITOR`. If both are empty, it is editor, nano or vi, and Notepad on Windows. An editor with its own window has to wait, for example `EDITOR="code --wait"`.

If the text is not valid YAML, you can edit it again or give up. `FILE` is only written when everything fits. If `FILE` was changed in the meantime, or the editor ended with an error, `FILE` stays as it is and your text is kept as `FILE.edited`.

`FILE:LINE` is the value on this line. If several documents (`---`) have the path, `--document` chooses one. In a template (Helm, Jinja), only parts without a template action can be edited.

## Examples

<!-- file: compose.yml -->
```yaml
services:
  web:
    image: nginx:1.27   # the page
    ports: ["80:80"]
    environment: {DEBUG: no}
  db:
    image: postgres:17
```

The editor opens a small file with only this part, and after you close it, the part goes back into `compose.yml`:

<!-- run
printf '#!/bin/sh\ntext=$(sed s/1.27/1.29/ "$2") && printf "%%s\\n" "$text" > "$2"\n' > "$HOME/code"
chmod +x "$HOME/code"
-->
```console
$ EDITOR="code --wait" ymlio edit compose.yml services.web
changed compose.yml (1 line changed, 6 stay exactly as they are)
```

With the editor from your settings, a path or a line is enough:

<!-- not run: opens an editor -->
```sh
ymlio edit compose.yml services.web
ymlio edit compose.yml:7   # the value on line 7
ymlio edit k8s.yml spec --document Deployment/web
```

When this is better than a split, and what to do with `compose.yml.edited`, stands in the guide:
[Edit one part in your editor](../changing-values.md#edit-one-part-in-your-editor).

## Flags

### `--document`

`--document <NUMBER|NAME>`

One of several documents: a number, or a name such as `Deployment/web`.
