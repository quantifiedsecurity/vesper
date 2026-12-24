
const NO_SPACE_BEFORE = new Set([',', ';', ')', ']', ':', '::', '.', '?']);
const NO_SPACE_AFTER = new Set(['(', '[', '::', '.', '!']);

export function formatSugarTokens(toks) {
  let out = "";
  for (let i = 0; i < toks.length; i++) {
    const t = toks[i];
    const prev = toks[i - 1];
    const val = t.kind === "str" ? JSON.stringify(t.value)
      : t.kind === "bstr" ? "b" + JSON.stringify(t.value)
      : t.kind === "char" ? "'" + String.fromCodePoint(t.value) + "'"
      : t.value;
    if (i > 0) {
      const noGap = NO_SPACE_BEFORE.has(t.value) || NO_SPACE_AFTER.has(prev.value)
        || (prev.kind === "ident" && (t.value === "(" || t.value === "["));
      if (!noGap) out += " ";
    }
    out += val;
  }
  return out.trim();
}

function formatExpandedProgram(tokens, sites) {
  const lines = [];
  let cur = "";
  let indent = 0;
  let lineNo = 1;
  const siteLines = new Map();

  const flush = () => {
    lines.push(cur.trimEnd());
    cur = "";
    lineNo++;
  };
  const ensureIndent = () => {
    if (!cur) cur = "    ".repeat(Math.max(0, indent));
  };

  for (let i = 0; i < tokens.length; i++) {
    const t = tokens[i];
    const prev = tokens[i - 1];
    const next = tokens[i + 1];
    const val = t.kind === "str" ? JSON.stringify(t.value)
      : t.kind === "bstr" ? "b" + JSON.stringify(t.value)
      : t.kind === "char" ? "'" + String.fromCodePoint(t.value) + "'"
      : t.value;

    if (t.value === "}") {
      if (cur.trim()) flush();
      indent = Math.max(0, indent - 1);
      ensureIndent();
      t.expLine = lineNo;
      cur += "}";
      if (t.expansionId) {
        const sl = siteLines.get(t.expansionId) || { min: lineNo, max: lineNo };
        sl.min = Math.min(sl.min, lineNo); sl.max = Math.max(sl.max, lineNo);
        siteLines.set(t.expansionId, sl);
      }
      const nextVal = next?.value;
      if (nextVal && [";", ",", ")", "]", "else", "with"].includes(nextVal)) {
        if (nextVal === "else" || nextVal === "with") cur += " ";
      } else if (i < tokens.length - 1) {
        flush();
      }
      continue;
    }

    ensureIndent();
    if (cur.trim()) {
      const noGap = NO_SPACE_BEFORE.has(t.value) || NO_SPACE_AFTER.has(prev?.value)
        || (prev?.kind === "ident" && (t.value === "(" || t.value === "["));
      if (!noGap && !cur.endsWith(" ")) cur += " ";
    }

    t.expLine = lineNo;
    if (t.expansionId) {
      const sl = siteLines.get(t.expansionId) || { min: lineNo, max: lineNo };
      sl.min = Math.min(sl.min, lineNo); sl.max = Math.max(sl.max, lineNo);
      siteLines.set(t.expansionId, sl);
    }

    cur += val;

    if (t.value === "{") {
      if (next?.value === "}") {
        // empty block {}
      } else {
        indent++;
        flush();
      }
    } else if (t.value === ";") {
      if (i < tokens.length - 1 && next?.value !== "}") flush();
    }
  }
  if (cur.trim()) lines.push(cur.trimEnd());

  for (const s of sites) {
    const sl = siteLines.get(s.id);
    if (sl) {
      s.expStartLine = sl.min;
      s.expEndLine = sl.max;
      s.expandedText = lines.slice(sl.min - 1, sl.max).join("\n");
    }
  }
  return lines.join("\n");
}

// Hygienic token-tree `sugar` macro expander for Vesper debugger.
// Preserves original source line numbers across macro expansions.

function isClose(tok, ch) {
  return tok && tok.kind === 'punct' && tok.value === ch;
}
function isOpen(tok) {
  return tok && tok.kind === 'punct' && (tok.value === '(' || tok.value === '[' || tok.value === '{');
}
function matchingClose(ch) {
  return ch === '(' ? ')' : ch === '[' ? ']' : '}';
}

function skipBalanced(tokens, idx) {
  const open = tokens[idx].value;
  const close = matchingClose(open);
  let depth = 1;
  let i = idx + 1;
  while (i < tokens.length && depth > 0) {
    if (tokens[i].kind === 'punct') {
      if (tokens[i].value === open) depth++;
      else if (tokens[i].value === close) depth--;
    }
    i++;
  }
  return i;
}

function parsePatternNodes(tokens, start, end) {
  const nodes = [];
  let i = start;
  while (i < end) {
    const t = tokens[i];
    if (t.kind === 'meta') {
      let frag = 'expr';
      if (tokens[i + 1]?.value === ':' && tokens[i + 2]) {
        frag = tokens[i + 2].value;
        i += 3;
      } else {
        i++;
      }
      nodes.push({ type: 'var', name: t.value, frag });
      continue;
    }
    if (t.kind === 'meta_rest') {
      let frag = 'stmts';
      if (tokens[i + 1]?.value === ':' && tokens[i + 2]) {
        frag = tokens[i + 2].value;
        i += 3;
      } else {
        i++;
      }
      nodes.push({ type: 'rest', name: t.value, frag });
      continue;
    }
    if (t.kind === 'punct' && t.value === '$' && tokens[i + 1]?.value === '(') {
      const closeIdx = skipBalanced(tokens, i + 1) - 1;
      const inner = parsePatternNodes(tokens, i + 2, closeIdx);
      let j = closeIdx + 1;
      let sep = null;
      let repOp = '*';
      if (tokens[j]?.value === '?' && !(tokens[j + 1]?.value === '*' || tokens[j + 1]?.value === '+')) {
        repOp = '?';
        j++;
      } else {
        if (tokens[j] && !(tokens[j].value === '*' || tokens[j].value === '+')) {
          sep = tokens[j];
          j++;
        }
        repOp = tokens[j]?.value || '*';
        j++;
      }
      nodes.push({ type: 'rep', inner, sep, repOp });
      i = j;
      continue;
    }
    if (isOpen(t)) {
      const closeIdx = skipBalanced(tokens, i) - 1;
      nodes.push({ type: 'group', open: t.value, close: matchingClose(t.value), inner: parsePatternNodes(tokens, i + 1, closeIdx) });
      i = closeIdx + 1;
      continue;
    }
    nodes.push({ type: 'lit', value: t.value, kind: t.kind });
    i++;
  }
  return nodes;
}

function parseTemplateNodes(tokens, start, end) {
  const nodes = [];
  let i = start;
  while (i < end) {
    const t = tokens[i];
    if (t.kind === 'meta' || t.kind === 'meta_rest') {
      nodes.push({ type: 'var', name: t.value });
      i++;
      continue;
    }
    if (t.kind === 'punct' && t.value === '$' && tokens[i + 1]?.value === '(') {
      const closeIdx = skipBalanced(tokens, i + 1) - 1;
      const inner = parseTemplateNodes(tokens, i + 2, closeIdx);
      let j = closeIdx + 1;
      let sep = null;
      if (tokens[j] && !(tokens[j].value === '*' || tokens[j].value === '+')) {
        sep = tokens[j];
        j++;
      }
      const repOp = tokens[j]?.value || '*';
      j++;
      nodes.push({ type: 'rep', inner, sep, repOp });
      i = j;
      continue;
    }
    if (isOpen(t)) {
      const closeIdx = skipBalanced(tokens, i) - 1;
      nodes.push({ type: 'group', open: t, close: tokens[closeIdx], inner: parseTemplateNodes(tokens, i + 1, closeIdx) });
      i = closeIdx + 1;
      continue;
    }
    nodes.push({ type: 'tok', tok: t });
    i++;
  }
  return nodes;
}

function grabFragment(frag, tokens, pos, limit, nextPatNode) {
  if (pos >= limit) return null;
  if (frag === 'ident') {
    const t = tokens[pos];
    if (t.kind === 'ident' || t.kind === 'kw') return { end: pos + 1, slice: [t] };
    return null;
  }
  if (frag === 'block') {
    if (tokens[pos]?.value === '{') {
      const end = skipBalanced(tokens, pos);
      return end <= limit ? { end, slice: tokens.slice(pos, end) } : null;
    }
    return null;
  }
  if (frag === 'place') {
    let i = pos;
    if (tokens[i]?.kind !== 'ident' && tokens[i]?.kind !== 'kw') return null;
    i++;
    while (i < limit) {
      if (tokens[i]?.value === '.' && tokens[i + 1]) { i += 2; continue; }
      if (tokens[i]?.value === '[') { i = skipBalanced(tokens, i); continue; }
      break;
    }
    return { end: i, slice: tokens.slice(pos, i) };
  }
  if (frag === 'pat') {
    let i = pos;
    while (i < limit) {
      const t = tokens[i];
      if (t.value === '=>' || (nextPatNode?.type === 'lit' && t.value === nextPatNode.value)) break;
      if (isOpen(t)) { i = skipBalanced(tokens, i); continue; }
      i++;
    }
    return i > pos ? { end: i, slice: tokens.slice(pos, i) } : null;
  }
  // expr or expr_syntax: consume balanced tokens until stop boundary
  let i = pos;
  while (i < limit) {
    const t = tokens[i];
    if (t.value === ',' || t.value === ';' || t.value === '=>') break;
    if (nextPatNode?.type === 'lit' && t.value === nextPatNode.value) break;
    if ((nextPatNode?.type === 'group' && nextPatNode.open === '{' || nextPatNode?.frag === 'block') && t.value === '{') {
      const prev = tokens[i - 1];
      const isStructName = prev && prev.kind === 'ident' && /^[A-Z]/.test(prev.value);
      if (!isStructName) break;
    }
    if (isOpen(t)) { i = skipBalanced(tokens, i); continue; }
    i++;
  }
  return i > pos ? { end: i, slice: tokens.slice(pos, i) } : null;
}

function matchNodes(patNodes, tokens, start, limit) {
  const env = { vars: new Map(), frags: new Map(), reps: [] };
  let pos = start;
  for (let k = 0; k < patNodes.length; k++) {
    const node = patNodes[k];
    const next = patNodes[k + 1];
    if (node.type === 'lit') {
      if (pos >= limit || tokens[pos].value !== node.value) return null;
      pos++;
    } else if (node.type === 'group') {
      if (pos >= limit || tokens[pos].value !== node.open) return null;
      const closeIdx = skipBalanced(tokens, pos) - 1;
      if (closeIdx >= limit || !isClose(tokens[closeIdx], node.close)) return null;
      const sub = matchNodes(node.inner, tokens, pos + 1, closeIdx);
      if (!sub) return null;
      for (const [vn, vs] of sub.vars) env.vars.set(vn, vs);
      for (const [vn, vf] of sub.frags) env.frags.set(vn, vf);
      env.reps.push(...sub.reps);
      pos = closeIdx + 1;
    } else if (node.type === 'var') {
      const grabbed = grabFragment(node.frag, tokens, pos, limit, next);
      if (!grabbed) return null;
      env.vars.set(node.name, grabbed.slice);
      env.frags.set(node.name, node.frag);
      pos = grabbed.end;
    } else if (node.type === 'rest') {
      env.vars.set(node.name, tokens.slice(pos, limit));
      env.frags.set(node.name, node.frag);
      pos = limit;
    } else if (node.type === 'rep') {
      if (node.repOp === '?') {
        const iter = matchPrefix(node.inner, tokens, pos, limit, null);
        if (iter) pos = iter.end;
      } else {
        const items = [];
        while (pos < limit) {
          if (next?.type === 'lit' && tokens[pos]?.value === next.value) break;
          // Find extent for one iteration
          const iter = matchPrefix(node.inner, tokens, pos, limit, node.sep);
          if (!iter) break;
          items.push(iter.env);
          pos = iter.end;
          if (node.sep) {
            if (pos < limit && tokens[pos].value === node.sep.value) {
              const hasMore = matchPrefix(node.inner, tokens, pos + 1, limit, node.sep);
              if (hasMore) pos++;
              else break;
            } else {
              break;
            }
          }
        }
        if (node.repOp === '+' && items.length === 0) return null;
        env.reps.push(items);
      }
    }
  }
  return pos === limit ? env : null;
}

function matchPrefix(patNodes, tokens, start, limit, sep) {
  const env = { vars: new Map(), frags: new Map(), reps: [] };
  let pos = start;
  for (let k = 0; k < patNodes.length; k++) {
    const node = patNodes[k];
    const next = patNodes[k + 1] || (sep ? { type: 'lit', value: sep.value } : null);
    if (node.type === 'lit') {
      if (pos >= limit || tokens[pos].value !== node.value) return null;
      pos++;
    } else if (node.type === 'group') {
      if (pos >= limit || tokens[pos].value !== node.open) return null;
      const closeIdx = skipBalanced(tokens, pos) - 1;
      const sub = matchNodes(node.inner, tokens, pos + 1, closeIdx);
      if (!sub) return null;
      for (const [vn, vs] of sub.vars) env.vars.set(vn, vs);
      for (const [vn, vf] of sub.frags) env.frags.set(vn, vf);
      pos = closeIdx + 1;
    } else if (node.type === 'var') {
      const grabbed = grabFragment(node.frag, tokens, pos, limit, next);
      if (!grabbed) return null;
      env.vars.set(node.name, grabbed.slice);
      env.frags.set(node.name, node.frag);
      pos = grabbed.end;
    }
  }
  return { env, end: pos };
}

function collectTemplateLocalBindings(tplNodes, out = new Set()) {
  for (let i = 0; i < tplNodes.length; i++) {
    const n = tplNodes[i];
    if (n.type === 'tok' && n.tok.value === 'let') {
      let j = i + 1;
      if (tplNodes[j]?.type === 'tok' && tplNodes[j].tok.value === 'mut') j++;
      if (tplNodes[j]?.type === 'tok' && tplNodes[j].tok.kind === 'ident' && /^[a-z_]/.test(tplNodes[j].tok.value)) {
        out.add(tplNodes[j].tok.value);
      }
    } else if (n.type === 'group' || n.type === 'rep') {
      collectTemplateLocalBindings(n.inner, out);
    }
  }
  return out;
}

function renderTemplate(tplNodes, env, hygieneMap, line, repCursor = { idx: 0 }) {
  const out = [];
  for (const n of tplNodes) {
    if (n.type === 'tok') {
      const renamed = n.tok.kind === 'ident' && hygieneMap.get(n.tok.value);
      out.push({ ...n.tok, value: renamed || n.tok.value, line });
    } else if (n.type === 'var') {
      const val = env.vars.get(n.name);
      if (val) out.push(...val.map(vt => ({ ...vt, __fromUserVar: vt.__fromUserVar ?? !vt.expansionId })));
    } else if (n.type === 'group') {
      out.push({ ...n.open, line });
      out.push(...renderTemplate(n.inner, env, hygieneMap, line, repCursor));
      out.push({ ...n.close, line });
    } else if (n.type === 'rep') {
      const items = env.reps[repCursor.idx++] || [];
      items.forEach((itemEnv, idx) => {
        if (idx > 0 && n.sep) out.push({ ...n.sep, line });
        const merged = {
          vars: new Map([...env.vars, ...itemEnv.vars]),
          frags: new Map([...env.frags, ...itemEnv.frags]),
          reps: itemEnv.reps || [],
        };
        out.push(...renderTemplate(n.inner, merged, hygieneMap, line, { idx: 0 }));
      });
    }
  }
  return out;
}

function instantiateRule(rule, env, line, gensym, sites = null, surfaceSlice = []) {
  const locals = collectTemplateLocalBindings(rule.tpl);
  const hygieneMap = new Map();
  const id = ++gensym.count;
  for (const loc of locals) hygieneMap.set(loc, `__hyg_${loc}_${id}`);

  // Eagerly evaluate top-level `:expr` metavariables once (preserving hygiene & side-effect order)
  const eagerHoists = [];
  const substVars = new Map(env.vars);
  if (rule.kind !== 'stmt') {
    for (const [vName, frag] of env.frags) {
      if (frag === 'expr') {
        const tmp = `__arg_${vName}_${id}`;
        eagerHoists.push({ varName: vName, tmp, exprTokens: env.vars.get(vName) });
        substVars.set(vName, [{ kind: 'ident', value: tmp, line }]);
      }
    }
  }
  let siteId = null;
  if (sites) {
    siteId = sites.length + 1;
    sites.push({
      id: siteId,
      sugarName: rule.name,
      kind: rule.kind,
      infixOp: rule.infixOp || null,
      ruleLine: rule.line,
      callLine: line,
      surfaceText: formatSugarTokens(surfaceSlice),
      captures: [...env.vars.entries()].map(([name, toks]) => ({
        name: "$" + name,
        frag: env.frags.get(name) || "expr",
        code: formatSugarTokens(toks),
      })),
      repCount: (env.reps || []).reduce((acc, r) => acc + r.length, 0),
      hygiene: [
        ...[...hygieneMap.entries()].map(([orig, renamed]) => ({ kind: "local", orig, renamed })),
        ...eagerHoists.map(h => ({ kind: "arg_hoist", orig: "$" + h.varName, renamed: h.tmp, code: formatSugarTokens(h.exprTokens) })),
      ],
      expandedText: "",
      expStartLine: 0,
      expEndLine: 0,
    });
  }
  const stamp = tok => {
    if (tok.__fromUserVar) {
      const copy = { ...tok };
      delete copy.__fromUserVar;
      return copy;
    }
    if (tok.expansionId || !siteId) return tok;
    return { ...tok, expansionId: siteId, sugarName: rule.name, sugarCallLine: line };
  };
  const body = renderTemplate(rule.tpl, { ...env, vars: substVars }, hygieneMap, line).map(stamp);
  if (!eagerHoists.length) return body;

  const wrapped = [stamp({ kind: "punct", value: "{", line })];
  for (const h of eagerHoists) {
    wrapped.push(
      stamp({ kind: "kw", value: "let", line }),
      stamp({ kind: "ident", value: h.tmp, line }),
      stamp({ kind: "punct", value: "=", line }),
      ...h.exprTokens.map(et => ({ ...et })),
      stamp({ kind: "punct", value: ";", line }),
    );
  }
  wrapped.push(...body, stamp({ kind: "punct", value: "}", line }));
  return wrapped;
}

export function extractAndExpandSugar(rawTokens) {
  const rules = [];
  const kept = [];
  const sugarDecls = [];
  let i = 0;

  while (i < rawTokens.length) {
    if (rawTokens[i].kind === 'kw' && rawTokens[i].value === 'sugar') {
      const declLine = rawTokens[i].line;
      const name = rawTokens[i + 1]?.value || 'macro';
      let j = i + 2;
      if (rawTokens[j]?.value === ':') j++;
      const kind = rawTokens[j]?.value || 'call';
      j++;
      let infixOp = null;
      if (kind === 'infix' && rawTokens[j]?.value === '(') {
        infixOp = rawTokens[j + 1]?.value || '|>';
        j = skipBalanced(rawTokens, j);
      }
      while (j < rawTokens.length && rawTokens[j].value !== '{') j++;
      const bodyEnd = skipBalanced(rawTokens, j);
      sugarDecls.push({ name, kind, infixOp, line: declLine });

      let k = j + 1;
      while (k < bodyEnd - 1) {
        if (rawTokens[k].value === 'rule' && rawTokens[k + 1]?.value === '(') {
          const patClose = skipBalanced(rawTokens, k + 1) - 1;
          let arrow = patClose + 1;
          if (rawTokens[arrow]?.value === '=>') arrow++;
          if (rawTokens[arrow]?.value === '{') {
            const tplClose = skipBalanced(rawTokens, arrow) - 1;
            const pat = parsePatternNodes(rawTokens, k + 2, patClose);
            const tpl = parseTemplateNodes(rawTokens, arrow + 1, tplClose);
            rules.push({ name, kind, infixOp, pat, tpl, line: rawTokens[k].line });
            k = tplClose + 1;
            continue;
          }
        }
        k++;
      }
      i = bodyEnd;
      continue;
    }
    kept.push(rawTokens[i++]);
  }

  if (!rules.length) return { tokens: kept, sugarDecls, expandedSource: null, expansionSites: [] };
  const gensym = { count: 0 };
  const expansionSites = [];
  const expanded = expandTokenList(kept, rules, gensym, 0, expansionSites);
  const expandedSource = formatExpandedProgram(expanded, expansionSites);
  return { tokens: expanded, sugarDecls, expandedSource, expansionSites };
}

function findExprLeftStart(out) {
  let i = out.length - 1;
  while (i >= 0) {
    const t = out[i];
    if (t.value === ')' || t.value === ']' || t.value === '}') {
      const close = t.value;
      const open = close === ')' ? '(' : close === ']' ? '[' : '{';
      let d = 1;
      i--;
      while (i >= 0 && d > 0) {
        if (out[i].value === close) d++;
        else if (out[i].value === open) d--;
        i--;
      }
      if (close === '}' && out[i]?.kind === 'ident') { i--; continue; }
      if ((close === ')' || close === ']') && (out[i]?.kind === 'ident' || out[i]?.value === '!' || out[i]?.value === '.')) continue;
      continue;
    }
    if ([';', '=', ',', '(', '[', '{', '=>', 'return'].includes(t.value) || (t.kind === 'kw' && ['let', 'return', 'if', 'match', 'while'].includes(t.value))) {
      return i + 1;
    }
    i--;
  }
  return 0;
}

function findInfixRhsEnd(tokens, start, infixOp) {
  let i = start;
  while (i < tokens.length) {
    const t = tokens[i];
    if ([';', ',', ')', ']', '}'].includes(t.value) || t.value === infixOp) break;
    if (isOpen(t)) { i = skipBalanced(tokens, i); continue; }
    i++;
  }
  return i;
}

function expandTokenList(tokens, rules, gensym, depth, sites = []) {
  if (depth > 16) return tokens;
  const out = [];
  let i = 0;

  while (i < tokens.length) {
    const t = tokens[i];

    // 1. Inside `{ ... }`, recursively expand block contents so `$..rest:stmts` sees block boundary
    if (isOpen(t)) {
      const closeIdx = skipBalanced(tokens, i) - 1;
      const inner = expandTokenList(tokens.slice(i + 1, closeIdx), rules, gensym, depth + 1, sites);
      out.push(t, ...inner, tokens[closeIdx]);
      i = closeIdx + 1;
      continue;
    }

    // 2. `call`: `name!(...)`
    if (t.kind === 'ident' && tokens[i + 1]?.value === '!' && tokens[i + 2]?.value === '(') {
      const end = skipBalanced(tokens, i + 2);
      let matchedCall = false;
      for (const callRule of rules.filter(r => r.kind === 'call' && r.name === t.value)) {
        const env = matchNodes(callRule.pat, tokens, i, end);
        if (env) {
          const inst = instantiateRule(callRule, env, t.line, gensym, sites, tokens.slice(i, end));
          out.push(...expandTokenList(inst, rules, gensym, depth + 1, sites));
          i = end;
          matchedCall = true;
          break;
        }
      }
      if (matchedCall) continue;
    }

    // 3. `tag`: `name{ ... }`
    if (t.kind === 'ident' && tokens[i + 1]?.value === '{') {
      const end = skipBalanced(tokens, i + 1);
      let matchedTag = false;
      for (const tagRule of rules.filter(r => r.kind === 'tag' && r.name === t.value)) {
        const env = matchNodes(tagRule.pat, tokens, i, end);
        if (env) {
          const inst = instantiateRule(tagRule, env, t.line, gensym, sites, tokens.slice(i, end));
          out.push(...expandTokenList(inst, rules, gensym, depth + 1, sites));
          i = end;
          matchedTag = true;
          break;
        }
      }
      if (matchedTag) continue;
    }

    // 4. `stmt` or `expr` prefix keyword rule (`rule.pat[0]` literal matches `t.value`)
    const prefixRules = rules.filter(r => (r.kind === 'stmt' || r.kind === 'expr') && r.pat[0]?.type === 'lit' && r.pat[0].value === t.value);
    let matchedPrefix = false;
    for (const pr of prefixRules) {
      const hasRest = pr.pat.some(n => n.type === 'rest');
      let end = tokens.length;
      if (!hasRest) {
        // Scan forward to end of this stmt/expr (`;` or trailing `{...}`)
        let scan = i + 1;
        const endsSemi = pr.pat[pr.pat.length - 1]?.type === 'lit' && pr.pat[pr.pat.length - 1].value === ';';
        while (scan < tokens.length) {
          if (isOpen(tokens[scan])) {
            scan = skipBalanced(tokens, scan);
            if (!endsSemi && (pr.pat[pr.pat.length - 1]?.type === 'group' || pr.pat[pr.pat.length - 1]?.frag === 'block')) {
              end = scan;
              break;
            }
            continue;
          }
          if (tokens[scan].value === ';') {
            end = endsSemi ? scan + 1 : scan;
            break;
          }
          scan++;
        }
      }
      const env = matchNodes(pr.pat, tokens, i, end);
      if (env) {
        const inst = instantiateRule(pr, env, t.line, gensym, sites, tokens.slice(i, hasRest ? Math.min(end, i + 12) : end));
        out.push(...expandTokenList(inst, rules, gensym, depth + 1, sites));
        i = end;
        matchedPrefix = true;
        break;
      }
    }
    if (matchedPrefix) continue;

    // 5. `infix`: `<lhs> OP <rhs>`
    const infixRule = rules.find(r => r.kind === 'infix' && r.infixOp === t.value);
    if (infixRule && out.length > 0) {
      const lhsStart = findExprLeftStart(out);
      const lhsTokens = out.splice(lhsStart);
      const rhsEnd = findInfixRhsEnd(tokens, i + 1, infixRule.infixOp);
      const combined = [...lhsTokens, t, ...tokens.slice(i + 1, rhsEnd)];
      const env = matchNodes(infixRule.pat, combined, 0, combined.length);
      if (env) {
        const inst = instantiateRule(infixRule, env, t.line, gensym, sites, combined);
        out.push(...expandTokenList(inst, rules, gensym, depth + 1, sites));
        i = rhsEnd;
        continue;
      }
      out.push(...lhsTokens);
    }

    out.push(t);
    i++;
  }
  return out;
}
