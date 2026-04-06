# Change JSON files and keep their comments

`ymlio get`, `set`, `delete`, `rename`, `move`, `sort`, `edit`, `patch` and `lint` work in JSON files too, also with `//`, `/* */` and a comma
behind the last entry. [The comparison](comparison.md#json-with-comments) shows what other tools do with such files.

<!-- file: tsconfig.json -->
```json
{
  // what the browsers get
  "compilerOptions": {
    "target": "es5", // old browsers
    /* Modules */
    "module": "commonjs",
    "strict": true,
  },
  "include": ["src/**/*"]
}
```

```console
$ ymlio get tsconfig.json compilerOptions.target
es5
$ ymlio set tsconfig.json compilerOptions.target es2022 'compilerOptions.lib[+]' dom --create
note: tsconfig.json: compilerOptions.lib is a new key
changed tsconfig.json (1 line changed, 1 added, 9 stay exactly as they are)
$ ymlio delete tsconfig.json compilerOptions.module
changed tsconfig.json (2 lines removed, 9 stay exactly as they are)
$ cat tsconfig.json
{
  // what the browsers get
  "compilerOptions": {
    "target": "es2022", // old browsers
    "strict": true,
    "lib": ["dom"],
  },
  "include": ["src/**/*"]
}
```

A comment above an entry or behind it goes with this entry, as [in YAML](changing-values.md#delete). In `1, /* two */ 2` it belongs to the 2.
The comment at the top of the file stays, and a note says so.
If the last entry of a map or a list goes, `{}` or `[]` is left. `set` always writes a new value as JSON, so `[a, 0x1F]` becomes
`["a", 31]`, also in an empty file. It takes no value with comments, but `ymlio edit` does.

`move` and `sort` take these comments along. A comment at the top, a heading above several entries such as `/* Basic Options */` and a
comment below the last entry stay, by [the rules for YAML](changing-values.md#put-keys-or-items-in-order), and a note names them. If two
entries are on one line and have comments, `sort` stops, because it is not clear which one a comment belongs to.

## Which files are JSON

| File | How it is read |
|---|---|
| `.json`, `.jsonc`, `.code-workspace` | as JSON. Without comments, a text that is YAML but not JSON is read as YAML, as before |
| `.json5` | as JSON5, with the [limits below](#json5). A text that is YAML without brackets is read as YAML, as before |
| `.jsonl`, `.ndjson` | as [JSON Lines](#json-lines), with one value on each line |
| `.yml`, `.yaml`, also `web.yml.j2` | always as YAML, where `//` is part of a text. If it is JSON with comments, a change that would damage them stops |
| any other name, such as `.babelrc`, and `-` | as JSON with comments or as JSON Lines if it starts with `{` or `[` and makes no sense as YAML |

## Many files at once

A folder still means its `.yml` and `.yaml` files, and `get` and `paths` say in a note if it has JSON files too. A pattern that ends with
`.json` or one of the other endings finds them:

<!-- run
mkdir -p packages/web packages/api
printf '{\n  "name": "web",\n  "license": "MIT"\n}\n' > packages/web/package.json
printf '{\n  "name": "api",\n  "license": "ISC"\n}\n' > packages/api/package.json
-->
```console
$ ymlio get 'packages/*/package.json' license
ISC
MIT
$ ymlio set 'packages/**/package.json' license MIT
packages/api/package.json:3  license  changed
1 value in 1 file changed, 1 is so already
```

Write the pattern in quotes, so that your shell leaves it alone. `**` leaves out `node_modules` and hidden folders. To find files there, name
the folder in the pattern, as in `'.vscode/*.json'`.

## JSON Lines

In a `.jsonl` or `.ndjson` file, each line is a document of its own. Blank lines do not count. `--document 2` is the second value, and a
path with `[**]` finds places in all of them:

<!-- file: events.jsonl -->
```json
{"level": "info", "text": "start"}
{"level": "error", "text": "disk full", "disk": {"free": 0}}
{"level": "info", "text": "end"}
```

```console
$ ymlio get events.jsonl '[**].text' --where level=error
disk full
$ ymlio set events.jsonl disk.free 12 --document 2
changed events.jsonl (1 line changed, 2 stay exactly as they are)
$ ymlio delete events.jsonl level --all-documents
events.jsonl:1  level  removed
events.jsonl:2  level  removed
events.jsonl:3  level  removed
changed events.jsonl (2 lines changed, 1 added, 1 removed)
$ cat events.jsonl
{"text": "start"}
{"text": "disk full", "disk": {"free": 12}}
{"text": "end"}
```

`ymlio delete events.jsonl --document 2 --whole` removes a whole line. A new value always stays on its line. Such lines are also read in a `.json`
file, in standard input and in a file with a name that ymlio does not know, such as `app.log`, if each line is a whole map or list. Comments are refused.

## One file for each key

`split --json` takes a JSON file apart into `.json` files. A comment above a key or behind it goes into the file of this key:

```console
$ ymlio split tsconfig.json --at compilerOptions -o options --json
created options/target.json
created options/strict.json
created options/lib.json
the way back: ymlio combine options --into tsconfig.json --at compilerOptions --json
$ cat options/target.json
"es2022" // old browsers
```

Change these files, delete some or add new ones. `check` says what is different, and `combine` puts everything back, with the same flags:

```console
$ echo '"es2023" // since May' > options/target.json
$ echo '"nodenext"' > options/module.json
$ rm options/lib.json
$ ymlio check tsconfig.json options --at compilerOptions --json
options/target.json: ~ the whole document: es2022 -> es2023
options/lib.json: the file is missing
options/module.json: the file has no entry in tsconfig.json
tsconfig.json: 2 of 3 parts are missing or different
1 file in options is new
  tip: ymlio combine options --into tsconfig.json --at compilerOptions --json puts the parts into tsconfig.json
  tip: ymlio split tsconfig.json -o options --force --at compilerOptions --json writes the parts again
$ ymlio combine options --into tsconfig.json --at compilerOptions --json --delete
replaced: compilerOptions.target (line 4) with options/target.json
removed: compilerOptions.lib (line 6), because options/lib.json is gone
new: compilerOptions.module from options/module.json
changed tsconfig.json (1 line changed, 1 added, 1 removed, 7 stay exactly as they are)
$ cat tsconfig.json
{
  // what the browsers get
  "compilerOptions": {
    "target": "es2023", // since May
    "strict": true,
    "module": "nodenext",
  },
  "include": ["src/**/*"]
}
```

- A file has the name of its key plus `.json`, and a new file gives a key without this ending. Other files in the folder are left out.
- Some keys are no file names, such as an empty one in a `package-lock.json`, or one with `/` at its end. `--name '{index}.json'` numbers
  the files.
- A comment line directly below an entry belongs to it if an empty line follows, otherwise to the next one. Comments around the brackets
  that are taken apart stay in the file.
- `__RAW` and `__IMPORT` are keys like all others here. The parts of a JSON5 file are JSON5 too.

Without `--json` the parts are `.yml` files. They cannot hold comments with `//`, so JSON with comments needs the flag. The rest is as
in [the guide for YAML](way-back.md).

## JSON5

Single quotes, keys without quotes and numbers such as `0xFF` are read, and a new value gets double quotes. Some things that JSON5 allows
cannot be read for certain. Then ymlio stops before it writes anything, and `lint` reports the file:

- a text in single quotes with a backslash, an escape that JSON does not have, such as `\x41`, and a text over several lines
- `Infinity`, `NaN`, and hexadecimal numbers such as `0XFF` or `-0xF`
- a key without quotes that is `null`, `true` or `false`, or that has no space behind its colon

<!-- file: renovate.json5 -->
```json5
{
  extends: ['config:recommended'], // the usual rules
  prTitle: 'it\'s an update',
}
```

```console
$ ymlio set renovate.json5 prTitle update
error: renovate.json5:3: this JSON5 cannot be read: a text in single quotes with a backslash cannot be read here

  tip: write it in double quotes
```

## Find mistakes

`lint` shows the line of a missing comma, quote or bracket, and mostly a repair. It also reports YAML in a `.json` file, a key that is
there twice, a number that JavaScript [rounds](lint.md#rounded-number), [a comma too many](lint.md#extra-comma), and
[a comment in `package.json`](lint.md#comment-in-json), which npm refuses:

<!-- file: package.json -->
```json
{
  "name": "shop"
  "version": "1.0.0"
}
```

```console
$ ymlio lint package.json
package.json:3:3: This is not valid JSON: a comma is missing before this. Add it. (syntax)
package.json:3: possible repair: write a comma behind the entry above
  - 2 |   "name": "shop"
  + 2 |   "name": "shop",

  With this change the file can be read. Nothing was written, ymlio lint package.json --repair writes it.

1 finding in 1 file
```

`// ymlio: ignore duplicate-key` allows a finding, as [in YAML](lint.md#exceptions).

## After a merge of two branches

`ymlio merge` [solves conflicts in JSON files](merge.md#json-files), with the commas and comments. After `ymlio merge --install --json`, git
does it by itself.

## What does not work

- `split`, `check` and `combine --into` refuse JSON with comments without `--json`, because the parts would be YAML files.
- `combine` without `--into` makes only YAML files, and the interactive view takes a file apart only into YAML files.
- `split` cannot take a file with JSON Lines apart.
- `move` cannot put an entry into empty brackets with a comment in them.
- `patch` does not move the comments around a value along with it. A note says how many are gone.
- A template such as `a.json.j2` with `{{ }}` outside of quotes is still read as YAML, and there comments with `//` are part of a text. A change
  that would hit such a comment stops.
- `ymlio merge` needs [each entry on a line of its own](merge.md#json-files). Otherwise the conflict of git stays.
- Half of a character, such as `"\ud83d"` without its second part, is refused.
