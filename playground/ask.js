// Asks the library in a worker, so that typing never waits for it.
const longest = 20_000;

/** Why a question has no answer after `stop`. */
export const stopped = new Error("stopped");

// a worker from a blob keeps the Content-Security-Policy of this page
const source = `import ${JSON.stringify(new URL("worker.js", import.meta.url).href)};`;
const address = URL.createObjectURL(new Blob([source], { type: "text/javascript" }));

const waiting = new Map();
let worker, bytes, failure, questions = 0;

const settle = (id, how, value) => {
  const question = waiting.get(id);
  if (!question) return;
  waiting.delete(id);
  clearTimeout(question.timer);
  question[how](value);
};
const refuseAll = (reason) => [...waiting.keys()].forEach((id) => settle(id, "reject", reason));

export const ask = (kind, ...texts) =>
  new Promise((resolve, reject) => {
    if (failure) return reject(failure);
    questions++;
    const timer = kind === "start" ? 0 : setTimeout(() => stop(new Error("this took too long")), longest);
    waiting.set(questions, { resolve, reject, timer });
    worker.postMessage({ id: questions, kind, texts });
  });

export const startWorker = () => {
  worker = new Worker(address, { type: "module" });
  worker.onmessage = ({ data: { id, answer, error } }) => (error ? settle(id, "reject", new Error(error)) : settle(id, "resolve", answer));
  worker.onerror = () => {
    failure = new Error("the worker cannot run");
    refuseAll(failure);
  };
};

export const startLibrary = (given) => {
  bytes = given;
  return ask("start", bytes);
};

/** Ends what the library is doing. It keeps nothing between two questions. */
export const stop = (reason = stopped) => {
  if (!waiting.size) return;
  worker.terminate();
  refuseAll(reason);
  startWorker();
  startLibrary(bytes).catch(() => undefined);
};
