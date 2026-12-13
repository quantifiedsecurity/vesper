const encoder = new TextEncoder();
const decoder = new TextDecoder();
const LIMIT_MESSAGE = 'This example exceeds the 16 KiB source limit.';
// The entry of a Stage 2 core module (@vesper/tour), which takes the
// request and returns the response as canonical-ABI strings.
const STAGE2_ENTRY = 'vesper:program/entry@0.1.0#main';
// `cabi_realloc(old, old_size, align, new_size)` for a fresh byte buffer.
const BYTE_ALIGN = 1;
const WORD_BYTES = 4;

// All clients share one compilation, even if several connect while it loads.
// Stage 2 has a grow-only heap with no reset export. Keep just the compiled
// module between runs and release the per-program memory after decoding.
export function createInterpreter(loadModule) {
  let compiled;
  return async request => {
    const module = await (compiled ??= loadModule().catch(error => {
      compiled = undefined;
      throw error;
    }));
    return evaluate(new WebAssembly.Instance(module).exports, request);
  };
}

function readText(wasm, offset, length) {
  return JSON.parse(decoder.decode(new Uint8Array(wasm.memory.buffer, offset, length)));
}

// The Stage 2 build: the request goes in through `cabi_realloc`, and the
// entry returns the address of the response's (pointer, length) pair.
function evaluateStage2(wasm, input) {
  const offset = wasm.cabi_realloc(0, 0, BYTE_ALIGN, input.length);
  new Uint8Array(wasm.memory.buffer, offset, input.length).set(input);
  const area = wasm[STAGE2_ENTRY](offset, input.length);
  const view = new DataView(wasm.memory.buffer);
  return readText(wasm, view.getUint32(area, true), view.getUint32(area + WORD_BYTES, true));
}

export function evaluate(wasm, request) {
  const input = encoder.encode(JSON.stringify(request));
  if (STAGE2_ENTRY in wasm) return evaluateStage2(wasm, input);
  const offset = wasm.vesper_tour_input(input.length);
  if (!offset) return { ok: false, output: LIMIT_MESSAGE };
  new Uint8Array(wasm.memory.buffer, offset, input.length).set(input);
  const output = wasm.vesper_tour_execute();
  return readText(wasm, output, wasm.vesper_tour_output_len());
}
