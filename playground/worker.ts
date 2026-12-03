// Runs the library beside the page.
import type { Question } from "./ask.ts";
import { Library } from "./library.ts";

let bytes: ArrayBuffer | undefined, library: Promise<Library> | undefined;

onmessage = async ({ data: { id, kind, texts } }: MessageEvent<Question>) => {
  try {
    if (kind === "start") {
      [bytes] = texts;
      library = Library.from(bytes);
    }
    // the page asks only what fits, and starts the library first
    const ready = (await library) as unknown as Record<string, (...texts: unknown[]) => unknown>;
    postMessage({ id, answer: kind === "start" || ready[kind]!(...texts) });
  } catch (error) {
    // after a crash its memory cannot be trusted
    if (bytes) library = Library.from(bytes);
    postMessage({ id, error: String(error) });
  }
};
