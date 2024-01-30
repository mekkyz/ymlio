// Runs the library in a thread of its own, so that typing never waits for it.

const threads = globalThis.process?.getBuiltinModule?.("node:worker_threads");
const port = threads ? threads.parentPort : self;
const mostMemory = 256 << 20;

let module, library;

const start = async (bytes) => {
  module = await WebAssembly.compile(bytes);
  library = (await WebAssembly.instantiate(module)).exports;
};

const ask = (question, texts) => {
  const { room, ask, answer, memory } = library;
  for (const text of texts) {
    const bytes = new TextEncoder().encode(text);
    const place = room(bytes.length);
    // the buffer is a new one after the memory has grown
    new Uint8Array(memory.buffer, place, bytes.length).set(bytes);
  }
  const length = ask(question);
  return JSON.parse(new TextDecoder().decode(new Uint8Array(memory.buffer, answer(), length)));
};

const take = async ({ id, bytes, question, texts }) => {
  if (bytes) return start(bytes);
  let reply;
  try {
    reply = { id, answer: ask(question, texts) };
  } catch (error) {
    reply = { id, error: String(error) };
  }
  port.postMessage(reply);
  // memory never shrinks, and after a crash it cannot be trusted
  if (reply.error || library.memory.buffer.byteLength > mostMemory) {
    library = (await WebAssembly.instantiate(module)).exports;
  }
};

let last = Promise.resolve();
const queue = (message) => {
  last = last.then(() => take(message)).catch(() => {});
};

if (threads) port.on("message", queue);
else self.onmessage = (event) => queue(event.data);
