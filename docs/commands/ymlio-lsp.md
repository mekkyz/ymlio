# ymlio lsp

Show the findings of lint and validate in an editor, while you type.

```text
ymlio lsp [OPTIONS]
```

An editor starts this command and talks to it over standard input and output, in the Language Server Protocol. The settings for your editor are on the page `https://ymlio.com/docs/editors`.

The findings are the ones of `ymlio lint` and `ymlio validate`, and a comment such as `# ymlio: ignore boolean-word` counts here too. ymlio never goes online, and a schema that a file names is only read from the folder that is open.

At a mistake the editor offers the possible repairs, and at a word such as no the quotes, true or false, or a comment that allows it. At a key such as replcias, it offers the right one. Nothing changes before you choose one, and only the editor writes the file. If you ask your editor about a value, it shows what `ymlio why` says. It can also rename a key, as `ymlio rename` does.

In a file that `ymlio validate` knows by itself, the editor also offers the keys and values that fit at the cursor, and says what a key is for.

In a TOML file, it only shows the findings of `ymlio lint` and renames keys.

The exit code is 0 after the editor has said goodbye, and 1 if it just stops.

## Examples

<!-- not run: an editor starts it and talks to it -->
```sh
ymlio lsp
ymlio lsp --ignore boolean-word,lost-zero
```

Where the settings for your editor belong is in [See mistakes in your editor while you type](../editors.md).

## Flags

### `--ignore`

`--ignore <RULE,...>`

Leave out the findings of these rules.
