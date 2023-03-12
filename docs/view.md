# The interactive view

`ymlio FILE` opens it, and only `ymlio` lets you choose a file first. The tree is on the left, the real text on the right, and both
follow each other. The last line always shows the keys that work at this place.

![The changed lines before they are saved, and below them the same change as a command](pictures/save.png)

| Key | What it does |
|---|---|
| arrows, `j` `k` | one line up or down, and open or close |
| `space`, `+` `-` | open or close, or everything below it |
| `J` `K` | the next or the last entry at the same level |
| `g` `G`, `ctrl-d` `ctrl-u` | top, end, half a page |
| `tab` | change between tree and text. In the text, left and right move long lines sideways |
| `/`, then `n` `N` | find names, values and comments, several words are possible |
| `w` | the next trap, such as `no` or `3.10` |
| `c` | the next change |
| `enter` | change a value |
| `i`, `e` | edit this part here, or in `$EDITOR` |
| `a`, `d` | add an entry, delete one |
| `t` | put quotes around a text |
| `u`, `U` | undo, redo |
| `p` | take a map or a list apart into files |
| `h` | older values from git |
| `y`, `Y` | copy the path, copy the value |
| `s` | look at the changed lines, then save |
| `r` | in a broken file: take over the possible repair |
| `ctrl-l` | draw everything again, if another program has written into the terminal |
| `?`, `q` | all keys, quit |

The mouse works too: click, double click, the wheel, and a click on a key name in the last line. With shift held down, the terminal
marks text as usual. `--no-mouse` leaves the mouse to the terminal.

`y` and `Y` send the text to the terminal, which puts it into the clipboard. Some terminals do not allow that or ask first, and
ymlio cannot know it. If nothing arrives, mark the text with the mouse, or use `ymlio get`.

## Saving

Nothing is written before you have seen the changed lines. Below them stands the same change as a command, ready for a script.
If another program changed the file in the meantime, nothing is overwritten. `r` reads the new file and makes your changes there.
An item of a list is found by its `name`, `id` or content, and a document by its kind and name. If that is not certain, nothing is
changed and the message names the place.

If somebody removed the file, `s` writes it again. A text from standard input (`ymlio -`) cannot be saved, but `s` shows your changes
as a command.

If the terminal is closed, unsaved changes are lost.

## Without colours, without a screen

- `NO_COLOR=1` shows signs (`~` `+` `-` `!`) in place of colours. `--theme dark`, `light` or `terminal` chooses the colours.
- `ymlio FILE --plain` asks and answers line by line and sends no control sequences, for screen readers. `read` reads out a whole
  value with its comments, `more` goes on with a long list, and `help` has all commands.
- In a pipe or on a build server there is no view: `ymlio compose.yml | grep image` prints paths and values.
