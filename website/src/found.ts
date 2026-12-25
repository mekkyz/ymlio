/** The part of a text in the brackets of a pattern, or all that fits a pattern without brackets. */
export const found = (text: string, pattern: RegExp): string => {
  const match = text.match(pattern);
  const value = match?.[1] ?? match?.[0];
  if (!value) throw new Error(`no text fits ${pattern}`);
  return value;
};
