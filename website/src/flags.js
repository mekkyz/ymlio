/** A line breaks before `--into`, and not behind its two dashes. */
export const flags = () => /(?<![\w-])--?[a-z][\w-]*/gi;

export const withWholeFlags = (html) => html.replace(flags(), '<span class="whole">$&</span>');
