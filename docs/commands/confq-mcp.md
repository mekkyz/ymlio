# confq mcp

Let an app with an AI agent find, change and check values in one folder.

```text
confq mcp --folder FOLDER [OPTIONS]
```

An app starts this command and talks to it over standard input and output, in the Model Context Protocol. The settings for your app are on the page `https://confq.dev/docs/mcp`. An agent with a terminal does not need it, because it can run confq itself.

The agent only gets to the files in `FOLDER`, also through links. It can find, check and compare values, and change them only with `--write`. It sees a value of a `.env` file, or of another one that often has passwords, only if it asks for exactly this value.

There is no network and no port, and the command ends with the app.

## Examples

<!-- not run: an app starts it and talks to it -->
```sh
confq mcp --folder .
confq mcp --folder /home/ada/shop --write
```

The settings for your app, and what an agent can do then, are in [Use confq in an app without a terminal](../mcp.md).

## Flags

### `--folder`

`--folder <FOLDER>`

The only folder that the agent can use.

### `--write`

Let the agent change files too.
