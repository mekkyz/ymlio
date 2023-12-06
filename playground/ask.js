// Asks the library in a worker, so that typing never waits for it.
const waiting = new Map();
let worker, questions = 0;

export const ask = (kind, ...texts) =>
  new Promise((resolve, reject) => {
    questions++;
    waiting.set(questions, { resolve, reject });
    worker.postMessage({ id: questions, kind, texts });
  });

export const startWorker = () => {
  // a worker from a blob keeps the Content-Security-Policy of this page
  const source = `import ${JSON.stringify(new URL("worker.js", import.meta.url).href)};`;
  worker = new Worker(URL.createObjectURL(new Blob([source], { type: "text/javascript" })), { type: "module" });
  worker.onmessage = ({ data: { id, answer, error } }) => {
    const { resolve, reject } = waiting.get(id);
    waiting.delete(id);
    if (error) reject(new Error(error));
    else resolve(answer);
  };
  worker.onerror = () => waiting.forEach(({ reject }) => reject(new Error("the worker cannot run")));
};
