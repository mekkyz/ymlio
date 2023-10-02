// Passes texts to the wasm library and reads its answers.

const questions = { look: 0, colours: 1, putBack: 2, repairs: 3 };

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

  /** Everything about a whole file, taken apart at a path. */
  look(text, name, at) {
    return this.#ask(questions.look, [text, name, at]);
  }

  /** The colours and the mistake of one part. */
  colours(text) {
    return this.#ask(questions.colours, [text]);
  }

  /** The possible repairs of a broken text. This can take some seconds. */
  repairs(text) {
    return this.#ask(questions.repairs, [text]);
  }

  /** The file with the parts in it. */
  putBack(text, at, parts) {
    const given = parts.flatMap((part) => [part.kind, part.name, part.text]);
    return this.#ask(questions.putBack, [text, at, ...given]);
  }
}
