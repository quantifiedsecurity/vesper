import assert from 'node:assert/strict';
import { readFile } from 'node:fs/promises';
import { resolve } from 'node:path';
import { evaluate } from '../tour-wasm.js';

export async function checkTourWasm(dist) {
  const wasm = await WebAssembly.compile(await readFile(resolve(dist, 'vesper-tour.wasm')));
  assert.deepEqual(WebAssembly.Module.imports(wasm), [], 'Tour Wasm must load without host bindings');
  // The Stage 2 module's heap only grows: each request gets a fresh instance.
  const invoke = (source, mode = 'run', test_case) => evaluate(new WebAssembly.Instance(wasm).exports, { source, mode, test_case });
  const broken = '// 😀\nfn main() -> i64 { true }';
  const live = invoke(broken, 'check');
  assert(live.diagnostics.some(d => broken.slice(d.start, d.end) === 'true'));
  assert(invoke(broken.replace('true', '42'), 'check').ok);
  assert.deepEqual(invoke('fn main() -> i64 { 42 }'), { ok: true, output: '42' });
  assert.match(invoke('fn main() -> i64 { true }').output, /E\d{4}/);
  const partial = invoke('fn main() {\n    // π <img> &\n', 'highlight');
  assert(partial.ok);
  assert.match(partial.output, /class="vc-k">fn</);
  assert.match(partial.output, /data-vc-tier="0"/);
  assert.match(partial.output, /π &lt;img&gt; &amp;/);
  assert(!partial.output.includes('<img>'));
  assert.match(invoke('fn main() -> i64 { 42 }', 'highlight').output, /data-vc-tier="1"/);
  const formatted = invoke('fn main()->i64{42}', 'format');
  assert(formatted.ok && formatted.output !== 'fn main()->i64{42}');
  assert.equal(invoke(formatted.output).output, '42');
  assert.equal(invoke('fn main(', 'format').ok, false);
  assert.match(invoke('fn main() { loop {} }').output, /fuel/i);
}
