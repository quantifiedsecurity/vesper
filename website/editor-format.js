import { formatMode } from './tour-client.js';

const typingPauseMs = 600;
const maxSourceBytes = 16 * 1024; // MAX_SOURCE in packages/vesper-tour
const encoder = new TextEncoder();
const manualOnly = 'manual';
const historyEdits = new Set(['historyUndo', 'historyRedo']);
const syntaxErrorPrefix = 'Syntax';
const formatKey = 'KeyF';

// Vesper preserves the tokens and changes the whitespace between them.
// Count UTF-16 code units, like textarea.selectionStart. A selection starts
// at its first character, but a typing caret stays after the last character.
export function formattedOffset(source, formatted, offset, selectionStart = false) {
  let position = 0;
  let spaces = 0;
  for (let i = 0; i < offset; i++) {
    if (/\s/.test(source[i])) {
      spaces++;
    } else {
      while (/\s/.test(formatted[position])) position++;
      position++;
      spaces = 0;
    }
  }
  if (!spaces && !selectionStart) return position;
  let next = position;
  while (/\s/.test(formatted[next])) next++;
  return /\s/.test(source[offset]) ? Math.min(position + spaces, next) : next;
}

function applyFormat(editor, output) {
  const { value, selectionStart, selectionEnd, selectionDirection, scrollTop, scrollLeft } = editor;
  const start = formattedOffset(value, output, selectionStart, selectionStart !== selectionEnd);
  const end = formattedOffset(value, output, selectionEnd);
  const doc = editor.ownerDocument;
  // Native insertText keeps the replacement in the textarea's undo history.
  // Never send an editing command to a different field if focus has moved.
  if (doc.activeElement === editor && doc.execCommand) {
    editor.setSelectionRange(0, value.length);
    try { doc.execCommand('insertText', false, output); } catch { /* Use setRangeText below. */ }
  }
  if (editor.value !== output) editor.setRangeText(output, 0, editor.value.length);
  editor.setSelectionRange(start, end, selectionDirection);
  editor.scrollTop = scrollTop;
  editor.scrollLeft = scrollLeft;
}

// Give the reader time to start a new statement. Formatting an empty line
// between statements or just before a closing brace would remove it.
function onEmptyLine(editor) {
  const { value, selectionStart, selectionEnd } = editor;
  return selectionStart === selectionEnd &&
    /\n[ \t]*$/.test(value.slice(0, selectionStart)) &&
    /^[ \t]*(?:\n|})/.test(value.slice(selectionStart));
}

export function bindFormatting({ editor, file, automatic, format, status, request, changed }) {
  const preference = 'vesper-format:' + file;
  automatic.checked = true;
  try { automatic.checked = localStorage.getItem(preference) !== manualOnly; } catch { /* Storage blocked */ }
  let generation = 0;
  let timer;
  let composing = false;
  let applying = false;

  function cancel() {
    generation++;
    clearTimeout(timer);
    format.disabled = false;
    status.textContent = '';
  }

  async function submit(manual) {
    cancel();
    const source = editor.value;
    if (composing || !source.trim()) {
      if (manual) status.textContent = 'Enter some code first.';
      return;
    }
    if (!manual && onEmptyLine(editor)) return;
    if (source.length > maxSourceBytes || encoder.encode(source).length > maxSourceBytes) {
      if (manual) status.textContent = 'Code exceeds the 16 KiB limit.';
      return;
    }
    const submitted = generation;
    const stale = () => generation !== submitted || source !== editor.value;
    if (manual) {
      format.disabled = true;
      status.textContent = 'Formatting…';
    }
    const result = await request(source, formatMode, stale);
    if (stale() || !result) return;
    format.disabled = false;
    const { ok, output } = result;
    // An unfinished expression is normal while typing. Show feedback only
    // when the reader explicitly asks for formatting.
    if (!ok || typeof output !== 'string') {
      if (manual) status.textContent = typeof output === 'string' && output.startsWith(syntaxErrorPrefix)
        ? 'Check the syntax and try again.'
        : 'Could not format this code.';
      return;
    }
    if (output === source) {
      if (manual) status.textContent = 'Already formatted';
      return;
    }
    if (encoder.encode(output).length > maxSourceBytes) {
      if (manual) status.textContent = 'Formatted code would exceed 16 KiB.';
      return;
    }
    applying = true;
    try {
      applyFormat(editor, output);
    } finally {
      applying = false;
    }
    changed();
    if (manual) status.textContent = 'Formatted';
  }

  function schedule() {
    cancel();
    if (automatic.checked && !composing) timer = setTimeout(() => submit(false), typingPauseMs);
  }
  editor.oninput = event => {
    if (applying) return;
    changed();
    if (event.isComposing || historyEdits.has(event.inputType)) cancel();
    else schedule();
  };
  editor.oncompositionstart = () => { composing = true; cancel(); };
  editor.oncompositionend = () => { composing = false; schedule(); };
  automatic.onchange = () => {
    try {
      if (automatic.checked) localStorage.removeItem(preference);
      else localStorage.setItem(preference, manualOnly);
    } catch { /* The toggle still works without storage. */ }
    schedule();
  };
  format.onclick = () => {
    editor.focus({ preventScroll: true });
    return submit(true);
  };
  editor.addEventListener('keydown', event => {
    if (event.altKey && event.shiftKey && event.code === formatKey && !event.isComposing) {
      event.preventDefault();
      format.click();
    }
  });
  return cancel;
}
