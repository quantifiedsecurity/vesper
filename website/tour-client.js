const workerURL = new URL('./tour-worker.js', import.meta.url);
const workerOptions = { type: 'module' };
const requestTimeoutMs = 30000;
const runMode = 'run';
export const formatMode = 'format';
const unavailable = 'Could not load the compiler. Try running the file locally.';

// One connection per document. SharedWorker also lets different chapters in
// separate tabs use the same compiled interpreter. Connect on the first job.
export function createRunner({ SharedWorker, Worker } = globalThis, timeout = requestTimeoutMs) {
  let shared = Boolean(SharedWorker);
  let worker;
  let serial = 0;
  let queue = Promise.resolve();

  function connect() {
    if (shared) {
      try {
        return new SharedWorker(workerURL, workerOptions);
      } catch {
        // Some browsers expose the constructor but disallow shared workers.
        shared = false;
      }
    }
    return new Worker(workerURL, workerOptions);
  }

  function execute(source, mode) {
    return new Promise(resolve => {
      const id = ++serial;
      const timer = setTimeout(() => fail('Execution timed out. Try a smaller program.'), timeout);
      function finish(result) {
        clearTimeout(timer);
        if (worker) {
          const port = worker.port || worker;
          worker.onerror = port.onmessage = port.onmessageerror = null;
        }
        resolve(result);
      }
      function fail(output) {
        const failed = worker;
        finish({ ok: false, output });
        worker = undefined;
        if (failed?.port) {
          failed.port.close();
          shared = false;
        } else {
          failed?.terminate();
        }
      }
      try {
        worker ??= connect();
        const port = worker.port || worker;
        worker.onerror = port.onmessageerror = () => fail(unavailable);
        port.onmessage = ({ data }) => {
          if (data.id === id) finish(data);
        };
        port.postMessage({ source, mode, id });
      } catch {
        fail(unavailable);
      }
    });
  }

  // Edits can make a queued format obsolete while the worker is busy.
  // Check at dispatch, before opening a connection or starting the timeout.
  return (source, mode = runMode, shouldSkip) => {
    const result = queue.then(() => {
      if (mode === formatMode && shouldSkip?.()) return undefined;
      return execute(source, mode);
    });
    // A failing callback belongs to this request and mustn't block later jobs.
    queue = result.catch(() => undefined);
    return result;
  };
}
