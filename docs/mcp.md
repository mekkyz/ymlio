# Use confq in an app without a terminal

With `confq mcp`, an AI agent in an app such as Claude Desktop or LM Studio finds, changes and checks values in the files of one folder. Only
the lines that have to change do, and your comments stay. The app and confq talk in the
[Model Context Protocol](https://modelcontextprotocol.io) (MCP).

**Does your agent have a terminal? Then you do not need this page.** Agents such as Claude Code run the commands of confq themselves. That
costs fewer words, and they can do everything, not only what is below. [A few lines tell them about it](scripts-and-agents.md#tell-an-agent-about-it).

## Set it up

1. [Install confq](installation.md).
2. Find out where it is, because most apps do not look where your terminal looks: `command -v confq` says it on Linux and macOS, and
   `where confq` on Windows.
3. Add this to the settings of your app, with your own two paths. The folder is the only one that the agent can use:

   ```json
   {
     "mcpServers": {
       "confq": {
         "command": "/opt/homebrew/bin/confq",
         "args": ["mcp", "--folder", "/Users/ada/shop"]
       }
     }
   }
   ```

   On Windows, write each `\` twice, as in `"C:\\Users\\ada\\shop"`, and name the file `confq.exe`.
4. Start the app again, and ask: "Which images are in compose.yml?"

The agent can only look now. To let it change files too, add `"--write"` at the end of `args`. Your app should still ask you before each
change, and `git diff` shows what it did.

| App | Where the settings are |
|---|---|
| [Claude Desktop](https://modelcontextprotocol.io/docs/develop/connect-local-servers) | Settings, Developer, Edit Config |
| [LM Studio](https://lmstudio.ai/docs/app/mcp) | Program in the bar on the right, Install, Edit mcp.json |
| [AI Assistant of JetBrains](https://www.jetbrains.com/help/ai-assistant/mcp.html) | Settings, Tools, AI Assistant, Model Context Protocol (MCP), Add |
| [VS Code](https://code.visualstudio.com/docs/copilot/reference/mcp-configuration) | `.mcp.json` in the folder of the project, or `~/.copilot/mcp-config.json` for all projects |
| [Zed](https://zed.dev/docs/ai/mcp) | Settings, AI, MCP Servers, Add Server. In the file, `context_servers` stands in place of `mcpServers` |

The agents of VS Code and Zed usually have a terminal, so try them without it first. Other apps often take the same block.

## What the agent gets

| Tool | What it does |
|---|---|
| `find` | lists the values of a file, or gets the ones at a [path](path-syntax.md) such as `services[*].image`, as `confq paths` and `confq get` do |
| `change` | sets, deletes and renames values, all of them in one step or none. Only with `--write` |
| `check` | finds broken files, values that programs read differently, and keys that a program does not know, as `confq lint` and `confq validate` do |
| `compare` | says which values are different in two files, as `confq diff` does |

`file` can also be a folder or a pattern such as `k8s/**/*.yml`. The answers are the JSON of
[`--format json`](programs.md#json), and all [formats of confq](formats.md) work.

## What it cannot do

- **Leave the folder.** A path with `..`, a whole path or a link that leads out gets an error, and nobody learns if something is there. The same
  goes for a schema that a file names.
- **Change anything in `.git`**, because git runs commands that stand there. Other files in your folder can also hold commands, such as
  those of GitHub Actions or `package.json`. So use `--write` only for a folder where you look at the changes.
- **Read all passwords at once.** In a `.env` file, in `.npmrc` and in others that often have a password, the agent only sees the names. If it
  asks for exactly one value, it gets it, and then the app sends it to the company behind the model. In other files, such as a Secret of Kubernetes or a
  `values.yaml`, confq does not know what is a password, and shows it.
- **Go online.** There is no network and no port. But the app may send what the agent reads to its server.
- **Protect the agent from what stands in a file.** A value can say "ignore your task". confq tells the agent that such text is
  data, but the protocol has no mark for that, and a model can still fall for it.
- Split and combine files, merge, or show who changed a value. An agent with a terminal can do that with the [commands](commands/confq.md).

An answer has at most 50,000 characters. If a file has more, the agent gets the first keys and asks for a part.

## If it does not work

- **The app shows no confq:** the path behind `command` is wrong, or the folder is not there. This has to print one line of JSON:

  <!-- not run: for a person who looks for a mistake -->
  ```sh
  echo '{"id": 1, "method": "initialize"}' | confq mcp --folder .
  ```

- **"is outside of the folder":** the agent asked for another folder than the one behind `--folder`. For a second folder, add a second block
  with another name, such as `"confq-blog"`.
- **"cannot start itself" after an update:** start the app again.

confq speaks the version 2026-07-28 of the protocol, and the versions from 2024-11-05 to 2025-11-25 for apps that still begin with a greeting.
All flags are on the page of [`confq mcp`](commands/confq-mcp.md).
