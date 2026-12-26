# Change a value in an INI file

confq reads and changes `.ini`, `.cfg` and `.conf` files with the same commands as YAML. A path is the section, a dot and the key.

<!-- file: app.ini -->
```ini
; the shop
[server]
port = 8080   ; the same as in compose.yml
host = "shop.example"

[log]
level = info
```

```console
$ confq set app.ini server.host www.example
changed app.ini (1 line changed, 6 stay exactly as they are)
$ confq set app.ini log.file shop.log
note: app.ini: log.file is a new key
changed app.ini (1 line added, 7 stay exactly as they are)
$ confq paths app.ini
server.port	8080
server.host	www.example
log.level	info
log.file	shop.log
$ confq get app.ini server
port = 8080   ; the same as in compose.yml
host = "www.example"
```

The comments, the quotes and the blanks around `=` stay, and a new key is written like the one above it. A new section needs `--create`:

```console
$ confq set app.ini cache.size 10
error: app.ini: there is no section cache, --create adds it
$ confq set app.ini cache.size 10 --create --dry-run
note: app.ini: cache.size is a new key
--- app.ini
+++ app.ini (changed)
@@ -6,3 +6,6 @@
 [log]
 level = info
 file = shop.log
+
+[cache]
+size = 10
dry run, nothing was written (3 lines added, 8 stay exactly as they are)
```

`delete` and `rename` take a key or a whole section. A comment directly above it goes with it:

```console
$ confq rename app.ini log logging
changed app.ini (1 line added, 1 removed, 7 stay exactly as they are)
$ confq delete app.ini logging.file
changed app.ini (1 line removed, 7 stay exactly as they are)
```

`lint` finds a key that is there twice in one section, `diff` compares the values and not the lines, and [`log`](log.md) shows who changed
a value.

## Names with a dot

Many sections and keys have a dot in their name. You can type the path as it is, confq finds the right section. In what confq prints, such a
name has quotes, and with them the path is always clear:

<!-- file: logging.conf -->
```ini
[handlers.file]
log.level = info
```

```console
$ confq get logging.conf handlers.file.log.level
info
$ confq paths logging.conf
"handlers.file"."log.level"	info
```

PHP and npm make a list of the lines with a name such as `extension[]`. In a path, `[0]` is the first of them and `[+]` a new one:

<!-- file: php/modules.ini -->
```ini
[php]
extension[] = curl
extension[] = gd
```

```console
$ confq set php/modules.ini 'php.extension[][+]' intl
changed php/modules.ini (1 line added, 3 stay exactly as they are)
$ confq paths php/modules.ini
php."extension[]"[0]	curl
php."extension[]"[1]	gd
php."extension[]"[2]	intl
$ confq delete php/modules.ini 'php.extension[][0]'
changed php/modules.ini (1 line removed, 3 stay exactly as they are)
```

If a key and a section are both called `home`, `home.title` works, and `set` with `home` changes the key. `delete` and `rename` need a line
there, as in `confq delete app.ini:3`.

## Files of Python tools

`setup.cfg`, `tox.ini`, `pytest.ini`, `mypy.ini`, `.flake8`, `.coveragerc`, `.pylintrc` and `.pypirc` are read as Python does it. There, a
value can have several lines, and quotes are a part of it:

<!-- file: setup.cfg -->
```ini
[metadata]
name = shop

[options]
install_requires =
    flask>=3
    # for the cart
    redis
```

```console
$ confq get setup.cfg options.install_requires

flask>=3
redis
$ confq set setup.cfg options.python_requires '>=3.10'
note: setup.cfg: options.python_requires is a new key
changed setup.cfg (1 line added, 8 stay exactly as they are)
```

`set` replaces a value of several lines with one line, and `delete` takes all of its lines. confq does not write a new value with several
lines.

## Files of git

`.gitconfig`, `.git/config` and `.gitmodules` are read as git does it, with the names that `git config` has. `[remote "origin"]` is
`remote.origin`:

<!-- file: .gitmodules -->
```ini
[submodule "lib/cart"]
	path = lib/cart
	url = https://git.example/cart.git
[submodule "lib/mail"]
	path = lib/mail
	url = https://git.example/mail.git
```

```console
$ confq get .gitmodules 'submodule[*].url'
https://git.example/cart.git
https://git.example/mail.git
$ confq set .gitmodules submodule.lib/cart.branch main
note: .gitmodules: submodule.lib/cart.branch is a new key
changed .gitmodules (1 line added, 6 stay exactly as they are)
$ confq get .gitmodules submodule.lib/cart
	path = lib/cart
	url = https://git.example/cart.git
	branch = main
```

A key that is there several times, such as `remote.origin.fetch`, is a list: `[0]` is the first line, and `[+]` adds one. Quotes and `\` are
written where git needs them. `rename .git/config remote.origin upstream` changes only the header, and a note names the lines that still use
the old name. confq does not look into the files that `[include]` names.

## Files with a token

`.npmrc`, `.pypirc`, `.my.cnf`, `odbc.ini`, `.aws/credentials`, `.gitconfig` and `.git/config` often have a password or a token in them. As
for [`.env` files](env.md#what-is-never-shown), only `get` shows a value there:

<!-- file: .npmrc -->
```ini
//registry.npmjs.org/:_authToken=npm_s3cret
save-exact=true
```

```console
$ confq paths .npmrc
note: only names are listed, because the values can be passwords, 'confq get FILE NAME' shows one
"//registry.npmjs.org/:_authToken"
save-exact
$ confq set .npmrc //registry.npmjs.org/:_authToken npm_other --dry-run
.npmrc:1  "//registry.npmjs.org/:_authToken"  changed
dry run, nothing was written
```

In all of them but the files of git, a line without `=` only counts as a name if it can be a switch such as `save-exact`. Any other one
could be a token behind a forgotten `=`, so `lint` finds the line, and no message repeats it.

With `--stdin`, a new token is [not in your command](env.md#a-password-that-is-not-in-your-command) either. In all other INI files, values
are shown as in YAML, also in `paths`, `diff` and `log`. Comments are only shown with
[`--comments`](scripts-and-agents.md#comments-at-a-value).

## Which files are INI

The name decides, and for some names the text too:

- Files that end with `.ini`, and the names above. Such a file that has a map or a list of YAML in it is read as YAML.
- Files that end with `.conf`, `.cfg` or `.cnf`, if they have a line such as `[section]` and every other line is a comment, a key with a
  value, or a single word. The files of nginx, Apache and many others have the same ending and are no INI:

<!-- file: nginx.conf -->
```text
events {
  worker_connections 1024;
}
```

```console
$ confq get nginx.conf events.worker_connections
error: nginx.conf: this is neither YAML nor INI, because it has no line such as [section]
```

In `my.cnf`, lines with `!include` and `!includedir` stay where they are. confq does not look into the files that they name, and a value
there can win over the one that you set.

`php.ini`, `.editorconfig`, `.properties` and the files of systemd such as `shop.service` have rules of their own, and confq does not know
them.

## Programs do not agree

There is no standard for INI. Seven readers were tried in December 2026: `configparser` and `iniparse` for Python, `git config`, PHP, the
package `ini` of npm, `ini.v1` for Go and `inifile` for Ruby.

| Line | What they read |
|---|---|
| `a = 1 ; c` | `1`, but `1 ; c` for `configparser` |
| `a = 1 # c` | `1` for Git, npm, Go and Ruby, `1 # c` for Python and PHP |
| `a = 1;c` | `1`, but `1;c` for Python |
| `a = "b c"` | `b c`, but with the quotes for Python |
| `a: b` | `b` for Python and Go, something else or an error for the others |
| `a = 1` and an indented `2` below it | two lines for Python, `1` or an error for the others |
| `a = 1\` and `b = 2` below it | one value for Git, Go and Ruby, two for the others |
| `a` | nothing, `true` or an error |
| `a = 1` and `a = 2` | `2`, an error for `configparser` |
| `[s]` twice | one section, an error for `configparser`, only the second one for PHP |

So `set` stops where these programs would read the new line in different ways, and writes nothing:

```console
$ confq set app.ini server.port '80 ; 81'
error: app.ini: programs do not agree how the new value of server.port is written

  tip: write it in quotes by hand if your program knows them, then set keeps the quotes
```

- A value with ` ;`, `#`, quotes or a line break in it. If the old value is in quotes, `;` and `#` can be in the new one.
- A value that goes on in the next line, with an indent or a `\`. The files of Python tools do not have this stop.
- A new key that differs from one that is there only in upper and lower case, because many programs see one key there.
- A key that is there twice. `confq delete app.ini:12` deletes the one on line 12.

## What does not work

- Only `get`, `paths`, `set`, `delete`, `rename`, `lint`, `diff` and `log` know INI. All other commands say so and change nothing, but
  `combine` takes the whole file as a text, and `merge` with three files joins its lines as git does.
- `diff` and `log` compare a name that is there twice line by line. If a key and a section have the same name, `log` calls
  the key `home (key number 1)`.
- Standard input (`-`) has no name, so say what it is with [`--language ini`](formats.md#standard-input). Without it, it is read as YAML,
  and only `diff` reads it like the other file.
- Every value is a text, also `8080` and `yes`.

---

Next: [change values in TOML](toml.md)
