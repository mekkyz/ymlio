// Runs the library beside the page.
import { Library } from "./library.js";

let bytes, library;

onmessage = async ({ data: { id, kind, texts } }) => {
  try {
    if (kind === "start") {
      [bytes] = texts;
      library = Library.from(bytes);
    }
    const ready = await library;
    postMessage({ id, answer: kind === "start" || ready[kind](...texts) });
  } catch (error) {
    // after a crash its memory cannot be trusted
    if (bytes) library = Library.from(bytes);
    postMessage({ id, error: String(error) });
  }
};
