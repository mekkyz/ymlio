# A program removed the comments from my YAML file

A script with PyYAML, yq or the editor of Home Assistant can remove comments and blank lines from a YAML file. Here you get them back from
git and keep the new values.

This was the file in git:

<!-- file: compose.yml -->
```yaml
# The shop, ask Ada before you change it
services:
  web:
    image: nginx:1.27   # not 1.28, see issue 12
    ports: ["80:80"]

  # only the shop can reach it
  db:
    image: postgres:17
```

<!-- run
git init -q
git add compose.yml
git -c user.name=Ada -c user.email=ada@example.org commit -q -m 'the shop'
printf "services:\n  db:\n    image: postgres:18\n  web:\n    image: nginx:1.27\n    ports:\n    - 80:80\n" > compose.yml
-->
Then a script with PyYAML put a new version of the database into it:

```console
$ cat compose.yml
services:
  db:
    image: postgres:18
  web:
    image: nginx:1.27
    ports:
    - 80:80
```

## Get them back

`git diff` shows nearly every line now. `ymlio diff` says what is different in meaning:

```console
$ git show HEAD:./compose.yml | ymlio diff - compose.yml
~ services.db.image: postgres:17 -> postgres:18
```

So only one value is new. Keep the file of the script beside yours, take the old one from git, and change this value in it:

```console
$ mv compose.yml script.yml
$ git restore --source HEAD compose.yml
$ ymlio set compose.yml services.db.image postgres:18
changed compose.yml (1 line changed, 8 stay exactly as they are)
$ ymlio diff compose.yml script.yml
no difference in meaning
$ git diff --unified=0 HEAD | tail -n 2
-    image: postgres:17
+    image: postgres:18
$ rm script.yml
```

"No difference in meaning" says that nothing of the script is missing, and all comments are there again.

If the damage is already in a commit, name the last good one everywhere in place of `HEAD`, such as `HEAD~3`.
`git log --oneline -- compose.yml` lists the commits of the file. Without git, take the file from a backup.

## If more is different

`~` is a changed value, `+` a new one, and `-` one that is only in the old file. Do everything with `set` first, and then delete all paths
in one call, because the numbers in brackets change when an item is gone:

<!-- run
printf 'services:\n  web:\n    image: nginx:1.27\n    ports:\n      - 80:80\n      - 81:81\n      - 443:443 # for everybody\n' > compose.yml
printf 'services:\n  cache: {image: redis:8, restart: always, init: true, read_only: true, command: redis-server --save 60 1}\n  web:\n    image: nginx:1.27\n    ports: [443:443, 8443:8443]\n' > script.yml
-->
```console
$ ymlio diff compose.yml script.yml
- services.web.ports[0]: 80:80
- services.web.ports[1]: 81:81
+ services.web.ports[1]: 8443:8443
+ services.cache: map with 5 keys
$ ymlio set compose.yml 'services.web.ports[+]' 8443:8443 services.cache "$(ymlio get script.yml services.cache)"
note: compose.yml: services.cache is a new key
changed compose.yml (2 lines added, 7 stay exactly as they are)
$ ymlio delete compose.yml 'services.web.ports[0]' 'services.web.ports[1]'
changed compose.yml (2 lines removed, 7 stay exactly as they are)
$ ymlio diff compose.yml script.yml
no difference in meaning
```

- A new item gets `[+]`, the end of the list. With its number, `set` replaces the item that has this place now.
- If a new item is not the last one, or a line starts with `>` because an item is at another place, open the list with
  `ymlio edit compose.yml services.web.ports`.
- If `ymlio diff` only says `map with 5 keys`, or cuts a long value with `…`, take it from the file of the script, as `services.cache` here.

PyYAML [reads some words and numbers in its own way](surprising-values.md) and writes down what it understood. So there can be lines that
nobody wanted, such as `mode: 0644 -> 420`. In a GitHub workflow, it makes `true:` out of the key `on:`, and `ymlio diff` shows a line with
`- on:` and one with `+ true:`. Leave all these out, and only they are left in the last `ymlio diff`.

## So that it does not happen again

| What you use | What it does | What to do |
|---|---|---|
| PyYAML | `yaml.dump` writes the file from the data, and the comments are not in there | call `ymlio set`, as below |
| [yq](https://github.com/mikefarah/yq) | keeps nearly all comments and drops most blank lines, [with numbers](comparison.md#change-one-value) | `ymlio set FILE services.db.image postgres:18` |
| [ruamel.yaml](https://pypi.org/project/ruamel.yaml/) | keeps comments, but can change [other lines](comparison.md#change-one-value) | call `ymlio set`, as below |
| The editor of Home Assistant | writes `automations.yaml` again after each change | leave that file to the editor, see below |

In a Python script, let ymlio do the writing:

```python
import subprocess

subprocess.run(["ymlio", "set", "compose.yml", "services.db.image", "postgres:18"], check=True)
```

**Home Assistant** says that `automations.yaml` [belongs to its editor](https://www.home-assistant.io/docs/automation/yaml/). Write a note
into the `description` of the automation, because that is a value and stays. Automations that you write by hand keep their comments in
`configuration.yaml`, below a key with a name of its own, such as `automation kitchen:`.

---

Next: [change a value and keep the comments](changing-values.md)
