// Runs the library beside the page, so that typing never waits for it.
import { Library } from "./library.js";

let bytes, library;

onmessage = async ({ data }) => {
  const { id, kind, texts } = data;
  try {
    if (kind === "start") {
      bytes = texts;
      library = await Library.from(bytes);
      postMessage({ id, answer: true });
    } else {
      postMessage({ id, answer: library[kind](...texts) });
    }
  } catch (error) {
    // after a crash its memory cannot be trusted any more
    if (bytes) library = await Library.from(bytes).catch(() => undefined);
    postMessage({ id, error: String(error) });
  }
};
