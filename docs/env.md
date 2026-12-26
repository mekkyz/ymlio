# Change a value in .env and show no password

confq reads and changes `.env` files with the same commands as YAML. Only the value that you name changes, and only `get` shows a value.

<!-- file: .env -->
```ini
# The shop

# where it listens
export PORT=8080   # the same as in compose.yml
DB_USER=shop
DB_PASSWORD="s3cret pass"
DB_URL=postgres://${DB_USER}@db/shop
```

```console
$ confq set .env PORT 9090
.env:4  PORT  changed
changed .env (1 line changed, 6 stay exactly as they are)
$ confq get .env PORT
9090
$ confq paths .env
note: only names are listed, because the values can be passwords, 'confq get FILE NAME' shows one
PORT
DB_USER
DB_PASSWORD
DB_URL
```

The export, the quotes and the comments stay. `set` puts a new name at the end of the file. A name that looks like a typo needs `--create`:

```console
$ confq set .env DB_USR ada
error: .env: there is no key DB_USR, and it looks like a typo of DB_USER

  tip: did you mean confq set .env DB_USER <value>
  tip: --create adds it as a new key
```

`<value>` stands there because no message repeats a value, also not the one that you have typed.

## What is never shown

A `.env` file is full of passwords, and the output of a command often ends in the log of a build server. So apart from `get`, no command
that looks into it prints a value: `paths` lists the names, and `set --dry-run`, `diff` and `log` say only which names change. With
`--format json`, `value` and `data` are `null` in `paths`, and `old` and `new` are missing.

```console
$ confq set .env DB_PASSWORD 'other pass' --dry-run
.env:6  DB_PASSWORD  changed
dry run, nothing was written
```

`combine` and `merge` with three files are different, because their result is a whole file. What they print has every value in it, also with
`--dry-run`, and so has the output of a command with `-` as `FILE`:

<!-- file: mail.env -->
```ini
SMTP_PASSWORD=s3cret
```

```console
$ confq combine mail.env --stdout
mail.env:
  __RAW: |
    SMTP_PASSWORD=s3cret
```

A comment can have an old password in it, so nobody sees comments without asking either. `confq get .env PORT --comments` shows [the
comments at a name](scripts-and-agents.md#comments-at-a-value), except the ones that could be a password.

## A password that is not in your command

A value that you type is in the history of your shell, and other users of the machine can see it in the list of programs. With `--stdin`, the
value comes from a pipe or a file:

<!-- file: password.txt -->
```text
other pass
```

```console
$ confq set .env DB_PASSWORD --stdin < password.txt
.env:6  DB_PASSWORD  changed
changed .env (1 line changed, 6 stay exactly as they are)
```

<!-- not run: needs the program pass with a password in it -->
```sh
pass show shop/db | confq set .env DB_PASSWORD --stdin
```

- This works in every file that `set` knows, also in YAML, JSON and TOML, and there too no message and no `--dry-run` shows the old or the new
  value.
- The value is always a text, exactly as it comes in. So `0123`, `"x"` and `a # b` stay what they are.
- One line break at the end is not a part of it, because `echo` and most editors add one. All other line breaks and blanks stay. For a key
  file that needs its last line break, add an empty line: `(cat key.pem; echo) | confq set k8s/secret.yml 'stringData."tls.key"' --stdin`.
- If nothing comes in, nothing is written, because then mostly the command in front of the pipe has failed.
- `--stdin` is for one path in one call, and for `FILE:LINE`. A pattern gives all its files the same value.
- `-` as VALUE is the text `-` and no standard input.

## Many files

A pattern in quotes changes several files, all of them or none:

<!-- file: api/.env.local -->
```ini
PORT=8081
TOKEN=abc
```

<!-- file: api/.env.example -->
```ini
PORT=
TOKEN=
```

```console
$ confq set '**/.env*' PORT 80 --dry-run
note: api/.env.example is left out as an example, name a file or '.env.example' in the pattern to add it
.env:4            PORT  changed
api/.env.local:1  PORT  changed
2 values in 2 files would change. Nothing was written.
```

Files with `example`, `sample`, `template`, `dist` or `schema` in their name are mostly in git, and a password does not belong there. So a
pattern finds them only if it has this word itself, as in `'**/.env.example'`. `.envrc` is a script and no `.env` file. A folder still means
only its YAML files.

`--create --where HOST` adds a new name in every file that has `HOST`.

## Delete, rename and check

```console
$ confq rename .env DB_USER DB_NAME --dry-run
note: .env: line 7: DB_USER is DB_NAME now, but this value still uses the old name, nothing changes there
.env:5  DB_USER  renamed to DB_NAME
dry run, nothing was written
```

`delete` takes the comment directly above a name with it. If another name follows on the next line, the comment stays, because it can be the
heading of all of them. If a name is there twice, `delete .env:12` deletes the one on line 12.

`lint` finds a name that is there twice, a quote that is never closed or probably [only by the wrong one](#a-missing-quote), the marks of a
merge conflict, and lines in which no program finds a name. It says nothing about lines that only some programs can read.

`diff` compares the values and not the lines, so another order or other quotes are no difference:

<!-- file: old.env -->
```ini
DB_USER='shop'
PORT=80
DEBUG=1
```

```console
$ confq diff old.env .env
~ PORT
- DEBUG
+ DB_PASSWORD
+ DB_URL
```

`log` lists the commits that changed a value, if the file is in git. [How it works](log.md) is the same as for YAML.

## Programs do not agree

There is no standard for `.env` files. `docker run --env-file` takes a line as it is, bash runs the file as a script, and the packages for
other languages are in between:

| Line | `docker run` | bash | Packages |
|---|---|---|---|
| `A="b c"` | `"b c"`, with the quotes | `b c` | `b c` |
| `A=b c` | `b c` | an error | `b c` |
| `A=b # c` | `b # c` | `b` | `b` |
| `A=b#c` | `b#c` | `b#c` | `b` for Node and Ruby, `b#c` for Python, Go and Docker Compose |
| `export A=b` | an error | `b` | `b` |
| `A = b` | an error | an error | `b` |
| `A=$B` | `$B` | the value of `B` | the value of `B` for Ruby, Go and Compose, for Python only with `${B}`, never for Node |
| `A="$B"` | `"$B"`, with the quotes | the value of `B` | as in the line above |
| `A="b\nc"` | `"b\nc"`, with the quotes | `b\nc` | two lines, but `b\nc` for Ruby |
| `A="b"c` | `"b"c` | `bc` | four different answers |
| `A: b` | an error | an error | `b` for Ruby, Go, Compose and the package `dotenv` for Node, nothing for Python and `node --env-file` |
| `A` | the value from outside | an error | nothing, the value from outside for Docker Compose, or an error for Go |

"Packages" are `dotenv` and `--env-file` for Node, `python-dotenv`, `dotenv` for Ruby, `godotenv`, and the reader of Docker Compose, all in
their versions of December 2026.

So confq writes a value in a form that bash and all these packages read in the same way: without quotes if possible, else in `'` or `"`.
Quotes that are there stay. For new quotes, a note says that `docker run --env-file` takes them as a part of the value. If there is no such
form, as for a value with `'` and `"` in it, nothing is written. A line that programs read in different ways, such as `A="b"c`, is not
changed either. `get` shows the text in the file, and one note if programs make something else of it.

A new value stands directly behind the `=`, also in place of `A= b`, because bash runs that `b` as a command and shows it in its error.

## A missing quote

Without its second quote, a value goes on to the next quote, which belongs to something else. The names in between are only a part of it:

<!-- file: open.env -->
```ini
HOST="db
PORT=1
USER="shop"
```

```console
$ confq set open.env PORT 2
error: open.env: PORT is on line 2, but the quote on line 1 is closed only on line 3, probably by the wrong one

  tip: close the quote on line 1 first
```

If a line inside of a value looks like `NAME=value` or `NAME: value`, confq reads the file in two ways, as it is and as if the value ended
above this line. The way that comes first to something that a right file never has is the wrong one:

- a text behind the quote that closes a value over several lines, such as `shop` above,
- a quote that is never closed,
- a line without a name that starts with a quote or has only one, such as the last line of a private key in quotes,
- a line of a private key or of JSON directly below a value that ends with `NAME=`.

If only a single quote such as the one in `SIZE=5"` is strange, it is not clear which way is right. In both cases, the value is in doubt:

- `lint` names the line where it starts and the line of the quote that closes it.
- `set` and `delete` do not change it.
- `get`, `set`, `delete` and `rename` do not take a name that is hidden in it, and name its line. If the same name stands outside of it too,
  only `get` takes that one, and a note says so.
- All other names can be changed as usual.

confq says that a quote is probably the wrong one only if bash finds no end for one either and no other line can have the open one. If a
value in doubt is right, the comment `# confq: ignore syntax` above it turns the finding of `lint` off, and you change the value by hand.

If the first way is right, all lines are a part of the value, as in a private key or in a small INI file in quotes. So `set` adds a name
from there as a new one. This can be wrong if the next quote stands at the end of a line by chance, as in the comment `# size 5"`, so a note
names the last line of the old value if `set` or `delete` removes a line such as `NAME=value` in it.

If the closing quote stands directly behind `NAME=`, also in a comment, `set` and `delete` never change the value, because this quote can
still be the first one of that name. If no other quote follows an open one at all, nothing in the file can be changed, and the message names
its line.

In the middle of a value without quotes, only bash knows a quote. After `A=it's`, it reads the lines below as a part of `A`, up to the next
`'`, and its error message can show a password from there. If you change such a line below, a note names the line with the quote.

## In a script

The modules for [Python](python.md) and [JavaScript](javascript.md) read and change `.env` files too. A number such as `8080` is written as
it is, `get` returns every value as a text, and `paths` has no values.

## What does not work

- Only `get`, `paths`, `set`, `delete`, `rename`, `lint`, `diff` and `log` know `.env`. All other commands say so and change nothing, but
  `combine` takes the whole file as a text, and `merge` with three files joins its lines as git does. `confq .env` lists the names and does
  not open the view, because it would show the values.
- `.ini`, `.npmrc` and similar files are [INI files](ini.md), with a page of their own.
- Standard input (`-`) has no name, so say what it is with [`--language env`](formats.md#standard-input). Without it, it is read as YAML,
  and only `diff` reads it like the other file.
- A file such as `web.env` that has `PORT: 80` in it, and nothing else, is YAML and is read as YAML.
- A name with a dot, such as `spring.port`, can be read, changed and deleted, but not added.

---

Next: [change a value in an INI file](ini.md)
