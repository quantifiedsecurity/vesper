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
  issue: 'M22 12a10 10 0 1 1-20 0 10 10 0 0 1 20 0ZM12 12h.01',
  left: 'M20 12H4m7 7-7-7 7-7',
  right: 'M4 12h16m-7-7 7 7-7 7',
  code: 'm7 7-5 5 5 5m10-10 5 5-5 5m-4-13-4 16',
  play: 'M5 3v18l15-9Z',
  copy: 'M10 9h9q2 0 2 2v8q0 2-2 2h-9q-2 0-2-2v-8q0-2 2-2ZM4 15q-2 0-2-2V5q0-2 2-2h9q2 0 2 2',
  check: 'm4 12 5 5L20 6',
  reset: 'M3 4v6h6M4 10a8 8 0 1 1 1 7',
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
const siteRoot = new URL('.', document.currentScript.src);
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
function toggleMenu(open) {
  topics.classList.toggle('open', open);
  menu.setAttribute('aria-expanded', open);
  menu.setAttribute('aria-label', open ? 'Close navigation' : 'Open navigation');
  menu.replaceChildren(icon(open ? 'close' : 'menu'));
  one('main').inert = one('.rail').inert = open;
}
menu.onclick = () => toggleMenu(!topics.classList.contains('open'));
mobile.onchange = () => toggleMenu(false);
document.addEventListener('click', event => {
  const path = event.composedPath();
  if (topics.classList.contains('open') && !path.includes(topics) && !path.includes(menu)) toggleMenu(false);
});

const headings = [one('#main'), ...all('article h2[id]:not(#overview)')];
const outline = headings.map((heading, index) => {
  const label = index ? heading.textContent.split('. ')[0] : 'Overview';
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
  for (const [i, link] of outline.entries()) {
    if (i === position) link.setAttribute('aria-current', 'location');
    else link.removeAttribute('aria-current');
  }
}
window.addEventListener('scroll', updateOutline, { passive: true });
window.addEventListener('hashchange', updateOutline);
window.addEventListener('resize', updateOutline);
updateOutline();
const active = topics.querySelector('[aria-current]');
if (active && active.offsetTop + active.offsetHeight > topics.clientHeight) {
  topics.scrollTop = active.offsetTop - topics.clientHeight / 2;
}

const search = one('#search');
const input = search.querySelector('input');
const matches = search.querySelector('.matches');
let index;
const resultLimit = 12;
const titleMatchWeight = 4;
const prefixMatchWeight = 8;
function showMatches() {
  const query = input.value.trim().toLowerCase();
  const words = query.split(/\s+/);
  const found = index.map(item => {
    const title = item.title.toLowerCase();
    const text = (item.section + ' ' + item.text).toLowerCase();
    const score = words.reduce((sum, word) => sum + (title.includes(word) ? titleMatchWeight :
      text.includes(word) ? 1 : -Infinity), title.startsWith(query) ? prefixMatchWeight : 0);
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

const tokenPattern = /(?<comment>\/\/.*)|(?<string>"[^"]*")|(?<keyword>\b(?:pub|fn|let|mut|if|else|match|for|while|in|inout|out|sink|return|impl|struct|enum|use|eff|effect|handle|with|linear|affine|copy|true|false|test)\b)|(?<type>\b(?:[ui]\d+|bool|[A-Z]\w*)\b)|(?<function>\b\w+(?=\())|(?<number>\b\d+\b)/g;
function highlight(code, source) {
  code.replaceChildren();
  source.split('\n').forEach((text, index) => {
    const line = element('span', 'line');
    line.dataset.number = index + 1;
    let cursor = 0;
    for (const token of text.matchAll(tokenPattern)) {
      const kind = Object.keys(token.groups).find(key => token.groups[key]);
      line.append(text.slice(cursor, token.index), element('span', kind, token[0]));
      cursor = token.index + token[0].length;
    }
    line.append(text.slice(cursor));
    code.append(line);
  });
}

const workerTimeout = 30000;
const feedbackDuration = 1800;
function wireExample(pre) {
  const { file, output: expected } = pre.dataset;
  const original = pre.textContent;
  const block = element('div', file ? 'example' : 'example terminal');
  pre.replaceWith(block);
  const controls = file ? element('div', 'example-bar') : block;
  if (file) {
    const label = element('span', 'filename', file);
    label.prepend(icon('code'));
    controls.append(label);
    block.append(controls);
    if (file.endsWith('.ves')) highlight(pre.querySelector('code'), original);
  }
  const editable = pre.hasAttribute('data-editable');
  const editor = element('textarea', 'editor');
  const source = () => editable ? editor.value : original;
  const result = element('output');
  result.hidden = true;
  if (editable) {
    editor.spellcheck = false;
    editor.setAttribute('aria-label', 'Vesper source code');
    editor.value = original;
    editor.oninput = () => { result.hidden = true; };
    const reset = button('reset', 'Reset example');
    reset.onclick = () => { editor.value = original; result.hidden = true; editor.focus(); };
    controls.append(reset);
  }
  block.append(editable ? editor : pre, result);
  if (expected !== undefined) {
    const run = button('play', 'Run ' + file, 'Run');
    run.className = 'run';
    controls.append(run);
    run.onclick = () => {
      const worker = new Worker(new URL('tour-worker.js', siteRoot), { type: 'module' });
      const code = source();
      result.hidden = false;
      result.classList.remove('error');
      result.textContent = 'Running…';
      run.disabled = true;
      const finish = (ok, message) => {
        clearTimeout(timer);
        worker.terminate();
        result.hidden = source() !== code;
        result.classList.toggle('error', !ok);
        result.textContent = message;
        run.disabled = false;
      };
      const timer = setTimeout(() => finish(false, 'Execution timed out. Try a smaller program.'), workerTimeout);
      worker.onerror = () => finish(false, 'Could not load the compiler. Try running the file locally.');
      worker.onmessage = ({ data }) => finish(data.ok, data.output);
      worker.postMessage({ source: code, mode: 'run' });
    };
  }
  const copy = button('copy', 'Copy code');
  controls.append(copy);
  copy.onclick = async () => {
    const status = one('#copy-status');
    try {
      await navigator.clipboard.writeText(source());
      copy.replaceChildren(icon('check'));
      copy.classList.add('copied');
      status.textContent = 'Code copied';
    } catch {
      if (editable) editor.select();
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
for (const pre of all('article:not(.spec) > pre')) wireExample(pre);
