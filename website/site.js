import { createRunner } from './tour-client.js';
import { bindFormatting } from './editor-format.js';
import { attachDebugger } from './debugger-ui.js';
import { mountExplorers } from './explorers-ui.js';

const paths = {
  menu: 'M3 6h18M3 12h18M3 18h18',
  close: 'm5 5 14 14M19 5 5 19',
  search: 'M18 10.5a7.5 7.5 0 1 1-15 0 7.5 7.5 0 0 1 15 0ZM16 16l5 5',
  sun: 'M17 12a5 5 0 1 1-10 0 5 5 0 0 1 10 0ZM12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.4 1.4m11.2 11.2L19 19M5 19l1.4-1.4M17.6 6.4 19 5',
  moon: 'M20.9 13A9 9 0 0 1 11 3.1 9 9 0 1 0 20.9 13Z',
  github: 'M12 .8a11.5 11.5 0 0 0-3.64 22.41c.58.11.79-.25.79-.56v-2.2c-3.2.7-3.87-1.36-3.87-1.36-.52-1.33-1.28-1.68-1.28-1.68-1.04-.72.08-.7.08-.7 1.16.08 1.77 1.19 1.77 1.19 1.03 1.76 2.7 1.25 3.36.96.1-.74.4-1.25.73-1.54-2.55-.29-5.23-1.28-5.23-5.68 0-1.26.45-2.29 1.19-3.09-.12-.29-.52-1.46.11-3.04 0 0 .97-.31 3.17 1.18a11 11 0 0 1 5.76 0c2.19-1.49 3.16-1.18 3.16-1.18.63 1.58.23 2.75.11 3.04a4.45 4.45 0 0 1 1.19 3.09c0 4.42-2.69 5.38-5.25 5.67.41.36.78 1.06.78 2.14v3.2c0 .31.21.68.8.56A11.5 11.5 0 0 0 12 .8Z',
  book: 'M12 6q-4-3-10-1v14q6-2 10 1 4-3 10-1V5q-6-2-10 1v14',
  download: 'M12 3v12m-5-5 5 5 5-5M3 15v4q0 2 2 2h14q2 0 2-2v-4',
  bolt: 'M14 2 4 14h7l-1 8 10-12h-7Z',
  folder: 'M3 6q0-2 2-2h5l2 3h7q2 0 2 2v9q0 2-2 2H5q-2 0-2-2ZM3 10h18',
  box: 'm12 2 9 5v10l-9 5-9-5V7Zm0 20V12M3 7l9 5 9-5',
  function: 'M4 21c3 1 4-1 5-5l2-9q1-5 5-4M6 10h8m0 3 6 7m0-7-6 7',
  branch: 'M6 3v12m3 3a3 3 0 1 1-6 0 3 3 0 0 1 6 0Zm12-12a3 3 0 1 1-6 0 3 3 0 0 1 6 0ZM6 15q1-3 6-3t6-3',
  layers: 'm12 2 10 5-10 5L2 7Zm-10 10 10 5 10-5M2 17l10 5 10-5',
  key: 'M21 8a5.5 5.5 0 0 1-7.8 5L10 16H7v3l-2 2H2v-4l8-8a5.5 5.5 0 0 1 11-1Zm-4-1h.01',
  split: 'M5 21v-3q0-3 4-6L19 3m-6 0h6v6M5 3v6q0 2 2 3m6 1 6 7m-6 0h6v-6',
  waves: 'M2 7q3-4 7-1t7 0q3-3 6-1M2 13q3-4 7-1t7 0q3-3 6-1M2 19q3-4 7-1t7 0q3-3 6-1',
  terminal: 'm4 5 7 7-7 7m9 0h8',
  flask: 'M8 3h8M10 3v7L4 20q0 1 2 1h12q2 0 2-1l-6-10V3M8 14h8',
  package: 'm12 2 9 5v10l-9 5-9-5V7Zm0 20V12M3 7l9 5 9-5M8 5l8 4.5V13',
  library: 'M4 4v16m5-17v17m4-14v14m3-16 5 16',
  file: 'M5 2h9l5 5v15H5Zm9 0v6h5M9 12h6m-6 4h6',
  users: 'M14 21v-2q0-4-5-4H7q-5 0-5 4v2M12 7a4 4 0 1 1-8 0 4 4 0 0 1 8 0Zm4-4a4 4 0 0 1 0 8m1 4q5 0 5 4v2',
  list: 'M8 6h13M8 12h13M8 18h13M3 6h.5M3 12h.5M3 18h.5',
  edit: 'm15 5 4 4M4 16 17 3q1-1 2 0l2 2q1 1 0 2L8 20l-5 1Z',
  format: 'M4 5h16M9 10h11M9 15h8M4 20h16M3 10l2.5 2.5L3 15',
  issue: 'M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM12 12h.01',
  left: 'M20 12H4m7 7-7-7 7-7',
  right: 'M4 12h16m-7-7 7 7-7 7',
  code: 'm7 7-5 5 5 5m10-10 5 5-5 5m-4-13-4 16',
  play: 'M5 3v18l15-9Z',
  copy: 'M10 9h9q2 0 2 2v8q0 2-2 2h-9q-2 0-2-2v-8q0-2 2-2ZM4 15q-2 0-2-2V5q0-2 2-2h9q2 0 2 2',
  check: 'm4 12 5 5L20 6',
  reset: 'M3 4v6h6M4 10a8 8 0 1 1 1 7',
  grid: 'M3 3h7v7H3Zm11 0h7v7h-7ZM3 14h7v7H3Zm11 0h7v7h-7Z',
  puzzle: 'M12 3a2.5 2.5 0 0 1 2.5 2.5V7H19a2 2 0 0 1 2 2v4.5h-1.5a2.5 2.5 0 0 0 0 5H21V20a1 1 0 0 1-1 1H5a2 2 0 0 1-2-2V9a2 2 0 0 1 2-2h4.5V5.5A2.5 2.5 0 0 1 12 3Z',
  cpu: 'M7 7h10v10H7ZM9 3v4m6-4v4M9 17v4m6-4v4M3 9h4m-4 6h4m10-6h4m-4 6h4',
  compass: 'M12 2a10 10 0 1 0 0 20 10 10 0 0 0 0-20Zm4.2 5.8-2.4 6-6 2.4 2.4-6Z',
  gauge: 'M12 14l4-4M4.9 19.1a10 10 0 1 1 14.2 0M12 4v2M6 8l1.5 1.5M18 8l-1.5 1.5',
  link: 'M10 13a5 5 0 0 0 7.1 0l2.8-2.8a5 5 0 0 0-7.1-7.1L11.2 4.7M14 11a5 5 0 0 0-7.1 0L4.1 13.8a5 5 0 0 0 7.1 7.1l1.6-1.6',
  debug: 'M12 7a4 4 0 0 1 4 4v4a4 4 0 0 1-8 0v-4a4 4 0 0 1 4-4Zm-2.5-1.5a2.5 2.5 0 0 1 5 0M4 11h4m8 0h4M5 7l3 2m11-2-3 2M5 17l3-2m11 2-3-2',
};

function icon(name) {
  const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  const path = document.createElementNS(svg.namespaceURI, 'path');
  svg.setAttribute('class', 'icon');
  svg.setAttribute('viewBox', '0 0 24 24');
  svg.setAttribute('aria-hidden', 'true');
  path.setAttribute('d', paths[name]);
  path.setAttribute('stroke', name === 'github' ? 'none' : 'currentColor');
  path.setAttribute('stroke-width', name === 'issue' ? '2.4' : '1.75');
  path.setAttribute('stroke-linecap', 'round');
  path.setAttribute('stroke-linejoin', 'round');
  path.setAttribute('fill', name === 'github' ? 'currentColor' : 'none');
  svg.append(path);
  return svg;
}

const one = selector => document.querySelector(selector);
const siteRoot = new URL('.', import.meta.url);
const all = selector => [...document.querySelectorAll(selector)];
const element = (tag, className, text) => {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text) node.textContent = text;
  return node;
};

for (const item of all('[data-icon]')) item.prepend(icon(item.dataset.icon));

const theme = one('.theme');
const root = document.documentElement;
function setThemeButton() {
  const dark = root.dataset.vesperTheme === 'dusk';
  theme.title = dark ? 'Switch to light theme' : 'Switch to dark theme';
  theme.setAttribute('aria-label', theme.title);
  theme.replaceChildren(icon(dark ? 'moon' : 'sun'));
}
setThemeButton();
theme.onclick = () => {
  root.dataset.vesperTheme = root.dataset.vesperTheme === 'dusk' ? 'dawn' : 'dusk';
  setThemeButton();
  try { localStorage.setItem('vesper-theme', root.dataset.vesperTheme); } catch { /* Private browsing */ }
};

const menu = one('.menu');
const topics = one('#topics');
const mobile = matchMedia('(max-width: 880px)');
function revealCurrent(container) {
  const active = container.querySelector('[aria-current]');
  if (!active || !active.offsetHeight) return;
  const top = active.offsetTop - container.scrollTop;
  if (top < 0 || top + active.offsetHeight > container.clientHeight) {
    container.scrollTop = active.offsetTop - container.clientHeight / 2;
  }
}
function toggleMenu(open) {
  topics.classList.toggle('open', open);
  if (open) revealCurrent(topics);
  menu.setAttribute('aria-expanded', open);
  menu.setAttribute('aria-label', open ? 'Close navigation' : 'Open navigation');
  menu.replaceChildren(icon(open ? 'close' : 'menu'));
  one('main').inert = one('.rail').inert = open;
}
menu.onclick = () => toggleMenu(!topics.classList.contains('open'));
mobile.onchange = () => {
  toggleMenu(false);
  revealCurrent(topics);
};
revealCurrent(topics);
document.addEventListener('click', event => {
  const path = event.composedPath();
  if (topics.classList.contains('open') && !path.includes(topics) && !path.includes(menu)) toggleMenu(false);
});

const rail = one('.rail');
const headings = [one('#main'), ...all('article h2[id]:not(#overview)')];
const outline = headings.map((heading, index) => {
  const label = index ? heading.textContent.replace(/^(Part [IVX]+)\. .*/, '$1') : 'Overview';
  const link = element('a', '', label);
  link.href = '#' + heading.id;
  one('.outline').append(link);
  return link;
});
function updateOutline() {
  const header = one('.topbar').offsetHeight;
  const current = headings.findLastIndex(heading => heading.getBoundingClientRect().top <= header * 2);
  const bottom = Math.ceil(window.scrollY + window.innerHeight) >= root.scrollHeight;
  const anchor = headings.findIndex(h => '#' + h.id === location.hash && h.getBoundingClientRect().top >= header);
  const lastVisible = anchor >= 0 ? anchor : headings.length - 1;
  const position = bottom && window.scrollY ? lastVisible : Math.max(0, current);
  if (outline[position].hasAttribute('aria-current')) return;
  rail.querySelector('[aria-current]')?.removeAttribute('aria-current');
  outline[position].setAttribute('aria-current', 'location');
  revealCurrent(rail);
}
window.addEventListener('scroll', updateOutline, { passive: true });
function revealTarget() {
  const target = document.getElementById(location.hash.slice(1));
  const panel = target?.closest('details.source-note, details.api-impl-group');
  if (panel && !panel.open) {
    panel.open = true;
    target.scrollIntoView({ block: 'start' });
  }
  updateOutline();
}
window.addEventListener('hashchange', revealTarget);
window.addEventListener('resize', () => {
  updateOutline();
  revealCurrent(rail);
});
revealTarget();

const search = one('#search');
const input = search.querySelector('input');
const matches = search.querySelector('.matches');
let index;
const resultLimit = 12;
const titleMatchWeight = 4;
const prefixMatchWeight = 8;
const definitionWeight = prefixMatchWeight + titleMatchWeight;
const sourceOnlyWeight = 0.5;
function showMatches() {
  const query = input.value.trim().toLowerCase();
  const words = query.split(/\s+/);
  const found = index.map(item => {
    const title = item.title.toLowerCase();
    const aliases = item.aliases?.map(name => name.toLowerCase()) || [];
    const text = [item.section, item.text, ...aliases].join(' ').toLowerCase();
    if (aliases.includes(query)) return { ...item, score: definitionWeight + words.length };
    const score = words.reduce((sum, word) => sum + (title.includes(word) ? titleMatchWeight :
      text.includes(word) ? 1 : -Infinity), title.startsWith(query) ? prefixMatchWeight : 0);
    if (score < 0 && item.source) {
      const source = item.source.toLowerCase();
      if (words.every(word => title.includes(word) || text.includes(word) || source.includes(word))) {
        return { ...item, section: 'Specification · ' + item.section, score: sourceOnlyWeight, url: item.sourceUrl };
      }
    }
    return { ...item, score };
  }).filter(item => item.score > 0 && (query || !item.url.includes('#')))
    .sort((a, b) => b.score - a.score).slice(0, resultLimit);
  matches.replaceChildren();
  for (const item of found) {
    const link = element('a', '', item.title);
    link.append(element('small', '', item.section));
    link.href = new URL(item.url, siteRoot);
    link.onclick = () => search.close();
    matches.append(link);
  }
  matches.scrollTop = 0;
  if (found.length) matches.firstChild.setAttribute('aria-current', 'true');
  else matches.append(element('p', '', 'No matches. Try a different term.'));
}
async function openSearch() {
  toggleMenu(false);
  search.showModal();
  input.focus();
  input.select();
  if (!index) {
    matches.replaceChildren(element('p', '', 'Loading documentation…'));
    try {
      const response = await fetch(new URL('search.json', siteRoot));
      if (!response.ok) throw new Error();
      index = await response.json();
    } catch {
      matches.replaceChildren(element('p', '', 'Search is unavailable. Use the topic list or try again later.'));
      return;
    }
  }
  showMatches();
}
one('.search-open').onclick = openSearch;
if (/Mac|iPhone|iPad/.test(navigator.platform)) one('kbd').textContent = '⌘ K';
one('.query button').onclick = () => search.close();
search.onclick = event => { if (event.target === search) search.close(); };
input.oninput = () => { if (index) showMatches(); };
input.onkeydown = event => {
  const current = matches.querySelector('[aria-current]');
  if (!current) return;
  if (event.key === 'Enter') {
    event.preventDefault();
    current.click();
  }
  if (!['ArrowDown', 'ArrowUp'].includes(event.key)) return;
  event.preventDefault();
  const next = event.key === 'ArrowDown' ? current.nextSibling || matches.firstChild : current.previousSibling || matches.lastChild;
  current.removeAttribute('aria-current');
  next.setAttribute('aria-current', 'true');
  next.scrollIntoView({ block: 'nearest' });
};
document.addEventListener('keydown', event => {
  if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === 'k') {
    event.preventDefault();
    openSearch();
  }
  if (event.key === 'Escape' && topics.classList.contains('open')) {
    toggleMenu(false);
    menu.focus();
  }
});

function button(name, label, text) {
  const btn = element('button', name, text);
  btn.title = label;
  btn.setAttribute('aria-label', label);
  btn.prepend(icon(name));
  return btn;
}

const tokenPattern = /(?<comment>\/\/.*)|(?<string>r#+"[\s\S]*?"#+|r"(?:[^"\\])*"|b?"(?:\\.|[^"\\])*"|b?'(?:\\.|[^'\\])')|(?<name>r#[A-Za-z_]\w*)|(?<keyword>\b(?:pub|fn|gen|let|mut|const|if|else|match|for|while|loop|break|continue|in|inout|out|sink|uninit|return|yield|from|impl|trait|model|dyn|where|type|struct|enum|quotient|repr|modulo|clock|alias|capability|measure|emits|wire|extern|sys|nocapture|region|sugar|rule|macro|quote|use|eff|effect|handle|state|with|mod|linear|affine|copy|ghost|requires|ensures|escrow|reap|tiled|hot|cold|true|false|test)\b)|(?<type>\b(?:[ui]\d+|usize|isize|f32|f64|bool|[A-Z]\w*)\b)|(?<function>\b[a-z_]\w*(?=\())|(?<number>\b(?:0x[0-9a-fA-F_]+|0b[01_]+|\d[\d_]*(?:\.\d[\d_]*)?)(?:_?(?:[ui]\d+|f32|f64))?\b)|(?<name2>\b[a-z_]\w*\b)/g;
const declarations = new Map([['fn', 'function'], ['struct', 'struct'], ['enum', 'enum'], ['quotient', 'quotient'], ['effect', 'effect'], ['trait', 'trait'], ['model', 'model'], ['const', 'constant'], ['sugar', 'sugar'], ['macro', 'macro']]);
function appendTokens(parent, text, link, pattern = tokenPattern) {
  let cursor = 0;
  for (const token of text.matchAll(pattern)) {
    const rawKind = Object.keys(token.groups).find(key => token.groups[key]);
    const kind = rawKind === 'name2' ? 'name' : rawKind;
    const span = element('span', kind, token[0]);
    link?.(span, token, kind);
    parent.append(text.slice(cursor, token.index), span);
    cursor = token.index + token[0].length;
  }
  parent.append(text.slice(cursor));
}

// A `.vsys` v2 file has no reserved words: a word is a keyword only where the
// parser reads it as one, so most alternatives look at a neighbor.
const sysModule = /^(?:\s|\/\/.*)*sys\s+module\b/;
const vsysPattern = /(?<comment>\/\/.*)|(?<string>"(?:\\.|[^"\\])*")|(?<number>\b(?:0[xX][0-9a-fA-F_]+|0[oO][0-7_]+|0[bB][01_]+|\d[\d_]*)\b)|(?<function>(?<=\b(?:fn|drop)\s+)[A-Za-z_]\w*|(?<=\.)is_(?:none|some)\b)|(?<keyword>@[A-Za-z_]\w*|(?<=\*\s*)(?:const|mut|out)\b|\bsys(?=\s+module\b)|(?<=\bsys\s+)module\b|\blink(?=\s+(?:system|dynamic|static|framework|wasm_import|bundled|none)\b)|(?<=\blink\s+)(?:system|dynamic|static|framework|wasm_import|bundled|none)\b|\bc(?=\s+(?:struct|union)\b)|(?<=\bc\s+)(?:struct|union)\b|\bopaque(?=\s+(?:type|c)\b)|\bextern(?=\s+(?:resource|mapping)\b)|(?<=\bextern\s+)(?:resource|mapping)\b|\b(?:capability|type|const|enum|flags|fnptr|callback|fn|interface|dynload|drop|as)(?=\s+[A-Za-z_])|\b(?:linear|affine|portable|pinned|contended|uncontended|in|inout|out|sink|nocapture|retain)(?=\s+[A-Za-z_])|\bwhere\b(?!\s*:)|\b(?:when|raw)(?=\s*=(?!=))|\bzero_first\b|\b(?:sizeof|alignof|offsetof|all|any|not)(?=\s*\())|(?<type>\b(?:u8|u16|u32|u64|usize|i8|i16|i32|i64|isize|f32|f64|bool|c_bool32|c_void|c_char|c_schar|c_uchar|c_short|c_ushort|c_int|c_uint|c_long|c_ulong|c_size|c_ssize|c_wchar)\b(?!\s*:)|\b[A-Z]\w*\b)|(?<name>\b[A-Za-z_]\w*\b)/g;

function paintSysModule(code) {
  const source = code.textContent.replace(/\n$/, '');
  code.replaceChildren();
  source.split('\n').forEach((text, index) => {
    const line = element('span', 'line');
    line.dataset.number = index + 1;
    appendTokens(line, text, undefined, vsysPattern);
    code.append(line);
  });
}

function highlight(code, definitions, symbols, listing) {
  const source = code.textContent;
  const locals = new Map();
  const panel = code.closest('.source-note');
  const glossary = new URL('glossary.html', siteRoot);
  // Track names in the small teaching examples. Copied and executed code
  // always comes from the original source, independent of these links.
  function linkToken(span, token, kind, lineNumber) {
    const name = token[0];
    if (!definitions || ['number', 'string', 'comment'].includes(kind)) return;
    const before = token.input.slice(0, token.index);
    const after = token.input.slice(token.index + name.length);
    const previous = before.match(/(\w+)\s+$/)?.[1];
    const declaration = declarations.get(previous);
    const parameter = /\bfn\s+\w+\([^)]*$/.test(before) && /^(?:\.\{[^}]+\})?\s*:(?!:)/.test(after);
    const binding = /\b(?:let(?:\s+mut)?|for)\s+$/.test(before) && kind === 'name' && name !== 'mut';
    const local = parameter || binding;
    const field = !panel && !before.trim() && kind === 'name' && /^\s*:(?!:)/.test(after);
    if (declaration) locals.clear();
    const reference = locals.get(name) || symbols.get(name);
    const meaning = parameter ? 'parameter' : binding ? 'binding' : field ? 'struct' : definitions.get(name) || declaration;
    const link = element('a', 'symbol', name);
    if (declaration || local || field || (!panel && !reference && !meaning)) {
      // A field, enum case or pattern binding can also introduce a name.
      const role = kind === 'type' ? 'enum' : kind === 'function' ? 'function' : 'binding';
      link.id = 'listing-' + listing + '-' + lineNumber + '-' + token.index;
      const scope = local || (!field && !declaration && kind === 'name') ? locals : symbols;
      scope.set(name, '#' + link.id);
      link.href = glossary + '#' + (meaning || role);
    } else if (reference) {
      link.href = reference;
    } else if (meaning) {
      link.href = glossary + '#' + meaning;
    } else {
      link.href = '#' + panel.id.replace(/^spec-/, '');
    }
    span.replaceChildren(link);
  }
  code.replaceChildren();
  // Keep the formatter's final newline for Edit and Copy without numbering
  // an extra empty row in the read-only listing.
  const display = panel ? source : source.replace(/\n$/, '');
  display.split('\n').forEach((text, index) => {
    const line = element('span', panel ? '' : 'line');
    if (panel && index) code.append('\n');
    line.dataset.number = index + 1;
    appendTokens(line, text, (span, token, kind) => linkToken(span, token, kind, index));
    code.append(line);
  });
}

// Keep the native textarea in charge of typing, selection, undo and clipboard
// operations. Only the layer underneath it needs to change for syntax colors.
function createEditorView(editor) {
  const view = element('div', 'editor-view');
  const colors = element('div', 'editor-colors');
  colors.setAttribute('aria-hidden', 'true');
  colors.inert = true;
  view.append(colors, editor);

  function syncScroll() {
    colors.scrollTop = editor.scrollTop;
    colors.scrollLeft = editor.scrollLeft;
  }
  editor.addEventListener('scroll', syncScroll);
  // The text area can gain or lose a scrollbar as the reader types or resizes it.
  new ResizeObserver(() => {
    colors.style.width = editor.clientWidth + 'px';
    colors.style.height = editor.clientHeight + 'px';
    syncScroll();
  }).observe(editor);

  function paint() {
    const source = editor.value;
    const fragment = document.createDocumentFragment();
    source.split('\n').forEach((text, index) => {
      if (index) fragment.append('\n');
      appendTokens(fragment, text);
    });
    // Give the last empty row the same height as the textarea's caret row.
    if (source.endsWith('\n')) fragment.append('\u200b');
    colors.replaceChildren(fragment);
    syncScroll();
  }
  return { view, paint, clear: () => colors.replaceChildren() };
}

const redraw = new WeakMap();
async function linkListings() {
  for (const code of all('pre[data-file$=".vsys"] code')) {
    if (sysModule.test(code.textContent)) paintSysModule(code);
  }
  const listings = all('pre[data-file$=".ves"] code, .source-note pre code:is([data-lang="rust"], [data-lang="vesper"])');
  if (!listings.length) return;
  let definitions;
  try {
    const response = await fetch(new URL('definitions.json', siteRoot));
    if (response.ok) definitions = new Map(Object.entries(await response.json()));
  } catch {
    // Offline copies can still highlight and run the examples.
  }
  const files = new Map();
  listings.forEach((code, index) => {
    const practice = code.closest('.practice');
    const file = code.parentElement.dataset.file || code;
    function prepare() {
      if (practice) wireExample(code.parentElement);
      if (!files.has(file)) files.set(file, new Map());
      // A user can rename or remove a binding between edits.
      const editable = code.parentElement.hasAttribute('data-editable');
      const render = () => highlight(code, definitions, editable ? new Map() : files.get(file), index);
      if (editable) redraw.set(code, render);
      render();
    }
    // The full reference contains every exercise. Build only the editors
    // readers actually open, leaving plain source available without JS.
    if (practice && !practice.open) practice.addEventListener('toggle', prepare, { once: true });
    else prepare();
  });
  revealTarget();
}

const request = createRunner();
const feedbackDuration = 1800;
const minEditorRows = 4;
const maxEditorRows = 24;

function addFormatting(view, editor, file, changed) {
  const bar = element('div', 'format-bar');
  const label = element('label');
  const automatic = element('input');
  automatic.type = 'checkbox';
  automatic.setAttribute('aria-label', 'Format on type for ' + file);
  label.append(automatic, 'Format on type');
  const format = button('format', 'Format ' + file, 'Format');
  format.title += ' (Shift+Alt+F)';
  format.setAttribute('aria-keyshortcuts', 'Shift+Alt+F');
  const status = element('span', 'format-status');
  status.setAttribute('role', 'status');
  bar.append(label, status, format);
  view.append(bar);
  return bindFormatting({ editor, file, automatic, format, status, request, changed });
}

function wireExample(pre) {
  const { file, output: expected } = pre.dataset;
  const original = pre.textContent;
  const editable = pre.hasAttribute('data-editable');
  const interactive = editable && Boolean(pre.closest('.spec'));
  const block = element('div', file ? 'example' : 'example terminal');
  pre.replaceWith(block);
  const controls = file ? element('div', 'example-bar') : block;
  if (file) {
    const label = element('span', 'filename', file);
    label.prepend(icon('code'));
    controls.append(label);
    block.append(controls);
  }
  const editor = element('textarea', 'editor');
  const source = () => editable ? editor.value : original;
  const result = element('output');
  let revision = 0;
  let cancelFormat;
  let editorView;
  let refreshPre;
  let debuggerHook;
  let runButton;
  result.hidden = true;
  block.append(pre);
  if (editable) {
    editor.spellcheck = false;
    editor.autocapitalize = 'off';
    editor.setAttribute('autocorrect', 'off');
    editor.setAttribute('aria-label', interactive ? 'Edit ' + file : 'Vesper source code');
    editor.value = original;
    const { view, paint, clear } = createEditorView(editor);
    editorView = view;
    view.hidden = interactive;
    pre.hidden = !interactive;
    block.append(view);
    if (!view.hidden) paint();
    const reset = button('reset', 'Reset example');
    const refresh = () => {
      const code = pre.querySelector('code');
      code.textContent = source();
      redraw.get(code)?.();
    };
    refreshPre = refresh;
    const changed = () => {
      revision++;
      result.hidden = true;
      reset.hidden = interactive && source() === original;
      if (!view.hidden) paint();
      debuggerHook?.notifySourceChanged();
    };
    cancelFormat = addFormatting(view, editor, file, changed);
    reset.onclick = () => {
      cancelFormat();
      editor.value = original;
      changed();
      if (view.hidden) refresh();
      else editor.focus();
    };
    if (interactive) {
      block.classList.add('interactive');
      editor.wrap = 'off';
      reset.hidden = true;
      const edit = button('edit', 'Edit ' + file, 'Edit');
      edit.onclick = () => {
        const editing = view.hidden;
        if (editing) debuggerHook?.closeDebugger();
        view.hidden = !editing;
        pre.hidden = editing;
        edit.replaceChildren(icon(editing ? 'check' : 'edit'), editing ? 'Done' : 'Edit');
        edit.title = editing ? 'Done editing ' + file : 'Edit ' + file;
        edit.setAttribute('aria-label', edit.title);
        if (editing) {
          editor.rows = Math.max(minEditorRows, Math.min(maxEditorRows, source().split('\n').length));
          paint();
          editor.focus({ preventScroll: true });
        } else {
          cancelFormat();
          clear();
          refresh();
        }
      };
      controls.append(edit);
    }
    controls.append(reset);
  }
  block.append(result);
  if (expected !== undefined) {
    const run = button('play', 'Run ' + file, 'Run');
    run.className = 'run';
    runButton = run;
    controls.append(run);
    editor.onkeydown = event => {
      if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
        event.preventDefault();
        run.click();
      }
    };
    run.onclick = async () => {
      cancelFormat?.();
      const submitted = revision;
      result.hidden = false;
      result.classList.remove('error');
      result.textContent = 'Running…';
      run.disabled = true;
      const { ok, output } = await request(source());
      run.disabled = false;
      if (submitted !== revision) return;
      result.classList.toggle('error', !ok);
      result.textContent = output;
    };
  }
  const copy = button('copy', 'Copy code');
  controls.append(copy);
  if (file?.endsWith('.ves')) {
    debuggerHook = attachDebugger({
      block, pre, controls, runButton, copyButton: copy,
      source, file, expected, editable, editorView, refreshPre, request, icon,
    });
  }
  copy.onclick = async () => {
    const status = one('#copy-status');
    try {
      await navigator.clipboard.writeText(source());
      copy.replaceChildren(icon('check'));
      copy.classList.add('copied');
      status.textContent = 'Code copied';
    } catch {
      if (editable && pre.hidden) editor.select();
      else window.getSelection().selectAllChildren(pre);
      status.textContent = 'Code selected. Use your keyboard to copy.';
    }
    setTimeout(() => {
      copy.replaceChildren(icon('copy'));
      copy.classList.remove('copied');
      status.textContent = '';
    }, feedbackDuration);
  };
}
for (const pre of all('article:not(.spec) > pre, article.spec > pre[data-editable]')) wireExample(pre);
for (const code of all('.api-sig code, .api-doc-code code, .api-verify-line code')) {
  const source = code.textContent.replace(/\n$/, '');
  code.replaceChildren();
  appendTokens(code, source);
}
linkListings();

const pageFilter = one('[data-api-page-filter]');
if (pageFilter) {
  const filterInput = pageFilter.querySelector('.api-filter-input');
  const pills = [...pageFilter.querySelectorAll('[data-kind-filter]')];
  const emptyNote = pageFilter.querySelector('.api-filter-empty');
  const summaryTables = all('.api-summary-table');
  const topItems = all('.api-item[data-api-entry]');
  const sectionHeadings = all('article h2[data-api-section], article h2#builtin-impls');
  let activeKind = 'all';

  function applyPageFilter() {
    const query = filterInput.value.trim().toLowerCase();
    const words = query ? query.split(/\s+/) : [];
    let visibleCount = 0;

    for (const table of summaryTables) {
      let tableVisible = 0;
      for (const row of table.querySelectorAll('.api-summary-row[data-api-entry]')) {
        const kindOk = activeKind === 'all' || row.dataset.kind === activeKind;
        const textOk = words.every(word => row.dataset.search.includes(word));
        const show = kindOk && textOk;
        row.hidden = !show;
        if (show) tableVisible++;
      }
      table.hidden = tableVisible === 0;
      const prevHeading = table.previousElementSibling;
      if (prevHeading?.tagName === 'H2') prevHeading.hidden = tableVisible === 0;
      visibleCount += tableVisible;
    }

    for (const item of topItems) {
      const methods = [...item.querySelectorAll('.api-method[data-api-entry]')];
      const itemKindOk = activeKind === 'all' || item.dataset.kind === activeKind;
      const itemTextOk = words.every(word => item.dataset.search.includes(word));
      const selfMatches = itemKindOk && itemTextOk;
      let matchingMethods = 0;
      for (const method of methods) {
        const methodKindOk = activeKind === 'all' || activeKind === 'fn' || item.dataset.kind === activeKind;
        const methodTextOk = words.every(word => method.dataset.search.includes(word));
        const showMethod = selfMatches ? (activeKind === 'all' || activeKind === item.dataset.kind || methodTextOk) : (methodKindOk && methodTextOk && (words.length > 0 || activeKind === 'fn'));
        method.hidden = !showMethod;
        if (showMethod) matchingMethods++;
      }
      for (const group of item.querySelectorAll('.api-impl-group')) {
        const anyOpenMethod = [...group.querySelectorAll('.api-method')].some(node => !node.hidden);
        group.hidden = !anyOpenMethod;
      }
      const showItem = selfMatches || matchingMethods > 0;
      item.hidden = !showItem;
      if (showItem) visibleCount++;
    }

    for (const heading of sectionHeadings) {
      let cursor = heading.nextElementSibling;
      let hasVisible = false;
      while (cursor && cursor.tagName !== 'H2') {
        if (!cursor.hidden) hasVisible = true;
        cursor = cursor.nextElementSibling;
      }
      heading.hidden = !hasVisible;
    }
    if (emptyNote) emptyNote.hidden = visibleCount > 0;
  }

  filterInput.addEventListener('input', applyPageFilter);
  for (const pill of pills) {
    pill.addEventListener('click', () => {
      activeKind = pill.dataset.kindFilter;
      for (const other of pills) other.setAttribute('aria-pressed', String(other === pill));
      applyPageFilter();
    });
  }
}

const portalSearch = one('[data-api-global-search]');
if (portalSearch) {
  const filterInput = portalSearch.querySelector('.api-filter-input');
  const pills = [...portalSearch.querySelectorAll('[data-kind-filter]')];
  const domainPills = [...portalSearch.querySelectorAll('[data-domain-filter]')];
  const liveBox = portalSearch.querySelector('.api-live-results');
  const emptyDomainNote = portalSearch.querySelector('.api-filter-empty');
  const domainSections = all('[data-domain-section]');
  const crateCards = all('[data-crate-card]');
  const slugToDomain = new Map();
  for (const card of crateCards) {
    const href = card.querySelector('.api-crate-title')?.getAttribute('href') || '';
    const slug = href.split('/').pop()?.replace(/\.html$/, '');
    if (slug) slugToDomain.set(slug, card.dataset.domain);
  }
  const indexUrl = new URL(portalSearch.dataset.indexUrl, siteRoot);
  const apiResultLimit = 40;
  const exactApiNameWeight = 32;
  const prefixApiNameWeight = 16;
  const substringApiNameWeight = 8;
  const sigMatchWeight = 4;
  let apiRecords;
  let loadingPromise;
  let activeKind = 'all';
  let activeDomain = 'all';

  function unpackApiIndex(payload) {
    if (Array.isArray(payload)) return payload;
    if (!payload || !Array.isArray(payload.items)) return [];
    const { pkgs, kinds, items } = payload;
    return items.map(([pkgIdx, kindIdx, name, mode, eff, sig, doc, anchor]) => {
      const [slug, pkg] = pkgs[pkgIdx];
      return {
        name,
        pkg,
        slug,
        domain: slugToDomain.get(slug) || '',
        kind: kinds[kindIdx],
        mode,
        eff,
        sig,
        doc,
        url: `${slug}.html#${anchor}`,
      };
    });
  }

  async function ensureApiIndex() {
    if (apiRecords) return apiRecords;
    if (!loadingPromise) {
      loadingPromise = fetch(indexUrl)
        .then(res => res.ok ? res.json() : [])
        .then(unpackApiIndex);
    }
    apiRecords = await loadingPromise;
    return apiRecords;
  }

  function applyCrateGridFilter() {
    if (!domainSections.length) return;
    const query = filterInput.value.trim().toLowerCase();
    const words = query ? query.split(/\s+/) : [];
    let totalVisibleCards = 0;
    for (const sec of domainSections) {
      const domOk = activeDomain === 'all' || sec.dataset.domainSection === activeDomain;
      let secVisible = 0;
      for (const card of sec.querySelectorAll('[data-crate-card]')) {
        const textOk = words.every(word => card.dataset.search.includes(word));
        const show = domOk && textOk;
        card.hidden = !show;
        if (show) secVisible++;
      }
      sec.hidden = secVisible === 0;
      totalVisibleCards += secVisible;
    }
    if (emptyDomainNote) emptyDomainNote.hidden = totalVisibleCards > 0;
  }

  async function renderGlobalResults() {
    applyCrateGridFilter();
    const query = filterInput.value.trim().toLowerCase();
    if (!query && activeKind === 'all') {
      liveBox.hidden = true;
      liveBox.replaceChildren();
      return;
    }
    liveBox.hidden = false;
    if (!apiRecords) {
      liveBox.replaceChildren(element('div', 'api-result-meta', 'Loading Vesper API declaration index…'));
      await ensureApiIndex();
    }
    const words = query ? query.split(/\s+/) : [];
    const scored = [];
    for (const rec of apiRecords) {
      if (activeKind !== 'all' && rec.kind !== activeKind) continue;
      if (activeDomain !== 'all' && rec.domain && rec.domain !== activeDomain) continue;
      const lowerName = rec.name.toLowerCase();
      const shortName = lowerName.split('::').pop();
      const lowerSig = (rec.sig || '').toLowerCase();
      const lowerBlob = [lowerName, rec.pkg, rec.mod || '', rec.mode, rec.eff, lowerSig, rec.doc].join(' ').toLowerCase();
      if (!words.every(word => lowerBlob.includes(word))) continue;
      let score = 1;
      if (query) {
        if (shortName === query || lowerName === query) score += exactApiNameWeight;
        else if (shortName.startsWith(query) || lowerName.startsWith(query)) score += prefixApiNameWeight;
        else if (lowerName.includes(query)) score += substringApiNameWeight;
        if (lowerSig.includes(query)) score += sigMatchWeight;
      }
      scored.push({ rec, score });
    }
    scored.sort((a, b) => b.score - a.score || a.rec.name.localeCompare(b.rec.name));
    liveBox.replaceChildren();
    const headerText = scored.length === 0
      ? 'No matching API declarations.'
      : `Showing ${Math.min(scored.length, apiResultLimit)} of ${scored.length} matching declarations`;
    liveBox.append(element('div', 'api-result-meta', headerText));
    for (const { rec } of scored.slice(0, apiResultLimit)) {
      const row = element('a', 'api-result-row');
      row.href = new URL(rec.url, indexUrl);
      const top = element('div', 'api-result-top');
      top.append(element('span', `api-kind api-kind-${rec.kind}`, rec.kind));
      top.append(element('span', 'api-result-name', rec.name));
      if (rec.mode) top.append(element('span', `api-badge api-mode-${rec.mode}`, rec.mode));
      if (rec.eff) top.append(element('span', rec.eff === 'pure' ? 'api-badge api-pure' : 'api-badge api-eff', rec.eff === 'pure' ? 'pure' : `eff [${rec.eff}]`));
      top.append(element('span', 'api-result-pkg', rec.pkg));
      row.append(top);
      if (rec.sig) {
        const sigLine = element('div', 'api-result-sig');
        appendTokens(sigLine, rec.sig);
        row.append(sigLine);
      }
      if (rec.doc) row.append(element('div', 'api-result-doc', rec.doc));
      liveBox.append(row);
    }
  }

  filterInput.addEventListener('focus', () => { ensureApiIndex(); });
  filterInput.addEventListener('input', renderGlobalResults);
  for (const pill of pills) {
    pill.addEventListener('click', () => {
      activeKind = pill.dataset.kindFilter;
      for (const other of pills) other.setAttribute('aria-pressed', String(other === pill));
      renderGlobalResults();
    });
  }
  for (const dPill of domainPills) {
    dPill.addEventListener('click', () => {
      activeDomain = dPill.dataset.domainFilter;
      for (const other of domainPills) other.setAttribute('aria-pressed', String(other === dPill));
      renderGlobalResults();
    });
  }
}

document.addEventListener('keydown', event => {
  if (event.key === '/' && !event.ctrlKey && !event.metaKey && !event.altKey) {
    const active = document.activeElement;
    if (active && ['INPUT', 'TEXTAREA'].includes(active.tagName)) return;
    if (search.open) return;
    const apiInput = one('.api-filter-input');
    if (apiInput) {
      event.preventDefault();
      apiInput.focus();
      apiInput.select();
    }
  }
});

if (one('[data-vesper-explorers]')) mountExplorers(document, request);
