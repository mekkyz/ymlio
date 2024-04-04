// Asks the library, which runs in a thread of its own.
import * as vscode from "vscode";

const questions = { check: 10, fixes: 11, repairs: 12, places: 13, split: 14, putBack: 15, objectName: 16 };

export class Library {
  #folder;
  #longest;
  #worker;
  /** In the order of the questions, so the library works on the first one. */
  #waiting = new Map();
  #timer;
  #last = 0;

  constructor(extension, longest = 30_000) {
    this.#folder = vscode.Uri.joinPath(extension, "dist");
    this.#longest = longest;
  }

  ask(question, ...texts) {
    return new Promise((resolve, reject) => {
      const message = { id: ++this.#last, question: questions[question], texts };
      this.#waiting.set(message.id, { message, resolve, reject });
      if (this.#waiting.size === 1) this.#watch();
      this.#send(message);
    });
  }

  dispose() {
    clearTimeout(this.#timer);
    this.#end();
  }

  /** Each question has the same time, however many wait behind it. */
  #watch() {
    clearTimeout(this.#timer);
    const stop = () => this.#stop(new Error("the check took too long"));
    if (this.#waiting.size) this.#timer = setTimeout(stop, this.#longest);
  }

  async #send(message) {
    this.#worker ??= this.#start();
    const worker = this.#worker;
    try {
      (await worker).postMessage(message);
    } catch (error) {
      if (this.#worker === worker) this.#worker = undefined;
      this.#take({ id: message.id, error: error.message });
    }
  }

  async #start() {
    const read = (name) => vscode.workspace.fs.readFile(vscode.Uri.joinPath(this.#folder, name));
    const [code, bytes] = await Promise.all([read("worker.js"), read("ymlio.wasm")]);
    const worker = run(new TextDecoder().decode(code), (reply) => this.#take(reply), (error) => this.#stop(error));
    worker.postMessage({ bytes });
    return worker;
  }

  #take({ id, answer, error }) {
    const waiting = this.#waiting.get(id);
    if (!waiting) return;
    this.#waiting.delete(id);
    this.#watch();
    if (error) waiting.reject(new Error(error));
    else waiting.resolve(answer);
  }

  #end() {
    this.#worker?.then((worker) => worker.terminate(), () => {});
    this.#worker = undefined;
  }

  /** Only the first question can be the reason, so a new worker gets the others. */
  #stop(error) {
    this.#end();
    const [first] = this.#waiting.keys();
    this.#take({ id: first, error: error.message });
    for (const { message } of this.#waiting.values()) this.#send(message);
  }
}

const run = (code, take, fail) => {
  const threads = globalThis.process?.getBuiltinModule?.("node:worker_threads");
  if (threads) {
    const worker = new threads.Worker(code, { eval: true });
    worker.on("message", take);
    worker.on("error", fail);
    return worker;
  }
  // the address stays valid, because VS Code loads it later
  const worker = new Worker(URL.createObjectURL(new Blob([code], { type: "text/javascript" })));
  worker.onmessage = (event) => take(event.data);
  worker.onerror = () => fail(new Error("the worker has stopped"));
  return worker;
};
