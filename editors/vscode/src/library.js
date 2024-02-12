// Asks the library, which runs in a thread of its own.
import * as vscode from "vscode";

const questions = { check: 10, fixes: 11, repairs: 12, places: 13, split: 14, putBack: 15 };
const longest = 30_000;

export class Library {
  #folder;
  #worker;
  #waiting = new Map();
  #last = 0;

  constructor(extension) {
    this.#folder = vscode.Uri.joinPath(extension, "dist");
  }

  async ask(question, ...texts) {
    this.#worker ??= this.#start();
    const worker = await this.#worker.catch((error) => {
      this.#worker = undefined;
      throw error;
    });
    return new Promise((resolve, reject) => {
      const id = ++this.#last;
      const timer = setTimeout(() => this.#stop(new Error("the check took too long")), longest);
      this.#waiting.set(id, { resolve, reject, timer });
      worker.postMessage({ id, question: questions[question], texts });
    });
  }

  dispose() {
    this.#stop(new Error("stopped"));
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
    clearTimeout(waiting.timer);
    if (error) waiting.reject(new Error(error));
    else waiting.resolve(answer);
  }

  /** The next question starts a new worker. */
  #stop(error) {
    this.#worker?.then((worker) => worker.terminate(), () => {});
    this.#worker = undefined;
    for (const { reject, timer } of this.#waiting.values()) {
      clearTimeout(timer);
      reject(error);
    }
    this.#waiting.clear();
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
