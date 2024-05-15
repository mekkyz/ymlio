# ymlio for YAML

- Marks a mistake at the line where it is, and repairs it with a click.
- Warns of values that programs read differently, such as `no` and `3.10`.
- Splits a large file into parts and puts changed parts back.

There is nothing else to install, and your files stay on your computer.

## Repair a broken file

![A compose file without a colon after "image". This line is marked, and the menu offers to write the colon.](https://raw.githubusercontent.com/mekkyz/ymlio/main/editors/vscode/pictures/repair.png)

Click the light bulb or press `Ctrl+.` (`Cmd+.` on macOS). The most likely repair comes first. You also find it as `ymlio: Repair File` in the
command palette, which goes to the first mistake of the file.

A repair is a guess, so nothing is ever repaired without a click, also not when you save.

## Values that programs read differently

![Four marked values: 3.10, 01234, #ff8800 and no. The message says that programs with YAML 1.1 read no as false.](https://raw.githubusercontent.com/mekkyz/ymlio/main/editors/vscode/pictures/trap.png)

The quick fix writes the value in quotes, or `false` instead of `no`. If the value is meant like that, another quick fix allows it with a
comment. Here are [all rules](https://ymlio.com/docs/lint/) and [which program reads what](https://ymlio.com/docs/surprising-values/).

## Split a large file

![The folder services with five files beside compose.yml, and a message with the buttons Open and Undo.](https://raw.githubusercontent.com/mekkyz/ymlio/main/editors/vscode/pictures/split.png)

Right-click a file and choose `Split File into Parts`. Each service, each Kubernetes object or each path of an OpenAPI file becomes a file of
its own, with its comments. The large file stays as it is.

Change some parts, then choose `Put Parts Back`:

![The comparison of compose.yml with the saved file. Only the line with the image is different.](https://raw.githubusercontent.com/mekkyz/ymlio/main/editors/vscode/pictures/put-back.png)

Only the lines that you changed are different, and nothing is saved until you do it. If the large file is newer than a part, the newer text
stays. If both have changed, you can compare them and choose. A part that you delete is only deleted from the large file after a question.

## Together with other extensions

ymlio has no completion, no schemas and no formatting. [YAML by Red Hat](https://marketplace.visualstudio.com/items?itemName=redhat.vscode-yaml)
has them, and both work side by side. If another extension marks the same mistake, ymlio shows no second red line, only its repair. If that
mark is at the wrong line, ymlio adds a blue note at the right one.

## Leave rules out

```json
{
  "ymlio.ignore": ["leading-zero"],
  "[dockercompose]": { "ymlio.ignore": ["boolean-word"] }
}
```

Some things are left out without a setting, because they are normal: `become: yes` in playbooks and roles of Ansible, the key `on` in
workflows of GitHub, and `{{ }}` without quotes in files that a program fills in first, such as `service-template.yml`.

## What it does not do

- Files with templates, such as those of Helm, are not checked for mistakes. The same goes for files with more than 8 MB.
- At most 1,000 values of a file are marked.
- In a folder that you do not trust, files are checked and repaired, but not split.
- It checks open files only. For a whole folder, for git hooks and for GitHub Actions there is
  [ymlio lint](https://ymlio.com/docs/commands/ymlio-lint/), part of the [program for the terminal](https://ymlio.com/).

Something is wrong or missing? [Write an issue](https://github.com/mekkyz/ymlio/issues).
