# The interactive view

`ymlio FILE` shows a YAML file in the terminal, to look around, search and change values. `ymlio` alone lets you choose a file first. The
tree is on the left, the text on the right, and they move together. The last line shows the keys that work where you are.

![The changed lines before they are saved, and below them the same change as a command](pictures/save.png)

| Key | What it does |
|---|---|
| arrows, `j` `k` | one line up or down, and open or close |
| `space`, `+` `-` | open or close, or everything below it |
| `J` `K` | next or previous entry at the same level |
| `g` `G`, `ctrl-d` `ctrl-u` | top, end, half a page |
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

The mouse works too, also on the key names in the last line. Hold shift to select text as usual, or turn the mouse off with
`--no-mouse`.

`y` and `Y` copy through the terminal, and some terminals do not allow that. If nothing arrives, select the text with the mouse or
use `ymlio get`.

## Saving

`s` shows the changed lines first, and below them the same change as a command for a script.

If another program changed the file in the meantime, nothing is overwritten. `r` then reads the new file and makes your changes there.
It finds the items of a list by `name`, `id` or content, and documents by kind and name. If some of your changes do not fit there or
their place is not certain, they are named, and `r` makes only the others. `y` copies your changes as a command before that.

If the file was deleted, `s` writes it again. A text from standard input (`ymlio -`) cannot be saved, but `s` shows your changes as a
command. If you close the terminal, unsaved changes are lost.

## Without colours or a screen

- `NO_COLOR=1` shows signs (`~` `+` `-` `!`) instead of colours. `--theme dark`, `light` or `terminal` picks the colours.
- `ymlio FILE --plain` works line by line without control sequences, for example with a screen reader. `help` lists its commands.
- In a pipe or on a build server, `ymlio compose.yml | grep image` prints paths and values.
