// Holds the Stage 2 tour module (@vesper/tour, packages/vesper-tour) to the
// answers of the Rust tour it replaced (website/wasm, retired): the
// responses it gave to every tour example and to the probes that
// check-tour-wasm.mjs sends, in every mode, recorded in tour-goldens.json.
//
// It prints one line per mode with its matching and differing requests.
// A mode listed in SERVED_MODES must match on every request. The modes in
// PARTIAL_MODES may also decline a request ("not available in this
// build"): a decline is counted apart, any other difference fails the check
// after the first differences are printed.
import { readFile } from 'node:fs/promises';
import { dirname, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { evaluate } from '../tour-wasm.js';

const MODES = ['run', 'check', 'test', 'test-case', 'check-tests', 'macro', 'expand', 'lean', 'format', 'highlight'];
// The modes @vesper/tour answers for every request.
const SERVED_MODES = new Set(['format']);
// Modes it answers for the sources the tour sends and declines for the
// rest (sugar sources in the test modes, macro and expand on sources
// without sugar, programs the checker does not certify).
const PARTIAL_MODES = new Set(['run', 'check', 'test', 'test-case', 'check-tests', 'macro', 'expand', 'lean', 'highlight']);
const DECLINED_TEXT = 'is not available in this build';
const SHOWN_DIFFERENCES = 5;
const SHOWN_SOURCE_CHARS = 80;
const SHOWN_RESPONSE_CHARS = 200;
const MAX_SOURCE = 16 * 1024;
const GOLDENS = resolve(dirname(fileURLToPath(import.meta.url)), 'tour-goldens.json');

export async function compareTour(stage2Path) {
  const stage2 = await WebAssembly.compile(await readFile(stage2Path));
  if (WebAssembly.Module.imports(stage2).length) throw new Error('The Stage 2 tour module must have no imports');
  const goldens = JSON.parse(await readFile(GOLDENS, 'utf8'));
  const sources = goldens.sources.map(source => source ?? 'x'.repeat(MAX_SOURCE + 1));

  let failed = false;
  for (const mode of MODES) {
    const differences = [];
    let matched = 0;
    let declined = 0;
    for (const golden of goldens.cases.filter(c => c.mode === mode)) {
      const request = { source: sources[golden.source], mode, test_case: golden.test_case };
      const want = JSON.stringify(golden.response);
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
    const known = SERVED_MODES.has(mode) || PARTIAL_MODES.has(mode);
    console.log(`Stage 2 tour ${mode}: ${matched} match, ${differences.length} differ${declined ? `, ${declined} declined` : ''}${known ? '' : ' (unchecked)'}`);
    if (known && differences.length) {
      failed = true;
      for (const difference of differences.slice(0, SHOWN_DIFFERENCES)) console.log(JSON.stringify(difference, null, 2));
    }
  }
  if (failed) throw new Error('The Stage 2 tour differs from the recorded Rust tour answers');
}
