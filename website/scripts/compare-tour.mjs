// Compares the Stage 2 tour module (@vesper/tour) with the Rust one
// (website/wasm) on every tour example in every mode, and on the probes
// that check-tour-wasm.mjs sends.
//
// `npm run check` runs it when VESPER_TOUR_STAGE2 names the Stage 2 module
// (website.yml builds it with `aspect bootstrap stage2 -- core`). It prints
// one line per mode with its matching and differing requests. Modes listed
// in PORTED_MODES must match on every request: a difference there fails the
// check, after the first differences are printed.
import { readFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { evaluate } from '../tour-wasm.js';
import { readLessons } from './tour.mjs';
import { tourPrograms } from './tour-programs.mjs';

const MODES = ['run', 'check', 'test', 'test-case', 'check-tests', 'macro', 'expand', 'lean', 'format', 'highlight'];
// The modes whose engines @vesper/tour has in Vesper.
const PORTED_MODES = new Set(['format']);
// Modes @vesper/tour serves for some sources and declines for the rest
// ("not available"): a decline is counted apart, any other difference fails.
const PARTIAL_MODES = new Set(['check', 'highlight', 'run', 'expand', 'macro']);
const DECLINED_TEXT = 'is not available in this build';
const SHOWN_DIFFERENCES = 5;
const SHOWN_SOURCE_CHARS = 80;
const SHOWN_RESPONSE_CHARS = 200;
const MAX_SOURCE = 16 * 1024;
const PROBES = [
  '// 😀\nfn main() -> i64 { true }',
  'fn main() -> i64 { 42 }',
  'fn main() -> i64 { true }',
  'fn main() {\n    // π <img> &\n',
  'fn main() -> i64 {\r\n    // a < b & "c"\r\n    true\r\n}\r\n',
  'fn main() -> i64 {\r    true\r}\r',
  'fn main()->i64{42}',
  'fn main(',
  'fn main() { loop {} }',
  '',
  'x'.repeat(MAX_SOURCE + 1),
];

export async function compareTour(rustPath, stage2Path) {
  const rust = (await WebAssembly.instantiate(await readFile(rustPath))).instance.exports;
  const stage2 = await WebAssembly.compile(await readFile(stage2Path));
  if (WebAssembly.Module.imports(stage2).length) throw new Error('The Stage 2 tour module must have no imports');

  const root = resolve(dirname(fileURLToPath(import.meta.url)), '..');
  const requests = [];
  for (const program of tourPrograms(await readLessons(root))) {
    for (const mode of MODES) {
      requests.push({ source: program.source, mode, test_case: mode === 'test-case' ? program.testCase ?? 'missing' : undefined });
    }
  }
  for (const source of PROBES) {
    for (const mode of MODES) requests.push({ source, mode });
  }

  let failed = false;
  for (const mode of MODES) {
    const differences = [];
    let matched = 0;
    let declined = 0;
    for (const request of requests.filter(r => r.mode === mode)) {
      const want = JSON.stringify(evaluate(rust, request));
      // A fresh instance per request, as the Stage 2 heap only grows.
      const got = JSON.stringify(evaluate((await WebAssembly.instantiate(stage2)).exports, request));
      if (want === got) matched += 1;
      else if (PARTIAL_MODES.has(mode) && got.includes(DECLINED_TEXT)) declined += 1;
      else differences.push({
        source: request.source.slice(0, SHOWN_SOURCE_CHARS),
        want: want.slice(0, SHOWN_RESPONSE_CHARS),
        got: got.slice(0, SHOWN_RESPONSE_CHARS),
      });
    }
    const ported = PORTED_MODES.has(mode) || PARTIAL_MODES.has(mode);
    console.log(`Stage 2 tour ${mode}: ${matched} match, ${differences.length} differ${declined ? `, ${declined} declined` : ''}${ported ? '' : ' (not ported yet)'}`);
    if (ported && differences.length) {
      failed = true;
      for (const difference of differences.slice(0, SHOWN_DIFFERENCES)) console.log(JSON.stringify(difference, null, 2));
    }
  }
  if (failed) throw new Error('The Stage 2 tour differs from the Rust tour in a ported mode');
}
