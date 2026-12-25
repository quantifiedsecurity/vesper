import { test } from 'node:test';
import assert from 'node:assert/strict';
import { access, readFile, readdir } from 'node:fs/promises';
import { posix, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { checkTourWasm } from './check-tour-wasm.mjs';
import { compareTour } from './compare-tour.mjs';
import { createInterpreter, evaluate } from '../tour-wasm.js';
import { createRunner, formatMode } from '../tour-client.js';
import { bindFormatting, formattedOffset } from '../editor-format.js';
import { traceProgram } from '../vesper-trace.js';
import { hasSimdConstructs, lowerSimdToTargets, simulateSimdKernel, classifyFunctionCapabilities } from '../compiler-explorer.js';
import { computeStructLayout } from '../layout-explorer.js';
import { MACRO_PRESETS, SIMD_PRESET, evaluateProjectionRule } from '../explorers-extra.js';

const root = fileURLToPath(new URL('../', import.meta.url));
const dist = resolve(root, 'dist');
const wasm = resolve(dist, 'vesper-tour.wasm');
const referenceFile = 'docs/reference.html';
const glossaryFile = 'glossary.html';
const chapterPageCount = 12;
const chapterSectionCount = 68;
const chapterNumberWidth = 2;
const chapterFile = number => `docs/chapter-${String(number).padStart(chapterNumberWidth, '0')}.html`;
const topics = JSON.parse(await readFile(resolve(dist, 'search.json'), 'utf8'));
const topicByUrl = new Map(topics.map(topic => [topic.url, topic]));
const pages = new Map();
for (const file of await readdir(dist, { recursive: true })) {
  if (!file.endsWith('.html')) continue;
  const source = await readFile(resolve(dist, file), 'utf8');
  const ids = [...source.matchAll(/\bid="([^"]+)"/g)].map(m => m[1]);
  pages.set(file.replaceAll('\\', '/'), { source, ids: new Set(ids), idCount: ids.length });
}

function listings(file, source = pages.get(file).source) {
  const blocks = source.matchAll(/<pre ([^>]*data-file="[^"]+\.ves"[^>]*)><code>([\s\S]*?)<\/code><\/pre>/g);
  return [...blocks].map(([, attrs, code]) => ({
    name: attrs.match(/data-file="([^"]+)"/)[1],
    expected: attrs.match(/data-output="([^"]+)"/)?.[1],
    program: code.replaceAll('\r\n', '\n').replaceAll('&gt;', '>').replaceAll('&lt;', '<').replaceAll('&amp;', '&'),
  }));
}

test('all runnable listings give their documented answer with one compilation', async () => {
  let compilations = 0;
  const run = createInterpreter(async () => {
    compilations++;
    return WebAssembly.compile(await readFile(wasm));
  });
  let examples = 0;
  const failed = [];
  for (const file of pages.keys()) {
    // The full reference embeds exact copies, compared by section below.
    if (file === referenceFile) continue;
    for (const { name, expected, program } of listings(file)) {
      if (expected === undefined) continue;
      const actual = await run({ source: program, mode: 'run' });
      if (!actual.ok || actual.output !== expected) failed.push({ file, name, expected, actual: actual.output });
      examples++;
    }
  }
  assert.deepEqual(failed, []);
  assert(examples > 0);
  assert.equal(compilations, 1);
  assert.deepEqual(listings('index.html'), listings('playground.html'));
});

test('all published Vesper examples already match the editor formatter', async () => {
  const interpret = createInterpreter(async () => WebAssembly.compile(await readFile(wasm)));
  for (const file of pages.keys()) {
    // The reference copies are compared to the chapter examples below.
    if (file === referenceFile) continue;
    for (const { name, program } of listings(file)) {
      const formatted = await interpret({ source: program, mode: formatMode });
      assert(formatted.ok, file + ' ' + name + ' ' + formatted.output);
      assert.equal(program, formatted.output, file + ' ' + name);
    }
  }
});

test('formatting keeps the caret after a typed token and a selection around its original text', () => {
  const source = '// 🌊\nfn main()->i64{42}';
  const formatted = '// 🌊\nfn main() -> i64 {\n    42\n}\n';
  const start = source.indexOf('42');
  const end = source.indexOf('}');
  assert.equal(formattedOffset(source, formatted, end), formatted.indexOf('42') + '42'.length);
  assert.equal(formatted.slice(formattedOffset(source, formatted, start, true),
    formattedOffset(source, formatted, end)), '42');
  assert.equal(formattedOffset(source, formatted, source.length), formatted.trimEnd().length);
});

test('typing coalesces requests and stale formatting never replaces newer code', async t => {
  t.mock.timers.enable({ apis: ['setTimeout'] });
  const editor = { addEventListener() {}, focus() {} };
  const automatic = {};
  const format = {};
  const status = {};
  const jobs = [];
  const request = (source, mode, stale) => new Promise(resolve => jobs.push({ source, mode, stale, resolve }));
  const cancel = bindFormatting({ editor, automatic, format, status, request, changed() {}, file: 'demo.ves' });
  const type = (value, inputType = 'insertText') => {
    editor.value = value;
    editor.oninput({ inputType });
  };
  assert(automatic.checked);
  type('fn main(');
  type('fn main(){}');
  t.mock.timers.runAll();
  assert.equal(jobs.length, 1);
  assert.equal(jobs[0].source, editor.value);
  assert.equal(jobs[0].mode, formatMode);
  type('fn main(){42}');
  assert(jobs[0].stale());
  jobs[0].resolve({ ok: true, output: 'fn main() {}\n' });
  await Promise.resolve();
  assert.equal(editor.value, 'fn main(){42}');
  automatic.checked = false;
  automatic.onchange();
  type('fn main(');
  t.mock.timers.runAll();
  assert.equal(jobs.length, 1);
  const manual = format.onclick();
  jobs[1].resolve({ ok: false, output: 'Syntax { offset: 8 }' });
  await manual;
  assert.match(status.textContent, /syntax/i);
  assert.equal(editor.value, 'fn main(');
  automatic.checked = true;
  automatic.onchange();
  cancel();
  const prefix = 'fn main() {\n    ';
  type(prefix + '\n}', 'insertLineBreak');
  editor.selectionStart = editor.selectionEnd = prefix.length;
  t.mock.timers.runAll();
  editor.oncompositionstart();
  type('fn');
  t.mock.timers.runAll();
  editor.oncompositionend();
  type('fn main(', 'historyUndo');
  t.mock.timers.runAll();
  assert.equal(jobs.length, 2);
});

test('examples queue on one lazy connection and ignore stale replies', async () => {
  const requests = [];
  const connections = [];
  class SharedWorker {
    constructor(url) {
      connections.push(url.pathname);
      this.port = {
        postMessage: request => {
          requests.push(request);
          queueMicrotask(() => {
            const { id, source } = request;
            this.port.onmessage({ data: { id: id - 1, output: 'stale' } });
            this.port.onmessage({ data: { id, output: source } });
          });
        },
      };
    }
  }
  const run = createRunner({ SharedWorker });
  assert.equal(connections.length, 0);
  const answers = await Promise.all([run('first'), run('second')]);
  assert.equal(connections.length, 1);
  assert.match(connections[0], /\/tour-worker\.js$/);
  assert.deepEqual(answers.map(r => r.output), ['first', 'second']);
  assert.deepEqual(requests.map(r => r.mode), ['run', 'run']);
  assert.notEqual(requests[0].id, requests[1].id);
});

test('format and run share a lazy queue that skips obsolete edits before dispatch', async () => {
  const interpret = createInterpreter(async () => WebAssembly.compile(await readFile(wasm)));
  const requests = [];
  let connections = 0;
  let edited = false;
  class SharedWorker {
    constructor() {
      connections++;
      this.port = {
        postMessage: async ({ id, source, mode }) => {
          requests.push({ source, mode });
          const reply = await interpret({ source, mode });
          edited = true;
          this.port.onmessage({ data: { id, ...reply } });
        },
      };
    }
  }
  const run = createRunner({ SharedWorker });
  const original = 'fn main()->i64{7}';
  const updated = 'fn main()->i64{42}';
  assert.equal(await run(original, formatMode, () => true), undefined);
  assert.equal(connections, 0);

  const [first, skipped, formatted] = await Promise.all([
    run(original),
    run(original, formatMode, () => edited),
    run(updated, formatMode, () => false),
  ]);
  assert.equal(first.output, '7');
  assert.equal(skipped, undefined);
  assert.equal(formatted.ok, true, formatted.output);
  assert.equal(formatted.output, 'fn main() -> i64 {\n    42\n}\n');
  const final = await run(formatted.output);
  assert.equal(final.output, '42');
  assert.equal(connections, 1);
  assert.deepEqual(requests, [
    { source: original, mode: 'run' },
    { source: updated, mode: 'format' },
    { source: formatted.output, mode: 'run' },
  ]);
});

test('a timed-out worker is replaced and queued examples reuse the replacement', async () => {
  let started = 0;
  let stopped = 0;
  class Worker {
    constructor() { started++; }
    terminate() { stopped++; }
    postMessage({ id, source }) {
      if (source !== 'timeout') this.onmessage({ data: { id, ok: true, output: source } });
    }
  }
  const shortTimeoutMs = 10;
  const run = createRunner({ Worker }, shortTimeoutMs);
  const [failed, second, third] = await Promise.all([run('timeout'), run('second'), run('third')]);
  assert.match(failed.output, /timed out/);
  assert.deepEqual([second.output, third.output], ['second', 'third']);
  assert.equal(started, 2);
  assert.equal(stopped, 1);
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
  const interpret = createInterpreter(async () => WebAssembly.compile(await readFile(wasm)));
  for (const name of ['transaction.ves', 'projections.ves', 'checked_math.ves']) {
    const original = await readFile(resolve(root, '../examples', name));
    assert.deepEqual(await readFile(resolve(dist, 'examples', name)), original);
    const source = original.toString('utf8').replaceAll('\r\n', '\n');
    const formatted = await interpret({ source, mode: formatMode });
    assert(formatted.ok, name + ' ' + formatted.output);
    assert.equal(source, formatted.output, name);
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
  for (const { url, sourceUrl } of topics) {
    await validate('index.html', url);
    if (sourceUrl) await validate('index.html', sourceUrl);
  }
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
  const reference = pages.get(referenceFile);
  const listings = manuscript.match(/^[ \t]*```[^\r\n]*\r?$/gm).length / 2;
  assert.equal(manuscriptOnly(reference.source).match(/<pre\b/g).length, listings);
  assert.equal(reference.source.match(/class="infer-rule"/g).length, manuscript.match(/^#_infer\(/gm).length);
  assert(reference.source.includes('<table>') && reference.source.includes('<math>'));
  let guideSections = 0;
  for (const [, heading, id] of manuscript.matchAll(/^=== (.+)\r?\n<([\w:-]+)>/gm)) {
    assert(reference.ids.has(id), id);
    const chapter = heading.split('.')[0];
    const dedicated = Number(chapter) <= chapterPageCount;
    const file = dedicated ? chapterFile(chapter) : referenceFile;
    const results = topics.filter(t => t.url.endsWith('#' + id));
    assert.deepEqual(results.map(t => t.url), [file + '#' + id], id);
    if (dedicated) guideSections++;
  }
  assert.equal(guideSections, chapterSectionCount);
  const example = topicByUrl.get('docs/chapter-06.html#ch-fission-5');
  const sourceIdentifier = 'RdmaWindowTicket';
  assert(example?.source?.includes(sourceIdentifier), 'Search must include identifiers from the specification');
  assert(!example.text.includes(sourceIdentifier), 'Keep the guide and the specification separate in search');
  const pdf = await readFile(resolve(dist, 'vesper-specification.pdf'));
  assert(pdf.subarray(0, 5).equals(Buffer.from('%PDF-')));
});

const practicePanel = /<details class="practice"><summary>Try the example<\/summary>(.*?)<\/details>/gs;
const manuscriptOnly = html => html.replace(practicePanel, '');

test('each numbered subsection has the same editable example in its guide and the reference', () => {
  const reference = pages.get(referenceFile).source;
  const exercises = new Map();
  for (const [, id, body] of reference.matchAll(/<h4 id="([^"]+)">.*?<\/h4>(.*?)(?=<h[234] |$)/gs)) {
    const panels = [...body.matchAll(practicePanel)];
    if (panels.length) {
      assert.equal(panels.length, 1, id);
      exercises.set(id, panels[0][1]);
    }
  }
  const names = new Set();
  for (let n = 1; n <= chapterPageCount; n++) {
    const file = chapterFile(n);
    for (const [, id, body] of pages.get(file).source.matchAll(/<h2 id="([^"]+)">.*?<\/h2>(.*?)<details class="source-note"/gs)) {
      const example = exercises.get(id);
      assert(example && body.includes(example), file + '#' + id);
      const programs = listings(file, body);
      assert.equal(programs.length, 1, id);
      const [{ name, expected }] = programs;
      assert(expected && example.includes(' data-editable '), id);
      assert(!names.has(name), name);
      names.add(name);
    }
  }
  assert.equal(names.size, chapterSectionCount);
  assert.equal(exercises.size, chapterSectionCount);
});

// Compare the rendered markup exactly, except for the guide's added links and
// heading levels. Keep the original links, listings, MathML and SVG intact.
function originalMarkup(html) {
  const headingLevels = { h4: 'h5', h5: 'h6' };
  return html.replace(/<a class="term" href="[^"]+">(.*?)<\/a>/gs, '$1')
    .replace(/<figure class="infer-rule" id="rule-[\w-]+">/g, '<figure class="infer-rule">')
    .replace(/<a href="(?:chapter-\d+|reference)\.html#/g, '<a href="#')
    .replace(/(<\/?)(h[45])\b/g, (_, tag, level) => tag + headingLevels[level]);
}

function searchText(html) {
  return html.replace(/<[^>]*>/g, '').replace(/\s+/g, ' ').trim()
    .replaceAll('&amp;', '&').replaceAll('&lt;', '<').replaceAll('&gt;', '>').replaceAll('&quot;', '"').replaceAll('&#124;', '|');
}

// A failed equality assertion on a chapter can otherwise print thousands of lines.
function compareContent(actual, expected, location) {
  assert(actual, `Missing content at ${location}`);
  if (actual === expected) return;
  let offset = 0;
  while (actual[offset] === expected[offset]) offset++;
  const excerptLength = 60;
  const excerpt = text => JSON.stringify(text.slice(offset, offset + excerptLength));
  assert.fail(`${location} differs at offset ${offset}. Expected ${excerpt(expected)}, got ${excerpt(actual)}`);
}

test('the web edition describes language features directly and preserves code in editorial changes', async () => {
  const wording = JSON.parse(await readFile(resolve(root, 'reference-wording.json'), 'utf8'));
  const markup = text => text.match(/<code>.*?<\/code>|<[^>]*>/gs) || [];
  for (const [before, after] of Object.entries(wording)) {
    assert.deepEqual(markup(after), markup(before), before);
    assert(!before.includes('<math') && !before.includes('<pre'), before);
    if (before.startsWith('// ')) assert(after.startsWith('// ') && !/[\r\n]/.test(after), before);
  }
  const status = /\b(?:proposed|proposes|proposals?|unimplemented|future work|not yet implemented|design draft)\b/i;
  const draftOnlyStatus = /\b(?:unimplemented|future work|not yet implemented|design draft)\b/i;
  for (const [file, { source }] of pages) {
    if (source.includes('<article class="api-article">')) {
      const rawMatch = draftOnlyStatus.exec(source.replace(/<[^>]*>/g, ' '));
      assert(!rawMatch, 'Unexpected status language in ' + file + ' near ' + rawMatch?.[0]);
      const apiProse = source
        .replace(/<pre\b[^>]*>[\s\S]*?<\/pre>/g, ' ')
        .replace(/<code\b[^>]*>[\s\S]*?<\/code>/g, ' ')
        .replace(/<[^>]*>/g, ' ');
      const match = status.exec(apiProse);
      assert(!match, 'Unexpected status language in ' + file + ' near ' + match?.[0]);
      continue;
    }
    const prose = source.replace(/<[^>]*>/g, ' ');
    const match = status.exec(prose);
    assert(!match, 'Unexpected status language in ' + file + ' near ' + match?.[0]);
  }
  for (const topic of topics) {
    const match = status.exec([topic.section, topic.title, topic.text, topic.source].join(' '));
    assert(!match, 'Unexpected status language in search entry ' + topic.url);
  }
});

test('each chapter and section pairs an indexed guide with its complete specification', () => {
  const reference = manuscriptOnly(pages.get(referenceFile).source);
  const guide = pages.get('specification.html').source.match(/<article>([\s\S]*?)<\/article>/)[1];
  const chapters = reference.matchAll(/<h3 id="[^"]+">.*?(?=<h[23]\b)/gs);
  for (let number = 1; number <= chapterPageCount; number++) {
    const file = chapterFile(number);
    const chapter = chapters.next().value?.[0];
    assert(chapter && pages.has(file), `Missing chapter ${number}`);
    const { source, ids } = pages.get(file);
    assert(source.includes(`href="../${file}" aria-current="page"`), file);
    assert(guide.includes(`href="${file}"`), file);
    const article = source.match(/<article class="spec">(.*?)<\/article>/s)?.[1];
    assert(article, file);
    const lessons = article.split(/(?=<h2 id=")/);
    const sections = [...chapter.matchAll(/<h[34] id="([^"]+)">(.*?)<\/h[34]>(.*?)(?=<h4 id="|$)/gs)];
    assert.equal(lessons.length, sections.length, `Section count in ${file}`);
    for (const [index, [, id, title, body]] of sections.entries()) {
      const url = index ? `${file}#${id}` : file;
      const lesson = lessons[index];
      const note = lesson.match(/<details class="source-note" id="([^"]+)"><summary>[^<]+<\/summary><div class="source-text">(.*)<\/div><\/details>\s*$/s);
      assert(note, `Missing expandable specification at ${url}`);
      assert.equal(note[1], 'spec-' + id, url);
      compareContent(originalMarkup(note[2]), `<h3>${title}</h3>${body}`, url);

      const explanation = lesson.slice(0, note.index);
      const heading = explanation.match(/<h[12](?: id="([^"]+)")?>([^<]+)<\/h[12]>/);
      assert(heading && ids.has(id), `Missing guide heading at ${url}`);
      if (index) assert.equal(heading[1], id, url);
      assert(heading[2].startsWith(title.split(' ')[0] + ' '), `Wrong section number at ${url}`);
      assert.notEqual(heading[2], searchText(title), `Use a reader-facing heading at ${url}`);
      const prose = explanation.slice(heading.index + heading[0].length);
      const paragraphs = [...prose.matchAll(/<(p|li)\b[^>]*>(.*?)<\/\1>/gs)].filter(([, , text]) => searchText(text));
      assert(paragraphs.length, `Missing explanation at ${url}`);
      if (index) assert(paragraphs.length > 1 && prose.includes('<a '), `Missing supporting text or links at ${url}`);

      const topic = topicByUrl.get(url);
      assert.equal(topic?.title, (index ? '' : 'Chapter ') + heading[2], url);
      compareContent(topic.text, searchText(index ? prose : explanation), `Guide index for ${url}`);
      assert.equal(topic.sourceUrl, file + '#' + note[1], url);
      compareContent(topic.source, searchText(note[2]), `Specification index for ${url}`);
    }
  }
  const fission = pages.get(chapterFile(6)).source;
  assert(fission.includes('href="chapter-08.html#ch-7-5"'));
  assert(fission.includes('href="reference.html#ch-34-2"'));
});

test('every named rule links its explanation and formula in both directions', () => {
  const guide = 'rules.html';
  const { source } = pages.get(guide);
  const ruleNames = new Set();
  for (let number = 1; number <= chapterPageCount; number++) {
    const file = chapterFile(number);
    const formulas = pages.get(file).source.matchAll(/<figure class="infer-rule" id="([^"]+)"><figcaption><a class="term" href="([^"]+)">(\[[\w-]+\])<\/a><\/figcaption>/g);
    for (const [, id, back, name] of formulas) {
      assert(!ruleNames.has(name), name);
      ruleNames.add(name);
      const formula = file + '#' + id;
      const explanation = guide + '#' + id;
      assert.equal(back, '../' + explanation);
      assert.equal(topicByUrl.get(formula)?.title, name);
      const topic = topicByUrl.get(explanation);
      assert.equal(topic?.title, name);
      assert(topic.text.replace(name, '').trim(), 'Missing explanation of ' + name);
      assert(source.includes('<li id="' + id + '"><a class="term" href="' + formula + '"><code>' + name + '</code></a>'), formula);
    }
  }
  assert.equal(ruleNames.size, source.match(/<li id="rule-/g).length);
});

test('glossary definitions are searchable and linked from prose without nesting links', async () => {
  const glossary = pages.get(glossaryFile)?.source;
  assert(glossary, 'Missing glossary');
  const codeLinks = JSON.parse(await readFile(resolve(dist, 'definitions.json'), 'utf8'));
  const terms = new Map();
  const definitions = glossary.matchAll(/<dt id="([^"]+)"([^>]*)>([^<]+)<\/dt>\s*<dd>(.*?)<\/dd>/gs);
  for (const [, id, attributes, title, definition] of definitions) {
    const url = glossaryFile + '#' + id;
    const topic = topicByUrl.get(url);
    assert.equal(topic?.title, title, url);
    compareContent(topic.text, searchText(definition), url);
    for (const [, names] of attributes.matchAll(/data-(?:also|code)="([^"]+)"/g)) {
      for (const name of names.split('|')) {
        assert(topic.aliases?.includes(searchText(name)), `Missing search alias ${name} at ${url}`);
      }
    }
    for (const name of attributes.match(/data-code="([^"]+)"/)?.[1].split('|') || []) {
      assert.equal(codeLinks[searchText(name)], id, name);
    }
    terms.set(id, new Set(topic.aliases.map(alias => alias.toLowerCase())));
  }
  assert(terms.size > 0, 'Missing glossary definitions');
  assert.equal(terms.size, glossary.match(/<dt\b/g).length, 'Every glossary entry needs a definition');
  const missing = new Set();
  for (const [file, { source }] of pages) {
    if (file === referenceFile) continue;
    const prose = source.replace(/<pre\b[^>]*>.*?<\/pre>/gs, '');
    for (const [, id, label] of prose.matchAll(/<a class="term" href="(?:\.\.\/)?glossary\.html#([^"]+)">(.*?)<\/a>/gs)) {
      const term = searchText(label);
      assert(terms.get(id)?.has(term.toLowerCase()), `Wrong definition #${id} for ${term} in ${file}`);
    }
    let link;
    for (const [tag, code] of prose.matchAll(/<\/?a\b[^>]*>|<code\b[^>]*>(.*?)<\/code>/gs)) {
      if (tag === '</a>') {
        assert(link, `Unexpected closing link in ${file}`);
        link = undefined;
      } else if (code !== undefined) {
        if (!link && !/^-?\d+$/.test(code)) missing.add(`${file} — ${code}`);
      } else {
        assert(!link, `Nested links in ${file}: ${link} and ${tag}`);
        link = tag.match(/href="([^"]+)"/)?.[1];
        assert(link, `Missing link target in ${file}`);
      }
    }
    assert(!link, `Unclosed link in ${file}: ${link}`);
  }
  const exampleLimit = 10;
  assert(!missing.size, `${missing.size} unlinked identifiers\n${[...missing].slice(0, exampleLimit).join('\n')}`);
});

test('standard library API reference covers prelude and all @vesper-std packages', async () => {
  const minIndexedItems = 500;
  const portal = pages.get('std.html')?.source;
  assert(portal, 'Missing std.html portal');
  assert(portal.includes('data-api-global-search'), 'Missing global Std API search widget');
  assert(pages.has('std/prelude.html'), 'Missing std/prelude.html');

  const stdPackagesDir = resolve(root, '..', 'packages', 'vesper-std');
  const entries = await readdir(stdPackagesDir, { withFileTypes: true });
  const expectedCrates = [];
  for (const entry of entries) {
    if (!entry.isDirectory() || entry.name.startsWith('.') || entry.name === 'tests') continue;
    try {
      await access(resolve(stdPackagesDir, entry.name, 'Loom.toml'));
      expectedCrates.push(entry.name);
    } catch {
      // Directory without a Loom manifest is not a publishable package.
    }
  }
  assert(expectedCrates.length > 0, 'Expected @vesper-std packages');

  for (const slug of ['prelude', ...expectedCrates]) {
    const pageFile = `std/${slug}.html`;
    const page = pages.get(pageFile);
    assert(page, `Missing generated API page ${pageFile}`);
    assert(portal.includes(`href="${pageFile}"`), `std.html does not link to ${pageFile}`);
    assert(page.source.includes('<article class="api-article">'), `Missing api-article wrapper in ${pageFile}`);
    assert(page.source.includes('data-api-page-filter'), `Missing in-package filter widget in ${pageFile}`);
    assert(page.ids.has('overview'), `Missing #overview metadata card in ${pageFile}`);
    assert(/#L\d+"/.test(page.source), `Missing line-numbered [src] links in ${pageFile}`);
  }

  const apiIndex = JSON.parse(await readFile(resolve(dist, 'std/api-index.json'), 'utf8'));
  assert(apiIndex.length >= minIndexedItems, `Expected at least ${minIndexedItems} indexed stdlib items, got ${apiIndex.length}`);
  const kinds = new Set(apiIndex.map(rec => rec.kind));
  for (const requiredKind of ['struct', 'enum', 'trait', 'effect', 'sugar', 'fn', 'method', 'const']) {
    assert(kinds.has(requiredKind), `Missing item kind ${requiredKind} in std/api-index.json`);
  }
  for (const rec of apiIndex) {
    const [targetFile, fragment] = rec.url.split('#');
    const targetPage = pages.get(`std/${targetFile}`);
    assert(targetPage, `API index record ${rec.name} points to missing page std/${targetFile}`);
    assert(fragment && targetPage.ids.has(fragment), `API index record ${rec.name} points to missing anchor #${fragment} in std/${targetFile}`);
    assert(rec.sig, `Missing signature on API index record ${rec.name}`);
  }
  const indexedNames = new Set(apiIndex.map(rec => rec.name.split('::').pop()));
  for (const symbol of ['Eq', ' clamp', 'CacheBTree', 'FlatTable', 'Mutex', 'defer'].map(s => s.trim())) {
    assert(indexedNames.has(symbol), `Expected ${symbol} in std/api-index.json`);
  }
});

test('vesper doc library reference covers all ecosystem, systems, and compiler libraries', async () => {
  const minLibraryCrates = 350;
  const minLibraryItems = 30000;
  const expectedDomainCount = 9;
  const portal = pages.get('pkgs.html')?.source;
  assert(portal, 'Missing pkgs.html library portal');
  assert(portal.includes('data-api-global-search'), 'Missing global library search widget on pkgs.html');
  assert(portal.includes('data-crate-grid-filter'), 'Missing domain crate grid filter on pkgs.html');
  const domainSections = [...portal.matchAll(/data-domain-section="([^"]+)"/g)].map(m => m[1]);
  assert.equal(domainSections.length, expectedDomainCount, 'Expected all 9 architectural library domains on pkgs.html');

  const pkgHtmlPages = [...pages.keys()].filter(file => file.startsWith('pkgs/') && file.endsWith('.html'));
  assert(pkgHtmlPages.length >= minLibraryCrates, `Expected at least ${minLibraryCrates} library pages, got ${pkgHtmlPages.length}`);

  for (const representative of [
    'pkgs/warp.html',
    'pkgs/prism-h3.html',
    'pkgs/quarry-txn.html',
    'pkgs/aether-kvm.html',
    'pkgs/chorus.html',
    'pkgs/chrono.html',
    'pkgs/flux.html',
    'pkgs/nexus.html',
    'pkgs/aura.html',
    'pkgs/tensor.html',
    'pkgs/crypto.html',
    'pkgs/anvil.html',
    'pkgs/tempest.html',
    'pkgs/doc.html',
    'pkgs/egraph.html',
    'pkgs/compiler.html',
    'pkgs/lanes.html',
    'pkgs/tool-fetch.html',
    'pkgs/loom-sources.html',
    'pkgs/loom-verify.html',
  ]) {
    const page = pages.get(representative);
    assert(page, `Missing representative library API page ${representative}`);
    assert(portal.includes(`href="${representative}"`), `pkgs.html does not link to ${representative}`);
    assert(page.source.includes('<article class="api-article">'), `Missing api-article in ${representative}`);
    assert(page.ids.has('overview'), `Missing #overview metadata card in ${representative}`);
    assert(/#L\d+"/.test(page.source), `Missing line-numbered [src] links in ${representative}`);
  }

  const anyTypestate = pkgHtmlPages.some(file => pages.get(file).source.includes('class="api-typestate"'));
  assert(anyTypestate, 'Expected linear typestate transition summaries across Vesper libraries');

  const payload = JSON.parse(await readFile(resolve(dist, 'pkgs/api-index.json'), 'utf8'));
  assert(Array.isArray(payload.pkgs) && payload.pkgs.length === pkgHtmlPages.length, 'pkgs/api-index.json crate table mismatch');
  assert(Array.isArray(payload.items) && payload.items.length >= minLibraryItems, `Expected at least ${minLibraryItems} indexed library declarations, got ${payload.items?.length}`);
  for (const [pkgIdx, kindIdx, name, , , sig, , anchor] of payload.items) {
    const [slug] = payload.pkgs[pkgIdx];
    const targetPage = pages.get(`pkgs/${slug}.html`);
    assert(targetPage, `Library API record ${name} points to missing page pkgs/${slug}.html`);
    assert(anchor && targetPage.ids.has(anchor), `Library API record ${name} points to missing anchor #${anchor} in pkgs/${slug}.html`);
    assert(payload.kinds[kindIdx] && sig, `Missing kind or signature on library API record ${name}`);
  }
});

test('browser compiler diagnostics and formatting', () => checkTourWasm(dist));
test('browser compiler agrees with the tour regression corpus', () => compareTour(wasm));

test('debugger traces every runnable listing to its documented output and inspects check-only listings', async () => {
  for (const asset of [
    'debugger-ui.js', 'vesper-trace.js', 'vesper-parse.js',
    'vesper-sugar.js', 'vesper-runtime.js', 'vesper-heap.js', 'vesper-builtins.js',
  ]) {
    await access(resolve(dist, asset));
  }
  const siteJs = await readFile(resolve(dist, 'site.js'), 'utf8');
  const siteCss = await readFile(resolve(dist, 'site.css'), 'utf8');
  assert(siteJs.includes('./debugger-ui.js') && siteJs.includes('attachDebugger'));
  assert(siteCss.includes('.ves-debugger') && siteCss.includes('.dbg-seq-strip'));

  const failures = [];
  let tracedCount = 0;
  let inspectedCount = 0;
  for (const file of pages.keys()) {
    if (file === referenceFile) continue;
    for (const { name, expected, program } of listings(file)) {
      const result = traceProgram(program);
      if (expected !== undefined) {
        tracedCount++;
        if (!result.ok || result.mode !== 'trace' || !result.steps.length || result.output !== expected) {
          failures.push({ file, name, expected, actual: result.ok ? result.output : result.error });
        }
      } else {
        inspectedCount++;
        if (!result.ok || !result.declarations) {
          failures.push({ file, name, expected: 'inspect', actual: result.error });
        }
      }
    }
  }
  assert.deepEqual(failures, []);
  assert(tracedCount >= 170, `Expected >= 170 traced runnable listings, got ${tracedCount}`);
  assert(inspectedCount >= 20, `Expected >= 20 inspected declaration listings, got ${inspectedCount}`);
});

test('memory inspector tracks linear moves, disjoint projections, @fip reuse, lazy WHNF, regions, and handlers', () => {
  const findListing = (page, name) => listings(page).find(x => x.name === name).program;

  // 1. Disjoint slice borrows on ChunkSeq (`disjoint_slices.ves`)
  const slicesTrace = traceProgram(findListing('borrowing.html', 'disjoint_slices.ves'));
  assert.equal(slicesTrace.output, '42');
  assert(slicesTrace.steps.some(st => st.heap.some(h => h.kind === 'ChunkSeq' && h.slices.length === 2)));

  // 2. Disjoint field projections (`deep_projections.ves`)
  const projTrace = traceProgram(findListing('borrowing.html', 'deep_projections.ves'));
  assert.equal(projTrace.output, '142');
  assert(projTrace.steps.some(st => st.frames.some(fr => fr.bindings.some(b => b.locks?.['hdr.seq'] === 'inout' && b.locks?.['stats.sent'] === 'inout'))));

  // 3. `out` uninit -> initialized destination & linear `sink` move (`frame_fill.ves`)
  const outTrace = traceProgram(findListing('functions.html', 'frame_fill.ves'));
  assert.equal(outTrace.output, '142');
  assert(outTrace.steps.some(st => st.frames.some(fr => fr.bindings.some(b => b.name === 'hdr' && b.status === 'uninit'))));
  assert(outTrace.steps.some(st => st.frames.some(fr => fr.bindings.some(b => b.name === 'hdr' && b.status === 'live'))));

  // 4. `@fip` in-place Box cell reuse (`fip_tree.ves` and `unbox` + `reuse_hole`)
  const fipTrace = traceProgram(findListing('data.html', 'fip_tree.ves'));
  assert.equal(fipTrace.output, '42');
  assert(fipTrace.steps.some(st => st.heap.some(h => h.kind === 'Box' && h.reusedCount > 0)));
  const reuseHoleTrace = traceProgram(findListing('data.html', 'fip_unbox_reuse_hole.ves'));
  assert.equal(reuseHoleTrace.output, '42');
  assert(reuseHoleTrace.steps.some(st => st.heap.some(h => h.kind === 'Box' && h.reusedCount > 0)));

  // 5. In-place `lazy` WHNF forcing (`lazy_catenable_list.ves`)
  const lazyTrace = traceProgram(findListing('data.html', 'lazy_catenable_list.ves'));
  assert.equal(lazyTrace.output, '42');
  assert(lazyTrace.steps.some(st => st.kind === 'lazy'));

  // 6. Scoped region bump arena, checkpoint & rewind (`region_commit_order.ves`)
  const regTrace = traceProgram(findListing('regions.html', 'region_commit_order.ves'));
  assert.equal(regTrace.output, '32');
  assert(regTrace.steps.some(st => st.regions.some(r => r.slots.some(s => s.status === 'rewound'))));

  // 7. Stateful & non-tail algebraic effect handlers (`stateful_entropy.ves`, `resumable_ask.ves`)
  const effTrace = traceProgram(findListing('effects.html', 'stateful_entropy.ves'));
  assert.equal(effTrace.output, '42');
  assert(effTrace.steps.some(st => st.handlers.some(h => h.hasState && h.opsHandled > 0)));
  assert.equal(traceProgram(findListing('effects.html', 'resumable_ask.ves')).output, '42');
});

test('interactive explorers cover hygienic macro stepping, SIMD lowering, memory layouts, and projection rules', async () => {
  for (const asset of ['compiler-explorer.js', 'layout-explorer.js', 'explorers-extra.js', 'explorers-ui.js']) {
    await access(resolve(dist, asset));
  }
  const explorersPage = pages.get('explorers.html');
  assert(explorersPage, 'Missing built dist/explorers.html');
  for (const kind of ['macro', 'simd', 'arena', 'projection', 'effects']) {
    assert(explorersPage.source.includes(`data-explorer="${kind}"`), `Missing ${kind} explorer host`);
  }
  assert(pages.get('index.html').source.includes('href="explorers.html"'), 'Missing topbar link to explorers.html');

  const interpret = createInterpreter(async () => WebAssembly.compile(await readFile(wasm)));

  // 1. Macro expansion stepper & Stage-2 agreement
  for (const preset of MACRO_PRESETS) {
    const tr = traceProgram(preset.code);
    assert(tr.ok && tr.mode === 'trace', `Macro preset ${preset.id} failed trace: ${tr.error}`);
    assert(tr.expansionSites.length > 0 && tr.expandedSource.length > 0, `Missing expansion sites on ${preset.id}`);
    assert(tr.steps.some(s => s.isMacroStep && s.expansionId > 0 && s.expLine > 0), `Expected macro steps on ${preset.id}`);
    const stage2Run = await interpret({ source: preset.code, mode: 'run' });
    assert(stage2Run.ok, `Stage-2 run failed on ${preset.id}: ${stage2Run.output}`);
    assert.equal(tr.output, stage2Run.output, `Output mismatch on macro preset ${preset.id}`);
    const stage2Expand = await interpret({ source: preset.code, mode: 'expand' });
    assert(stage2Expand.ok && stage2Expand.output.length > 0, `Stage-2 expand failed on ${preset.id}`);
  }
  const hygTrace = traceProgram(MACRO_PRESETS[0].code);
  assert.equal(hygTrace.output, '42');
  assert(hygTrace.steps.some(st => st.frames.some(fr => fr.hygienicBindings?.some(hb => hb.name.startsWith('total (hyg#')))));
  const cbvTrace = traceProgram(MACRO_PRESETS[1].code);
  assert.equal(cbvTrace.output, '46');
  assert(cbvTrace.steps.some(st => st.frames.some(fr => fr.hygienicBindings?.some(hb => hb.name.startsWith('$val (arg#')))));

  // 2. SIMD compiler explorer & Codex zero-heap classifier
  assert(hasSimdConstructs(SIMD_PRESET));
  const lowered = lowerSimdToTargets(SIMD_PRESET);
  assert(
    lowered.hasSimd
      && lowered.avx2.length >= 6
      && lowered.avx2.length === lowered.neon.length
      && lowered.neon.length === lowered.wasm.length
      && lowered.sve2.length === lowered.avx2.length
      && lowered.rvv1.length === lowered.avx2.length,
  );
  const sim128 = simulateSimdKernel({ profile: 'Baseline128', needle: 36, maskLo: 0, maskHi: 10, opMode: 'eq_count' });
  assert.equal(sim128.width, 16);
  assert.equal(sim128.bits, 128);
  assert.equal(sim128.hitMask.filter(Boolean).length, 4);
  const sim256 = simulateSimdKernel({ profile: 'Avx2', needle: 36, maskLo: 0, maskHi: 22, opMode: 'eq_count' });
  assert.equal(sim256.width, 32);
  assert.equal(sim256.bits, 256);
  assert.equal(sim256.hitMask.filter(Boolean).length, 8);
  const simdTrace = traceProgram(SIMD_PRESET);
  const dispatchFn = simdTrace.declarations.functions.find(f => f.name === 'scan_dispatch');
  const badges = classifyFunctionCapabilities(dispatchFn, SIMD_PRESET.split('\n'));
  assert(badges.some(b => b.label === 'Zero-Alloc (eff [])'));

  // 3. Static struct & wire byte-layout calculations + [T-CallProj] projection matrix
  const aligned = computeStructLayout(
    { name: 'P', mode: 'copy', tiled: null, fields: [{ name: 'a', ty: 'u8' }, { name: 'b', ty: 'u64' }, { name: 'c', ty: 'u8' }, { name: 'd', ty: 'u32' }] },
    'struct P { a: u8, b: u64, c: u8, d: u32 }',
  );
  assert.equal(aligned.totalSize, 24);
  assert(aligned.totalPadding > 0);
  const wireLayout = computeStructLayout(
    { name: 'W', mode: 'copy', tiled: null, fields: [{ name: 'a', ty: 'u8' }, { name: 'b', ty: 'u64be' }, { name: 'c', ty: 'u8' }, { name: 'd', ty: 'u32be' }] },
    'wire copy struct W { a: u8, b: u64be, c: u8, d: u32be }',
  );
  assert.equal(wireLayout.isWire, true);
  assert.equal(wireLayout.totalSize, 14);
  assert.equal(wireLayout.totalPadding, 0);

  assert.equal(evaluateProjectionRule({ path: 'b.net.rx', pass: 'inout' }, { path: 'b.metrics.rx_packets', pass: 'inout' }, false).ok, true);
  assert.equal(evaluateProjectionRule({ path: 'b.net', pass: 'inout' }, { path: 'b.net.rx', pass: 'in' }, false).code, 'E0301');
  assert.equal(evaluateProjectionRule({ path: 'b.net.rx', pass: 'inout' }, { path: 'b.metrics.rx_packets', pass: 'inout' }, true).code, 'E0402');

  // 4. Bulk ChunkSeq, byte-class scan, and ASCII folding builtins in debugger tracer
  const byteScanTrace = traceProgram(`fn main() -> u64 {
    let view = "VESP".as_bytes();
    let mut buf = ChunkSeq::new();
    buf.extend_ascii_lowercase(in view);
    let _ = buf.try_extend_from_within(0, 2);
    let expected = "vespve".as_bytes();
    let ok = buf.as_slice().eq_ignore_ascii_case(in expected);
    let pos = buf.as_slice().find_byte(101_u8) ?? 0;
    if ok && buf.as_slice().sum_be16() > 0 { 41 +% pos } else { 0 }
}`);
  assert.equal(byteScanTrace.output, '42');

  // 5. AppendBuffer::try_push, Shared raw/ptr_eq handles, and try_copy_within in debugger tracer
  const appendSharedTrace = traceProgram(`fn main() -> u64 {
    let buf = AppendBuffer::with_capacity(4);
    let ok0 = buf.try_push(0, 10_u64);
    let ok1 = buf.try_push(1, 20_u64);
    let sh = Shared::new(12_u64);
    let sh2 = Shared::from_raw(Shared::into_raw(sh.clone()));
    let same = Shared::ptr_eq(in sh, in sh2);
    let mut seq = ChunkSeq::new();
    for v in [3_u64, 7_u64, 0_u64, 0_u64] {
        seq.push(v);
    }
    let copied = seq.try_copy_within(0, 2, 2);
    if ok0 && ok1 && same && copied {
        (buf.get(0) ?? 0) +% (buf.get(1) ?? 0) +% sh2.load() +% ((seq.try_get(3) ?? 0) -% 7)
    } else {
        0
    }
}`);
  assert.equal(appendSharedTrace.output, '42');
  assert(appendSharedTrace.steps.some(st => st.heap.some(h => h.kind === 'AppendBuffer' && h.len === 2)));
});
