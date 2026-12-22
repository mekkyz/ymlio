// Passes texts to the wasm library and reads its answers.

const questions = { look: 0, part: 1, putBack: 2, repairs: 3 };

export class Library {
  #exports;

  static async from(bytes) {
    const { instance } = await WebAssembly.instantiate(bytes);
    const library = new Library();
    library.#exports = instance.exports;
    return library;
  }

  #ask(question, texts) {
    const { room, ask, answer, memory } = this.#exports;
    for (const text of texts) {
      const bytes = new TextEncoder().encode(text);
      const place = room(bytes.length);
      // the buffer is a new one after the memory has grown
      new Uint8Array(memory.buffer, place, bytes.length).set(bytes);
    }
    const length = ask(question);
    return JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, answer(), length)));
  }

  /** Everything about a file and what changed since an earlier text. Without a path, it is split where most of it is. */
  look(text, name, before, at) {
    return this.#ask(questions.look, at === undefined ? [text, name, before] : [text, name, before, at]);
  }

  /** Everything about one part. */
  part(text, before) {
    return this.#ask(questions.part, [text, before]);
  }

  /** The possible repairs of a broken text. This can take some seconds. */
  repairs(text) {
    return this.#ask(questions.repairs, [text]);
  }

  /** The file with the parts in it. */
  putBack(text, before, at, parts) {
    const given = parts.flatMap((part) => [part.kind, part.name, part.text]);
    return this.#ask(questions.putBack, [text, before, at, ...given]);
  }
}
