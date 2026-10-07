# The keys of the interactive view

`confq compose.yml` opens a file in the terminal, with the tree on the left and the text on the right. `confq compose.yml:14` starts at
that line, and `confq` alone lets you choose a YAML file first.

![The changed lines before they are saved, and below them the same change as a command](pictures/save.png)

The last line on the screen shows the keys that work where you are. All of them:

| Key | What it does |
|---|---|
| arrows, `j` `k` | one line up or down, and open or close |
| `space`, `+` `-` | open or close, or everything below it |
| `J` `K` | next or previous entry at the same level |
| `g` `G`, `home` `end` | top, end |
| `ctrl-d` `ctrl-u`, `page down` `page up` | half a page, a page |
| `tab` | switch between tree and text. In the text, left and right scroll long lines |
| `/`, then `n` `N` | search names, values and comments, also for several words |
| `w` | the next trap, such as `no` or `3.10` |
| `c` | the next change |
| `enter` | change a value |
| `i`, `e` | edit this part here, or in `$EDITOR` |
| `a`, `d` | add or delete an entry |
| `t` | put quotes around a text |
| `u`, `U` | undo, redo |
| `p` | split a map or a list into files |
| `h` | older values from git |
| `y`, `Y` | copy the path, copy the value |
| `s` | look at the changed lines, then save |
| `r` | in a broken file: use the possible repair |
| `ctrl-l` | draw the screen again |
| `?`, `q` | all keys, quit |

In a Markdown file, the view shows [the YAML at the top](markdown.md), and the page below it stays as it is.

`p` first lists the files. There `f` changes the folder, `n` changes the names, `o` allows overwriting and `enter` writes them.

The mouse works too, also on the key names in the last line. Hold shift to select text as usual, or start with `--no-mouse`. If `y`
copies nothing, your terminal does not allow it.

## Saving

`s` shows the changed lines, and below them the same change as a command for a script. `enter` writes the file and `y` copies the command.

If another program changed the file in the meantime, nothing is overwritten. `r` reads the new file and makes your changes there. If one of
them has no certain place any more, it is left out and named.

A text from standard input (`confq -`) cannot be saved, only copied as a command. If you close the terminal, unsaved changes are lost.

## Without colours or a screen

With `NO_COLOR=1` you see signs (`~` `+` `-` `!`) instead of colours. `--theme dark`, `light` or `terminal` chooses the colours.

`confq compose.yml --plain` works line by line, for example with a screen reader, and `help` lists its commands. `CONFQ_PLAIN=1` turns
this on for every file.

In a pipe or on a build server, `confq compose.yml | grep image` prints paths and values.
