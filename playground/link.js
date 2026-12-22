// A file in the part of the address behind the #, which a browser never sends.

const longest = 12_000;

const read = (bytes, stream) => new Response(new Blob([bytes]).stream().pipeThrough(stream)).arrayBuffer();

/** `null` if the address would be too long. */
export const pack = async (file) => {
  const bytes = new Uint8Array(await read(JSON.stringify(file), new CompressionStream("deflate-raw")));
  return bytes.length > longest ? null : btoa(String.fromCharCode(...bytes)).replaceAll("+", "-").replaceAll("/", "_").replaceAll("=", "");
};

/** `null` if the address is damaged. */
export const unpack = async (address) => {
  if (!address) return null;
  try {
    const letters = atob(address.replaceAll("-", "+").replaceAll("_", "/"));
    if (letters.length > longest) return null;
    const bytes = await read(Uint8Array.from(letters, (letter) => letter.charCodeAt(0)), new DecompressionStream("deflate-raw"));
    const { name, text, before, at, part } = JSON.parse(new TextDecoder().decode(bytes));
    return [name, text, before].every((one) => typeof one === "string") ? { name, text, before, at, part } : null;
  } catch {
    return null;
  }
};
