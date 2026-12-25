// A file in the part of the address behind the #, which a browser never sends.

/** The most letters of a text that the page takes. */
export const largest = 1_000_000;
const longest = 12_000;

export interface Linked {
  name: string;
  text: string;
  before?: string | undefined;
  at?: string | undefined;
  part?: string | undefined;
}

/** More of it would keep the page busy for a minute, and still be a short address. */
const fits = (text: string | undefined) => text === undefined || (text.length <= 100_000 && text.split(/\r\n?|\n/).length <= 10_000);
/** Letters of every language, and nothing that belongs to a sentence or to a shell. */
const isName = (name: string) => /^[\p{L}\p{M}\p{N} ._()+@-]{1,60}$/u.test(name);

const read = (bytes: BlobPart, stream: CompressionStream | DecompressionStream) => new Response(new Blob([bytes]).stream().pipeThrough(stream)).arrayBuffer();

/** `null` if the address would be too long. */
export const pack = async (file: Linked) => {
  if (!fits(file.text) || !fits(file.before)) return null;
  const bytes = new Uint8Array(await read(JSON.stringify(file), new CompressionStream("deflate-raw")));
  return bytes.length > longest ? null : btoa(String.fromCharCode(...bytes)).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
};

/** `null` if the address is damaged. Anybody can write one, so nothing in it is taken for granted. */
export const unpack = async (address: string): Promise<Linked | null> => {
  if (!address) return null;
  try {
    const letters = atob(address.replaceAll("-", "+").replaceAll("_", "/"));
    if (letters.length > longest) return null;
    const bytes = await read(Uint8Array.from(letters, (letter) => letter.charCodeAt(0)), new DecompressionStream("deflate-raw"));
    const { name, text, before, at, part }: Record<string, unknown> = JSON.parse(new TextDecoder().decode(bytes));
    const isText = (value: unknown, most: number): value is string => typeof value === "string" && value.length <= most;
    const isMissingOr = (value: unknown, most: number): value is string | undefined => value === undefined || isText(value, most);
    const isRight = isText(name, 255) && isText(text, largest) && isMissingOr(before, largest) && isMissingOr(at, 10_000) && isMissingOr(part, 10_000);
    return isRight && fits(text) && fits(before) ? { name: isName(name) ? name : "file.yml", text, before, at, part } : null;
  } catch {
    return null;
  }
};
