// The colours of playground/page.css for the blocks of code.
type Palette = Record<"back" | "letters" | "faint" | "key" | "text" | "number" | "word" | "alias" | "comment", string>;

const theme = (name: string, type: "light" | "dark", palette: Palette) => {
  const { back, letters, faint, key, text, number, word, alias, comment } = palette;
  const colour = (foreground: string, scope: string[], fontStyle?: string) => ({ scope, settings: { foreground, fontStyle } });
  return {
    name,
    type,
    palette,
    colors: { "editor.background": back, "editor.foreground": letters },
    tokenColors: [
      colour(faint, ["punctuation", "keyword.operator"]),
      colour(key, ["entity.name.tag", "entity.name.function", "support.function", "entity.name.command"]),
      colour(text, ["string", "punctuation.definition.string"]),
      colour(letters, ["string.unquoted.argument", "constant.other.option"]),
      colour(number, ["constant.numeric", "constant.other.timestamp"]),
      colour(word, ["constant.language", "variable", "keyword.control"]),
      colour(alias, ["entity.name.type.anchor", "variable.other.alias"]),
      colour(comment, ["comment", "punctuation.definition.comment"], "italic"),
    ],
  };
};

export const light = theme("confq-light", "light", {
  back: "#f7f7f7",
  letters: "#24292e",
  faint: "#5e6062",
  key: "#0b57a4",
  text: "#1a6b33",
  number: "#9a4a00",
  word: "#7a3fb0",
  alias: "#0a6a70",
  comment: "#5a6169",
});

export const dark = theme("confq-dark", "dark", {
  back: "#242628",
  letters: "#d8dad8",
  faint: "#9d9e9e",
  key: "#8ab4f8",
  text: "#a8d08d",
  number: "#f0b27a",
  word: "#d7a6f0",
  alias: "#7fd1c9",
  comment: "#979fa8",
});
