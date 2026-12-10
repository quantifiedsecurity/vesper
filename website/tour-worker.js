import { evaluate } from './tour-wasm.js';

// The module is compiled once. The Stage 2 module's heap only grows, so each
// request runs in a fresh instance of it.
let compiled;
async function loadModule() {
  const response = await fetch(new URL('vesper-tour.wasm', import.meta.url));
  if (!response.ok) throw new Error('Could not load the Vesper compiler.');
  return WebAssembly.compile(await response.arrayBuffer());
}

self.addEventListener('message', async ({ data }) => {
  try {
    const { exports } = await WebAssembly.instantiate(await (compiled ??= loadModule()));
    self.postMessage({ ...evaluate(exports, data), mode: data.mode, id: data.id, live: data.live });
  } catch (error) {
    const message = error instanceof WebAssembly.RuntimeError
      ? 'The example stopped while checking or running. Try a smaller input.'
      : 'Could not start the Vesper compiler. Try again.';
    self.postMessage({ ok: false, output: message, restart: true, mode: data.mode, id: data.id, live: data.live });
  }
});
