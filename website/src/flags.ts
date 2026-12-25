/** `--into` without a break after its two dashes, and paths without one after a slash, if they fit on a small phone. */
export const wholeWords = () => /(?<!\S)(?=\S*\/)\S{1,30}(?!\S)|(?<![\w-])--?[a-z][\w-]*/gi;

export const withWholeWords = (html: string) => html.replace(wholeWords(), '<span class="whole">$&</span>');
