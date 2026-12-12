import { test } from 'node:test';
import assert from 'node:assert/strict';
import { access, readFile, readdir } from 'node:fs/promises';
import { posix, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { checkTourWasm } from './check-tour-wasm.mjs';
import { compareTour } from './compare-tour.mjs';
import { evaluate } from '../tour-wasm.js';

const root = fileURLToPath(new URL('../', import.meta.url));
const dist = resolve(root, 'dist');
const wasm = resolve(dist, 'vesper-tour.wasm');
const pages = new Map();
for (const file of await readdir(dist, { recursive: true })) {
  if (!file.endsWith('.html')) continue;
  const source = await readFile(resolve(dist, file), 'utf8');
  const ids = [...source.matchAll(/\bid="([^"]+)"/g)].map(m => m[1]);
  pages.set(file.replaceAll('\\', '/'), { source, ids: new Set(ids), idCount: ids.length });
}

function listings(file) {
  const { source } = pages.get(file);
  const blocks = source.matchAll(/<pre ([^>]*data-file="[^"]+\.ves"[^>]*)><code>([\s\S]*?)<\/code><\/pre>/g);
  return [...blocks].map(([, attrs, code]) => ({
    expected: attrs.match(/data-output="([^"]+)"/)?.[1],
    program: code.replaceAll('&gt;', '>').replaceAll('&lt;', '<').replaceAll('&amp;', '&'),
  }));
}

test('all runnable listings give their documented answer', async () => {
  const compiler = await WebAssembly.compile(await readFile(wasm));
  let examples = 0;
  const failed = [];
  for (const file of pages.keys()) {
    for (const { expected, program } of listings(file)) {
      if (expected === undefined) continue;
      const actual = evaluate(new WebAssembly.Instance(compiler).exports, { source: program, mode: 'run' });
      if (!actual.ok || actual.output !== expected) failed.push({ file, expected, actual });
      examples++;
    }
  }
  assert.deepEqual(failed, []);
  assert(examples > 0);
  assert.deepEqual(listings('index.html'), listings('playground.html'));
});

test('the quickstart and testing guide have working unit tests', async () => {
  const compiler = await WebAssembly.compile(await readFile(wasm));
  const runTests = source => evaluate(new WebAssembly.Instance(compiler).exports, { source, mode: 'test' });
  const seats = runTests(listings('quickstart.html').map(block => block.program).join('\n'));
  assert(seats.ok, seats.output);
  const [first, cases] = listings('testing.html');
  const capacity = first.program.slice(0, first.program.lastIndexOf('}')) + cases.program + '\n}';
  const passing = runTests(capacity);
  assert(passing.ok, passing.output);
  const failing = runTests(capacity.replace('<=', '<'));
  assert.match(failing.output, /FAIL test_fits::exact/);
});

test('downloadable examples match the repository', async () => {
  for (const name of ['transaction.ves', 'projections.ves', 'checked_math.ves']) {
    const original = await readFile(resolve(root, '../examples', name));
    assert.deepEqual(await readFile(resolve(dist, 'examples', name)), original);
  }
});

test('all links, assets and section targets resolve', async () => {
  function validate(file, url) {
    if (/^(https?:|data:|mailto:)/.test(url)) return;
    const [path, id] = url.split('#');
    const target = path ? posix.join(posix.dirname(file), path) : file;
    if (id) assert(pages.get(target)?.ids.has(id), `Missing ${url} in ${file}`);
    return access(resolve(dist, target));
  }
  for (const [file, { source, ids, idCount }] of pages) {
    assert.equal(ids.size, idCount, `Duplicate ID in ${file}`);
    for (const [, url] of source.matchAll(/(?:href|src)="([^"]+)"/g)) await validate(file, url);
    for (const [, target] of source.matchAll(/aria-controls="([^"]+)"/g)) assert(ids.has(target));
  }
  const topics = JSON.parse(await readFile(resolve(dist, 'search.json'), 'utf8'));
  for (const { url } of topics) await validate('index.html', url);
  const sitemap = await readFile(resolve(dist, 'sitemap.xml'), 'utf8');
  for (const [file, { source }] of pages) {
    if (source.includes('http-equiv="refresh"')) continue;
    const url = 'https://vesper-lang.org/' + file.replace(/index\.html$/, '');
    assert(source.includes(`rel="canonical" href="${url}"`));
    assert(sitemap.includes(`<loc>${url}</loc>`));
    assert(topics.some(topic => topic.url.split('#')[0] === file), file);
  }
  assert.equal((await readFile(resolve(dist, 'CNAME'), 'utf8')).trim(), 'vesper-lang.org');
});

test('the HTML and PDF specifications are available', async () => {
  const manuscript = await readFile(resolve(root, '../docs/manuscript/content.typ'), 'utf8');
  const reference = pages.get('docs/reference.html');
  const listings = manuscript.match(/^```[^\r\n]*\r?$/gm).length / 2;
  assert.equal(reference.source.match(/<pre\b/g).length, listings);
  assert.equal(reference.source.match(/class="infer-rule"/g).length, manuscript.match(/^#_infer\(/gm).length);
  assert(reference.source.includes('<table>') && reference.source.includes('<math>'));
  const topics = JSON.parse(await readFile(resolve(dist, 'search.json'), 'utf8'));
  const sections = [...manuscript.matchAll(/^=== .+\r?\n<([\w-]+)>/gm)].map(m => m[1]);
  for (const id of sections) {
    assert(reference.ids.has(id), id);
    assert(topics.some(t => t.url === 'docs/reference.html#' + id), id);
  }
  const pdf = await readFile(resolve(dist, 'vesper-specification.pdf'));
  assert(pdf.subarray(0, 5).equals(Buffer.from('%PDF-')));
});

test('browser compiler diagnostics and formatting', () => checkTourWasm(dist));
test('browser compiler agrees with the tour regression corpus', () => compareTour(wasm));
