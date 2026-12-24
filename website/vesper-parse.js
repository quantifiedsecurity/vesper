// Vesper lexer, hygienic `sugar` token-tree expander, and AST parser for the
// interactive website debugger and memory inspector.
import { extractAndExpandSugar } from './vesper-sugar.js';

const MULTI_OPS = [
  '+%=', '-%=', '*%=', '+|=', '-|=', '*|=', '<<%', '<<=', '>>=', '..=', '$..',
  '@==', '@<=', '@>=', '+=', '-=', '*=', '/=', '%=', '&=', '|=', '^=',
  '==', '!=', '<=', '>=', '&&', '||', '<<', '>>', '+%', '-%', '*%',
  '+|', '-|', '*|', '->', '=>', '~>', ':>', '::', '..', '??', '|>', '.+',
];

const KEYWORDS = new Set([
  'fn', 'let', 'mut', 'in', 'inout', 'out', 'sink', 'if', 'else', 'match',
  'while', 'for', 'loop', 'break', 'continue', 'return', 'struct', 'enum',
  'trait', 'impl', 'model', 'use', 'with', 'pub', 'const', 'type', 'effect',
  'handle', 'state', 'region', 'quotient', 'repr', 'modulo', 'sugar', 'rule',
  'copy', 'affine', 'linear', 'pinned', 'ghost', 'lazy', 'uninit', 'true',
  'false', 'as', 'eff', 'where', 'gen', 'yield', 'defer', 'dyn', 'emits',
]);

export function tokenize(source) {
  const tokens = [];
  const verifyNotes = [];
  let i = 0;
  let line = 1;
  const n = source.length;

  while (i < n) {
    const c = source[i];
    if (c === '\n') { line++; i++; continue; }
    if (c === ' ' || c === '\r' || c === '\t') { i++; continue; }

    // Line comments (capture `@verify` annotations for the inspector)
    if (c === '/' && source[i + 1] === '/') {
      const start = i + 2;
      while (i < n && source[i] !== '\n') i++;
      const comment = source.slice(start, i).trim();
      if (comment.startsWith('@verify')) verifyNotes.push({ line, text: comment });
      continue;
    }
    if (c === '/' && source[i + 1] === '*') {
      i += 2;
      while (i < n && !(source[i] === '*' && source[i + 1] === '/')) {
        if (source[i] === '\n') line++;
        i++;
      }
      i += 2;
      continue;
    }

    // Backtick operator literal inside `sugar ... infix(`|>`, ...)`
    if (c === '`') {
      const start = ++i;
      while (i < n && source[i] !== '`') i++;
      const val = source.slice(start, i);
      i++;
      tokens.push({ kind: 'backtick', value: val, line });
      continue;
    }

    // Byte string b"..." or byte char b'...'
    if (c === 'b' && (source[i + 1] === '"' || source[i + 1] === "'")) {
      const quote = source[i + 1];
      i += 2;
      let val = '';
      while (i < n && source[i] !== quote) {
        if (source[i] === '\\') {
          i++;
          const esc = source[i++];
          val += esc === 'n' ? '\n' : esc === 'r' ? '\r' : esc === 't' ? '\t' : esc === '0' ? '\0' : esc;
        } else {
          if (source[i] === '\n') line++;
          val += source[i++];
        }
      }
      i++;
      if (quote === "'") {
        tokens.push({ kind: 'int', value: BigInt(val.codePointAt(0) || 0), intType: 'u8', raw: `b'${val}'`, line });
      } else {
        tokens.push({ kind: 'bstr', value: val, line });
      }
      continue;
    }

    // Raw string r#"..."# or r"..."
    if (c === 'r' && (source[i + 1] === '"' || (source[i + 1] === '#' && source[i + 2] === '"'))) {
      let hashes = 0;
      i++;
      while (source[i] === '#') { hashes++; i++; }
      i++; // opening '"'
      const endSeq = '"' + '#'.repeat(hashes);
      const start = i;
      while (i < n && !source.startsWith(endSeq, i)) {
        if (source[i] === '\n') line++;
        i++;
      }
      const val = source.slice(start, i);
      i += endSeq.length;
      tokens.push({ kind: 'str', value: val, line });
      continue;
    }

    // Multiline string """..."""
    if (c === '"' && source[i + 1] === '"' && source[i + 2] === '"') {
      i += 3;
      if (source[i] === '\r') i++;
      if (source[i] === '\n') { line++; i++; }
      const start = i;
      while (i < n && !(source[i] === '"' && source[i + 1] === '"' && source[i + 2] === '"')) {
        if (source[i] === '\n') line++;
        i++;
      }
      const rawMulti = source.slice(start, i);
      i += 3;
      const rawLines = rawMulti.split(/\r?\n/);
      const closeIndent = rawLines.length > 1 ? (rawLines[rawLines.length - 1].match(/^[ \t]*/)?.[0] || '') : '';
      const bodyLines = rawLines.length > 1 ? rawLines.slice(0, -1) : rawLines;
      const val = bodyLines.map(l => (closeIndent && l.startsWith(closeIndent) ? l.slice(closeIndent.length) : l)).join('\n');
      tokens.push({ kind: 'str', value: val, line });
      continue;
    }

    // String or char literal
    if (c === '"' || (c === "'" && (source[i + 2] === "'" || source[i + 1] === '\\'))) {
      const quote = c;
      i++;
      let val = '';
      while (i < n && source[i] !== quote) {
        if (source[i] === '\\') {
          i++;
          const esc = source[i++];
          val += esc === 'n' ? '\n' : esc === 'r' ? '\r' : esc === 't' ? '\t' : esc === '0' ? '\0' : esc;
        } else {
          if (source[i] === '\n') line++;
          val += source[i++];
        }
      }
      i++;
      if (quote === "'") {
        tokens.push({ kind: 'char', value: val.codePointAt(0) || 0, raw: `'${val}'`, line });
      } else {
        tokens.push({ kind: 'str', value: val, line });
      }
      continue;
    }

    // Raw identifier r#name
    if (c === 'r' && source[i + 1] === '#' && /[A-Za-z_]/.test(source[i + 2] || '')) {
      i += 2;
      const start = i;
      while (i < n && /[A-Za-z0-9_]/.test(source[i])) i++;
      tokens.push({ kind: 'ident', value: source.slice(start, i), isRaw: true, line });
      continue;
    }

    // Numbers: hex, bin, oct, decimal, floats, with optional _u64 / _i64 / _f64 suffix
    if (/[0-9]/.test(c)) {
      const start = i;
      let isFloat = false;
      if (c === '0' && /[xXbBoO]/.test(source[i + 1] || '')) {
        i += 2;
        while (i < n && /[0-9a-fA-F_]/.test(source[i])) i++;
      } else {
        while (i < n && /[0-9_]/.test(source[i])) i++;
        if (source[i] === '.' && /[0-9]/.test(source[i + 1] || '')) {
          isFloat = true;
          i++;
          while (i < n && /[0-9_]/.test(source[i])) i++;
        }
        if (/[eE]/.test(source[i] || '') && /[0-9+-]/.test(source[i + 1] || '')) {
          isFloat = true;
          i++;
          if (source[i] === '+' || source[i] === '-') i++;
          while (i < n && /[0-9_]/.test(source[i])) i++;
        }
      }
      let numPart = source.slice(start, i);
      let suffix = null;
      if (/[A-Za-z]/.test(source[i] || '') || (numPart.endsWith('_') && /[A-Za-z]/.test(source[i] || ''))) {
        const sStart = i;
        while (i < n && /[A-Za-z0-9_]/.test(source[i])) i++;
        suffix = source.slice(sStart, i);
      } else {
        const m = numPart.match(/^(.*?)_([ui]\d+|usize|isize|f32|f64)$/);
        if (m) { numPart = m[1]; suffix = m[2]; }
      }
      const clean = numPart.replaceAll('_', '');
      if (isFloat || suffix === 'f32' || suffix === 'f64') {
        tokens.push({ kind: 'float', value: Number(clean), floatType: suffix || 'f64', raw: source.slice(start, i), line });
      } else {
        tokens.push({ kind: 'int', value: BigInt(clean), intType: suffix || null, raw: source.slice(start, i), line });
      }
      continue;
    }

    // Identifiers & keywords
    if (/[A-Za-z_]/.test(c)) {
      const start = i;
      while (i < n && /[A-Za-z0-9_]/.test(source[i])) i++;
      const word = source.slice(start, i);
      tokens.push({ kind: KEYWORDS.has(word) ? 'kw' : 'ident', value: word, line });
      continue;
    }

    // Macro metavariables `$name` or `$..rest` or `$(`
    if (c === '$') {
      if (source.slice(i, i + 3) === '$..') {
        i += 3;
        const start = i;
        while (i < n && /[A-Za-z0-9_]/.test(source[i])) i++;
        tokens.push({ kind: 'meta_rest', value: source.slice(start, i), line });
        continue;
      }
      if (/[A-Za-z_]/.test(source[i + 1] || '')) {
        i++;
        const start = i;
        while (i < n && /[A-Za-z0-9_]/.test(source[i])) i++;
        tokens.push({ kind: 'meta', value: source.slice(start, i), line });
        continue;
      }
      tokens.push({ kind: 'punct', value: '$', line });
      i++;
      continue;
    }

    let matchedOp = null;
    for (const op of MULTI_OPS) {
      if (source.startsWith(op, i)) { matchedOp = op; break; }
    }
    if (matchedOp) {
      tokens.push({ kind: 'op', value: matchedOp, line });
      i += matchedOp.length;
      continue;
    }

    tokens.push({ kind: 'punct', value: c, line });
    i++;
  }

  tokens.verifyNotes = verifyNotes;
  return tokens;
}

function formatTypeTokens(toks) {
  let out = '';
  for (let i = 0; i < toks.length; i++) {
    const v = toks[i].value;
    const prev = toks[i - 1]?.value;
    const noSpaceBefore = [',', ')', ']', '}', ':', ';', '.'].includes(v) || v === '::' || prev === '(' || prev === '[' || prev === '::' || prev === '&' || prev === '!';
    if (i > 0 && !noSpaceBefore) {
      if (!(v === '[' && prev && /^[A-Za-z0-9_]$/.test(prev[prev.length - 1]))) out += ' ';
    }
    out += v;
  }
  return out.trim();
}

class Parser {
  constructor(tokens, sugarDecls = [], verifyNotes = [], expandedSource = null, expansionSites = []) {
    this.tokens = tokens;
    this.pos = 0;
    this.allowStruct = true;
    this.sugarDecls = sugarDecls;
    this.verifyNotes = verifyNotes;
    this.expandedSource = expandedSource;
    this.expansionSites = expansionSites;
  }

  stampMeta(node, startTok) {
    if (node && typeof node === "object" && startTok) {
      if (!node.expLine) node.expLine = startTok.expLine || node.line || startTok.line || 1;
      if (node.expansionId === undefined) node.expansionId = startTok.expansionId || null;
      if (node.sugarName === undefined) node.sugarName = startTok.sugarName || null;
      if (node.sugarCallLine === undefined) node.sugarCallLine = startTok.sugarCallLine || null;
    }
    return node;
  }

  peek(offset = 0) { return this.tokens[this.pos + offset]; }
  line() { return this.tokens[this.pos]?.line || this.tokens[this.tokens.length - 1]?.line || 1; }
  eof() { return this.pos >= this.tokens.length; }

  at(val, offset = 0) {
    const t = this.tokens[this.pos + offset];
    return Boolean(t && !t.isRaw && t.value === val);
  }

  eat(val) {
    if (this.at(val)) { this.pos++; return true; }
    return false;
  }

  expect(val) {
    const t = this.peek();
    if (!t || t.value !== val) {
      throw new Error(`Line ${this.line()}: expected '${val}', got '${t ? t.value : 'EOF'}'`);
    }
    this.pos++;
    return t;
  }

  ident() {
    const t = this.peek();
    if (!t || (t.kind !== 'ident' && t.kind !== 'kw')) {
      throw new Error(`Line ${this.line()}: expected identifier, got '${t ? t.value : 'EOF'}'`);
    }
    this.pos++;
    return t.value;
  }

  skipBalancedGroup() {
    const open = this.peek()?.value;
    const close = open === '(' ? ')' : open === '[' ? ']' : open === '<' ? '>' : '}';
    let depth = 0;
    const start = this.pos;
    while (!this.eof()) {
      const v = this.peek().value;
      if (v === open) depth++;
      else if (v === close) {
        depth--;
        if (depth === 0) { this.pos++; break; }
      } else if (open === '<' && v === '>>' && depth >= 2) {
        // split >> if needed
        depth -= 2;
        if (depth <= 0) { this.pos++; break; }
      }
      this.pos++;
    }
    return this.tokens.slice(start, this.pos);
  }

  parseAttrs() {
    const attrs = [];
    while (this.at('@')) {
      const line = this.line();
      this.pos++;
      const name = this.ident();
      let args = '';
      if (this.at('(')) {
        const grp = this.skipBalancedGroup();
        args = formatTypeTokens(grp.slice(1, -1));
      }
      attrs.push({ name, args, line });
    }
    return attrs;
  }

  skipOptionalGenerics() {
    if (this.at('[')) {
      const grp = this.skipBalancedGroup();
      return formatTypeTokens(grp.slice(1, -1));
    }
    if (this.at('<')) {
      const grp = this.skipBalancedGroup();
      return formatTypeTokens(grp.slice(1, -1));
    }
    return '';
  }

  parseTypeString(stopSet = new Set([',', ')', '}', ';', '=', '=>', 'where'])) {
    const start = this.pos;
    let depth = 0;
    while (!this.eof()) {
      const v = this.peek().value;
      if (depth === 0) {
        if (stopSet.has(v)) break;
        if (v === '{') {
          // Typestate refinement `T { ... } ~> { ... }` vs block start!
          // Check if followed by `~>` after closing `}`
          const save = this.pos;
          this.skipBalancedGroup();
          if (this.at('~>')) {
            this.pos++;
            if (this.at('{')) this.skipBalancedGroup();
            continue;
          }
          this.pos = save;
          break;
        }
        if (v === 'eff' && stopSet.has('eff_clause')) break;
      }
      if (v === '(' || v === '[' || v === '{') depth++;
      else if (v === ')' || v === ']' || v === '}') {
        if (depth === 0) break;
        depth--;
      }
      this.pos++;
    }
    return formatTypeTokens(this.tokens.slice(start, this.pos));
  }

  skipEffAndWhere() {
    let eff = '';
    if (this.eat('eff')) {
      if (this.at('[')) {
        const grp = this.skipBalancedGroup();
        eff = formatTypeTokens(grp.slice(1, -1));
      } else {
        eff = this.ident();
      }
    }
    if (this.at('where') || this.at('ensures') || this.at('decreases')) {
      while (!this.eof() && !this.at('{') && !this.at(';')) {
        if (this.at('(') || this.at('[')) this.skipBalancedGroup();
        else this.pos++;
      }
    }
    return eff;
  }

  parseProgram() {
    const items = [];
    while (!this.eof()) {
      if (this.eat(';')) continue;
      const attrs = this.parseAttrs();
      const line = this.line();
      let isPub = false;
      let mode = null;
      let isGhost = false;
      let isGen = false;
      let tiled = null;

      while (!this.eof()) {
        if (this.eat('pub')) { isPub = true; continue; }
        if (this.at('copy') || this.at('affine') || this.at('linear') || this.at('pinned')) {
          mode = this.ident(); continue;
        }
        if (this.eat('ghost')) { isGhost = true; continue; }
        if (this.eat('gen')) { isGen = true; continue; }
        if (this.at('tiled') && this.peek(1)?.value === '(') {
          this.pos++;
          const grp = this.skipBalancedGroup();
          tiled = formatTypeTokens(grp.slice(1, -1));
          continue;
        }
        const moreAttrs = this.parseAttrs();
        if (moreAttrs.length) { attrs.push(...moreAttrs); continue; }
        break;
      }

      if (this.eof()) break;
      const kw = this.peek().value;
      if (kw === 'use') items.push(this.parseUse(line));
      else if (kw === 'const') items.push(this.parseConst(line, isPub));
      else if (kw === 'type') items.push(this.parseTypeAlias(line, isPub));
      else if (kw === 'struct') items.push(this.parseStruct(line, attrs, mode, tiled, isPub));
      else if (kw === 'enum') items.push(this.parseEnum(line, attrs, mode, isPub));
      else if (kw === 'quotient') items.push(this.parseQuotient(line, attrs, mode, isPub));
      else if (kw === 'trait') items.push(this.parseTrait(line, attrs, isPub));
      else if (kw === 'model') items.push(this.parseModel(line, attrs, isPub));
      else if (kw === 'impl') items.push(this.parseImpl(line, attrs));
      else if (kw === 'effect') items.push(this.parseEffect(line, attrs, mode, isPub));
      else if (kw === 'fn') items.push(this.parseFn(line, attrs, { isPub, isGhost, isGen, mode }));
      else {
        // Skip unrecognized top-level item safely
        if (this.at('{') || this.at('(') || this.at('[')) this.skipBalancedGroup();
        else this.pos++;
      }
    }
    return { items, sugarDecls: this.sugarDecls, verifyNotes: this.verifyNotes, expandedSource: this.expandedSource, expansionSites: this.expansionSites };
  }

  parseUse(line) {
    this.expect('use');
    const isModel = this.eat('model');
    const start = this.pos;
    while (!this.eof() && !this.at(';')) {
      if (this.at('{')) this.skipBalancedGroup();
      else this.pos++;
    }
    const pathText = formatTypeTokens(this.tokens.slice(start, this.pos));
    this.eat(';');
    return { kind: 'use', isModel, path: pathText, line };
  }

  parseConst(line, isPub) {
    this.expect('const');
    const name = this.ident();
    let ty = '';
    if (this.eat(':')) ty = this.parseTypeString(new Set(['=']));
    this.expect('=');
    const expr = this.parseExpr();
    this.eat(';');
    return { kind: 'const', name, ty, expr, isPub, line };
  }

  parseTypeAlias(line, isPub, attrs = []) {
    this.expect('type');
    const name = this.ident();
    const generics = this.skipOptionalGenerics();
    let target = '';
    if (this.eat('=')) {
      target = this.at('{') ? formatTypeTokens(this.skipBalancedGroup()) : this.parseTypeString(new Set([';']));
    }
    this.eat(';');
    return { kind: 'type_alias', name, generics, target, attrs, isPub, line };
  }

  parseStruct(line, attrs, mode, tiled, isPub) {
    this.expect('struct');
    const name = this.ident();
    const generics = this.skipOptionalGenerics();
    this.skipEffAndWhere();
    const fields = [];
    let tuple = false;
    if (this.at('(')) {
      tuple = true;
      this.expect('(');
      let idx = 0;
      while (!this.eof() && !this.at(')')) {
        this.eat('pub');
        const ty = this.parseTypeString(new Set([',', ')']));
        fields.push({ name: String(idx++), ty });
        if (!this.eat(',')) break;
      }
      this.expect(')');
      this.eat(';');
    } else if (this.eat('{')) {
      while (!this.eof() && !this.at('}')) {
        this.parseAttrs();
        this.eat('pub');
        let lane = null;
        if (this.at('hot') || this.at('cold')) lane = this.ident();
        if (this.at('reap') && this.peek(1)?.value === '(') {
          this.pos++;
          this.skipBalancedGroup();
          this.skipEffAndWhere();
          if (this.at('{')) this.skipBalancedGroup();
          this.eat(',');
          continue;
        }
        let fieldGhost = this.eat('ghost');
        const fName = this.ident();
        this.expect(':');
        const ty = this.parseTypeString(new Set([',', '}']));
        fields.push({ name: fName, ty, isGhost: fieldGhost, lane });
        if (!this.eat(',')) break;
      }
      this.expect('}');
    } else {
      this.eat(';');
    }
    const deriveAttr = attrs.find(a => a.name === 'derive');
    const effectiveMode = mode || (attrs.some(a => a.name === 'copy') || deriveAttr?.args.includes('Copy') ? 'copy' : 'affine');
    return { kind: 'struct', name, generics, mode: effectiveMode, explicitMode: mode, tiled, tuple, fields, attrs, isPub, line };
  }

  parseEnum(line, attrs, mode, isPub) {
    this.expect('enum');
    const name = this.ident();
    const generics = this.skipOptionalGenerics();
    let reprType = null;
    let isRepr = false;
    if (this.eat(':')) {
      if (this.eat('repr')) isRepr = true;
      reprType = this.parseTypeString(new Set(['{', 'where']));
    }
    this.skipEffAndWhere();
    this.expect('{');
    const variants = [];
    while (!this.eof() && !this.at('}')) {
      this.parseAttrs();
      const vLine = this.line();
      const isLazy = this.eat('lazy');
      const vName = this.ident();
      const fields = [];
      let shape = 'unit';
      let discExpr = null;
      let lazyBody = null;
      if (this.eat('(')) {
        shape = 'tuple';
        let idx = 0;
        while (!this.eof() && !this.at(')')) {
          if (this.peek(1)?.value === ':') {
            const fn = this.ident();
            this.expect(':');
            const strict = this.eat('!');
            const ty = this.parseTypeString(new Set([',', ')']));
            fields.push({ name: fn, ty, strict });
          } else {
            const strict = this.eat('!');
            const ty = this.parseTypeString(new Set([',', ')']));
            fields.push({ name: String(idx++), ty, strict });
          }
          if (!this.eat(',')) break;
        }
        this.expect(')');
      } else if (this.eat('{')) {
        shape = 'struct';
        while (!this.eof() && !this.at('}')) {
          const fn = this.ident();
          this.expect(':');
          const strict = this.eat('!');
          const ty = this.parseTypeString(new Set([',', '}']));
          fields.push({ name: fn, ty, strict });
          if (!this.eat(',')) break;
        }
        this.expect('}');
      }
      if (isLazy && this.eat('=>')) {
        lazyBody = this.parseExpr();
      } else if (this.eat('=')) {
        discExpr = this.parseExpr();
      }
      variants.push({ name: vName, shape, fields, isLazy, lazyBody, discExpr, line: vLine });
      this.eat(',');
    }
    this.expect('}');
    const deriveAttr = attrs.find(a => a.name === 'derive');
    const effectiveMode = mode || (reprType || attrs.some(a => a.name === 'copy') || deriveAttr?.args.includes('Copy') ? 'copy' : 'affine');
    return { kind: 'enum', name, generics, mode: effectiveMode, explicitMode: mode, reprType, isRepr, variants, attrs, isPub, line };
  }

  parseQuotient(line, attrs, mode, isPub) {
    this.expect('quotient');
    const name = this.ident();
    const generics = this.skipOptionalGenerics();
    this.expect('=');
    this.expect('repr');
    const reprType = this.ident();
    this.expect('modulo');
    const eqFn = this.ident();
    const methods = this.parseMethodBlock();
    return { kind: 'quotient', name, generics, mode: mode || 'affine', reprType, eqFn, methods, attrs, isPub, line };
  }

  parseMethodBlock() {
    const methods = [];
    if (!this.eat('{')) return methods;
    while (!this.eof() && !this.at('}')) {
      if (this.eat(';')) continue;
      const mAttrs = this.parseAttrs();
      let isPub = false, isGhost = false;
      while (this.eat('pub') || this.at('@')) {
        isPub = true;
        mAttrs.push(...this.parseAttrs());
      }
      if (this.eat('ghost')) isGhost = true;
      if (this.at('type')) {
        this.parseTypeAlias(this.line(), isPub);
        continue;
      }
      if (this.at('const')) {
        this.parseConst(this.line(), isPub);
        continue;
      }
      if (this.at('fn')) {
        methods.push(this.parseFn(this.line(), mAttrs, { isPub, isGhost }));
        continue;
      }
      this.pos++;
    }
    this.expect('}');
    return methods;
  }

  parseTrait(line, attrs, isPub) {
    this.expect('trait');
    const name = this.ident();
    const generics = this.skipOptionalGenerics();
    if (this.eat(':')) this.parseTypeString(new Set(['{', 'where']));
    this.skipEffAndWhere();
    const methods = this.parseMethodBlock();
    return { kind: 'trait', name, generics, methods, attrs, isPub, line };
  }

  parseModel(line, attrs, isPub) {
    this.expect('model');
    const name = this.ident();
    const generics = this.skipOptionalGenerics();
    this.expect(':');
    const traitName = this.parseTypeString(new Set(['for']));
    this.expect('for');
    const targetType = this.parseTypeString(new Set(['{', 'where']));
    this.skipEffAndWhere();
    const methods = this.parseMethodBlock();
    return { kind: 'model', name, generics, traitName, targetType, methods, attrs, isPub, line };
  }

  parseImpl(line, attrs) {
    this.expect('impl');
    const generics = this.skipOptionalGenerics();
    const first = this.parseTypeString(new Set(['for', '{', 'where']));
    let traitName = null, targetType = first;
    if (this.eat('for')) {
      traitName = first;
      targetType = this.parseTypeString(new Set(['{', 'where']));
    }
    this.skipEffAndWhere();
    const methods = this.parseMethodBlock();
    return { kind: 'impl', generics, traitName, targetType, methods, attrs, line };
  }

  parseEffect(line, attrs, mode, isPub) {
    this.expect('effect');
    const name = this.ident();
    const generics = this.skipOptionalGenerics();
    if (this.eat('=')) {
      const alias = this.parseTypeString(new Set([';']));
      this.eat(';');
      return { kind: 'effect', name, generics, mode: mode || 'copy', alias, ops: [], attrs, isPub, line };
    }
    const ops = this.parseMethodBlock();
    return { kind: 'effect', name, generics, mode: mode || 'copy', alias: null, ops, attrs, isPub, line };
  }

  parseFn(line, attrs, flags = {}) {
    this.expect('fn');
    const name = this.ident();
    const generics = this.skipOptionalGenerics();
    const params = this.parseParams();
    let retType = '()';
    if (this.eat('->')) retType = this.parseTypeString(new Set(['{', ';', 'where', 'ensures', 'decreases', 'eff_clause']));
    const eff = this.skipEffAndWhere();
    let body = null;
    if (this.at('{')) body = this.parseBlock();
    else this.eat(';');
    return {
      kind: 'fn', name, generics, params, retType, eff, body, attrs,
      isPub: Boolean(flags.isPub),
      isGhost: Boolean(flags.isGhost),
      isGen: Boolean(flags.isGen),
      isFip: attrs.some(a => a.name === 'fip'),
      isRealtime: attrs.some(a => a.name === 'realtime'),
      isTest: attrs.some(a => a.name === 'test'),
      line,
      expLine: this.tokens[Math.max(0, this.pos - 1)]?.expLine || line,
    };
  }

  parseParams() {
    this.expect('(');
    const params = [];
    while (!this.eof() && !this.at(')')) {
      const line = this.line();
      let passMode = 'val';
      let isGhost = false;
      let isMut = false;
      if (this.at('in') || this.at('inout') || this.at('out') || this.at('sink') || this.at('escrow')) {
        passMode = this.ident();
      }
      if (this.eat('ghost')) isGhost = true;
      if (this.eat('mut')) isMut = true;
      if (this.at('self')) {
        this.pos++;
        let ty = 'Self';
        if (this.eat(':')) ty = this.parseTypeString(new Set([',', ')']));
        else if (this.at('{')) ty = 'Self ' + this.parseTypeString(new Set([',', ')']));
        params.push({ name: 'self', passMode, isGhost, isMut, ty, projections: null, line });
      } else if (this.peek(1)?.value === '.' && this.peek(2)?.value === '{') {
        const root = this.ident();
        this.expect('.');
        this.expect('{');
        const defaultPm = passMode !== 'val' ? passMode : 'in';
        const projections = [];
        while (!this.eof() && !this.at('}')) {
          let pm = defaultPm;
          if (this.at('in') || this.at('inout') || this.at('out') || this.at('sink')) pm = this.ident();
          const pathParts = [this.ident()];
          while (this.eat('.')) pathParts.push(this.ident());
          projections.push({ mode: pm, field: pathParts.join('.'), path: pathParts });
          if (!this.eat(',')) break;
        }
        this.expect('}');
        let ty = '';
        if (this.eat(':')) ty = this.parseTypeString(new Set([',', ')']));
        params.push({ name: root, passMode: 'proj', isGhost, isMut, ty, projections, line });
      } else {
        const pat = this.parsePattern();
        let ty = '';
        if (this.eat(':')) ty = this.parseTypeString(new Set([',', ')']));
        const name = pat.kind === 'ident' ? pat.name : '_pat';
        params.push({ name, pat, passMode, isGhost, isMut: isMut || Boolean(pat.isMut), ty, projections: null, line });
      }
      if (!this.eat(',')) break;
    }
    this.expect(')');
    return params;
  }

  parsePattern() {
    let first = this.parseSinglePattern();
    if (!this.at('|')) return first;
    const alts = [first];
    while (this.eat('|')) alts.push(this.parseSinglePattern());
    return { kind: 'or', alts, line: first.line };
  }

  parseSinglePattern() {
    const line = this.line();
    let mode = null;
    if (this.at('inout') || this.at('in') || this.at('sink')) mode = this.ident();
    const isMut = this.eat('mut');
    const t = this.peek();
    if (!t) return { kind: 'wild', line };

    if (t.value === '_') { this.pos++; return { kind: 'wild', line }; }
    if (t.value === '(') {
      this.pos++;
      if (this.eat(')')) return { kind: 'lit', value: null, litKind: 'unit', line };
      const items = [];
      while (!this.eof() && !this.at(')')) {
        items.push(this.parsePattern());
        if (!this.eat(',')) break;
      }
      this.expect(')');
      return items.length === 1 ? items[0] : { kind: 'tuple', items, line };
    }
    if (t.value === '-' || t.kind === 'int' || t.kind === 'float' || t.kind === 'char' || t.kind === 'str' || t.kind === 'bstr' || t.value === 'true' || t.value === 'false') {
      const lit = this.parsePatLit();
      if (this.at('..=') || this.at('..')) {
        const inclusive = this.peek().value === '..=';
        this.pos++;
        const hi = this.parsePatLit();
        return { kind: 'range', lo: lit, hi, inclusive, line };
      }
      return lit;
    }
    if (t.value === 'Box' && this.peek(1)?.value === '(') {
      this.pos += 2;
      const inner = this.parsePattern();
      this.expect(')');
      return { kind: 'box', inner, line };
    }
    const segs = [this.ident()];
    while (this.eat('::')) {
      if (this.at('[')) { this.skipBalancedGroup(); break; }
      segs.push(this.ident());
    }
    const path = segs.join('::');
    if (this.eat('(')) {
      const args = [];
      while (!this.eof() && !this.at(')')) {
        if (this.eat('..')) { args.push({ kind: 'rest', line }); this.eat(','); break; }
        args.push(this.parsePattern());
        if (!this.eat(',')) break;
      }
      this.expect(')');
      return { kind: 'variant_tuple', path, args, line };
    }
    if (this.eat('{')) {
      const fields = [];
      let hasRest = false;
      while (!this.eof() && !this.at('}')) {
        if (this.eat('..')) { hasRest = true; this.eat(','); break; }
        const fMut = this.eat('mut');
        const fName = this.ident();
        let pat = { kind: 'ident', name: fName, isMut: fMut, line: this.line() };
        if (this.eat(':')) pat = this.parsePattern();
        fields.push({ name: fName, pat });
        if (!this.eat(',')) break;
      }
      this.expect('}');
      return { kind: 'struct_pat', path, fields, hasRest, line };
    }
    if (segs.length > 1) return { kind: 'variant_unit', path, line };
    return { kind: 'ident', name: path, isMut, mode, line };
  }

  parsePatLit() {
    const line = this.line();
    let neg = this.eat('-');
    const t = this.peek();
    this.pos++;
    if (t.kind === 'int') return { kind: 'lit', litKind: 'int', value: neg ? -t.value : t.value, line };
    if (t.kind === 'float') return { kind: 'lit', litKind: 'float', value: neg ? -t.value : t.value, line };
    if (t.kind === 'char') return { kind: 'lit', litKind: 'char', value: t.value, line };
    if (t.kind === 'str' || t.kind === 'bstr') return { kind: 'lit', litKind: t.kind, value: t.value, line };
    if (t.value === 'true' || t.value === 'false') return { kind: 'lit', litKind: 'bool', value: t.value === 'true', line };
    return { kind: 'wild', line };
  }

  parseBlock() {
    const line = this.line();
    this.expect('{');
    const stmts = [];
    let tail = null;
    const prevAllow = this.allowStruct;
    this.allowStruct = true;
    while (!this.eof() && !this.at('}')) {
      if (this.eat(';')) continue;
      const st = this.parseStmtOrTail();
      if (st.isTail) { tail = st.expr; break; }
      stmts.push(st.stmt);
    }
    this.allowStruct = prevAllow;
    this.expect('}');
    return { kind: 'block', stmts, tail, line };
  }

  parseStmtOrTail() {
    const res = this._parseStmtOrTailInner();
    return res;
  }

  _parseStmtOrTailInner() {
    this.parseAttrs();
    const startTok = this.peek();
    const line = this.line();
    if (this.eat('let')) {
      const isMut = this.eat('mut');
      const isGhost = this.eat('ghost');
      const isMut2 = !isMut && this.eat('mut');
      const pat = this.parsePattern();
      let ty = '';
      if (this.eat(':')) ty = this.parseTypeString(new Set(['=']));
      this.expect('=');
      let init = null, isUninit = false, elseBlock = null;
      if (this.eat('uninit')) {
        isUninit = true;
      } else {
        init = this.parseExpr();
        if (this.eat('else')) elseBlock = this.parseBlock();
      }
      this.eat(';');
      return { stmt: this.stampMeta({ kind: 'let', isMut: isMut || isMut2, isGhost, pat, ty, init, isUninit, elseBlock, line }, startTok) };
    }
    if (this.eat('defer')) {
      const expr = this.at('{') ? this.parseBlock() : this.parseExpr();
      this.eat(';');
      return { stmt: { kind: 'defer', expr, line } };
    }
    if (this.at('fn') || this.at('struct') || this.at('enum') || this.at('const') || this.at('use')) {
      if (this.at('use')) return { stmt: this.parseUse(line) };
      if (this.at('const')) return { stmt: this.parseConst(line, false) };
      if (this.at('fn')) return { stmt: this.parseFn(line, [], {}) };
    }
    const expr = this.parseExpr();
    const blockLike = ['if', 'if_let', 'match', 'while', 'while_let', 'for', 'loop', 'block', 'region', 'handle', 'with_model'].includes(expr.kind);
    if (this.eat(';')) return { stmt: this.stampMeta({ kind: 'expr', expr, semi: true, line: expr.line }, startTok) };
    if (this.at('}')) return { isTail: true, expr };
    if (blockLike) return { stmt: this.stampMeta({ kind: 'expr', expr, semi: false, line: expr.line }, startTok) };
    return { isTail: true, expr };
  }

  noStruct(fn) {
    const prev = this.allowStruct;
    this.allowStruct = false;
    try { return fn(); } finally { this.allowStruct = prev; }
  }

  parseIf() {
    const line = this.line();
    this.expect('if');
    if (this.eat('let')) {
      const pat = this.parsePattern();
      this.expect('=');
      const scrut = this.noStruct(() => this.parseExpr());
      const thenBranch = this.parseBlock();
      let elseBranch = null;
      if (this.eat('else')) elseBranch = this.at('if') ? this.parseIf() : this.parseBlock();
      return { kind: 'if_let', pat, scrut, thenBranch, elseBranch, line };
    }
    const cond = this.noStruct(() => this.parseExpr());
    const thenBranch = this.parseBlock();
    let elseBranch = null;
    if (this.eat('else')) elseBranch = this.at('if') ? this.parseIf() : this.parseBlock();
    return { kind: 'if', cond, thenBranch, elseBranch, line };
  }

  parseMatch() {
    const line = this.line();
    this.expect('match');
    const isInout = this.eat('inout');
    const scrut = this.noStruct(() => this.parseExpr());
    this.expect('{');
    const arms = [];
    while (!this.eof() && !this.at('}')) {
      const armLine = this.line();
      const pat = this.parsePattern();
      let guard = null;
      if (this.eat('if')) guard = this.parseExpr();
      this.expect('=>');
      const body = this.parseExpr();
      arms.push({ pat, guard, body, line: armLine });
      this.eat(',');
    }
    this.expect('}');
    return { kind: 'match', isInout, scrut, arms, line };
  }

  parseRegion() {
    const line = this.line();
    this.expect('region');
    const name = this.ident();
    let cap = { kind: 'int', value: 1024n, line };
    if (this.eat('(')) {
      cap = this.parseExpr();
      this.expect(')');
    }
    const body = this.parseBlock();
    return { kind: 'region', name, cap, body, line };
  }

  parseHandle() {
    const line = this.line();
    this.expect('handle');
    let label = null;
    if (this.peek(1)?.value === ':') {
      label = this.ident();
      this.expect(':');
    }
    const effects = [this.ident()];
    this.skipOptionalGenerics();
    while (this.eat(',')) {
      effects.push(this.ident());
      this.skipOptionalGenerics();
    }
    const effectName = effects[0];
    let stateVar = null, stateInit = null;
    if (this.eat('state')) {
      stateVar = this.ident();
      if (this.eat(':')) this.parseTypeString(new Set(['=']));
      this.expect('=');
      stateInit = this.noStruct(() => this.parseExpr());
    }
    this.eat('in');
    const body = this.parseBlock();
    this.expect('with');
    this.expect('{');
    let returnClause = null;
    const ops = [];
    while (!this.eof() && !this.at('}')) {
      const cLine = this.line();
      if (this.eat('return')) {
        const pat = this.parsePattern();
        let statePat = null;
        if (this.eat(',')) statePat = this.parsePattern();
        this.expect('=>');
        const expr = this.parseExpr();
        returnClause = { pat, statePat, expr, line: cLine };
      } else {
        const opName = this.ident();
        this.expect('(');
        const params = [];
        while (!this.eof() && !this.at(')')) {
          params.push(this.ident());
          if (!this.eat(',')) break;
        }
        this.expect(')');
        this.expect('=>');
        const expr = this.parseExpr();
        ops.push({ opName, params, expr, line: cLine });
      }
      this.eat(',');
    }
    this.expect('}');
    return { kind: 'handle', label, effectName, effects, stateVar, stateInit, body, returnClause, ops, line };
  }

  parseExpr() {
    const startTok = this.peek();
    return this.stampMeta(this._parseExprInner(), startTok);
  }

  _parseExprInner() {
    const line = this.line();
    if (this.eat('return')) {
      if (this.at(';') || this.at('}') || this.at(',')) return { kind: 'return', expr: null, line };
      return { kind: 'return', expr: this.parseExpr(), line };
    }
    if (this.eat('break')) {
      if (this.at(';') || this.at('}') || this.at(',')) return { kind: 'break', expr: null, line };
      return { kind: 'break', expr: this.parseExpr(), line };
    }
    if (this.eat('continue')) return { kind: 'continue', line };
    if (this.eat('yield')) {
      const isFrom = this.eat('from');
      return { kind: 'yield', isFrom, expr: this.parseExpr(), line };
    }

    let lhs = this.parseRange();
    const assignOps = ['=', '+=', '-=', '*=', '/=', '%=', '&=', '|=', '^=', '<<=', '>>=', '+%=', '-%=', '*%=', '+|=', '-|=', '*|='];
    if (this.peek() && assignOps.includes(this.peek().value)) {
      const op = this.peek().value;
      this.pos++;
      const rhs = this.parseExpr();
      return { kind: 'assign', op, lhs, rhs, line };
    }
    return lhs;
  }

  parseRange() {
    if (this.at('..') || this.at('..=')) {
      const line = this.line();
      const inclusive = this.peek().value === '..=';
      this.pos++;
      if (this.at(']') || this.at(')') || this.at(',') || this.at(';')) {
        return { kind: 'range', left: null, right: null, inclusive, line };
      }
      const right = this.parseCoalesce();
      return { kind: 'range', left: null, right, inclusive, line };
    }
    let left = this.parseCoalesce();
    if (this.at('..') || this.at('..=')) {
      const line = this.line();
      const inclusive = this.peek().value === '..=';
      this.pos++;
      if (this.at(']') || this.at(')') || this.at(',') || this.at(';') || (!this.allowStruct && this.at('{'))) {
        return { kind: 'range', left, right: null, inclusive, line };
      }
      const right = this.parseCoalesce();
      return { kind: 'range', left, right, inclusive, line };
    }
    return left;
  }

  parseCoalesce() { return this.parseBinTier(['??'], () => this.parseOr()); }
  parseOr() { return this.parseBinTier(['||'], () => this.parseAnd()); }
  parseAnd() { return this.parseBinTier(['&&'], () => this.parseCmp()); }
  parseCmp() { return this.parseBinTier(['==', '!=', '<', '<=', '>', '>='], () => this.parseBitOr()); }
  parseBitOr() { return this.parseBinTier(['|'], () => this.parseBitXor()); }
  parseBitXor() { return this.parseBinTier(['^'], () => this.parseBitAnd()); }
  parseBitAnd() { return this.parseBinTier(['&'], () => this.parseShift()); }
  parseShift() { return this.parseBinTier(['<<', '>>', '<<%'], () => this.parseAdd()); }
  parseAdd() { return this.parseBinTier(['+', '-', '+%', '-%', '+|', '-|'], () => this.parseMul()); }
  parseMul() { return this.parseBinTier(['*', '/', '%', '*%', '*|'], () => this.parseCast()); }

  parseBinTier(ops, nextFn) {
    let left = nextFn();
    while (this.peek() && ops.includes(this.peek().value)) {
      const line = this.line();
      const op = this.peek().value;
      this.pos++;
      const right = nextFn();
      left = { kind: 'binary', op, left, right, line };
    }
    return left;
  }

  parseCast() {
    let expr = this.parseUnary();
    while (this.at('as') || this.at(':>')) {
      const line = this.line();
      let op = this.peek().value;
      this.pos++;
      if (op === 'as') {
        if (this.eat('%')) op = 'as%';
        else if (this.eat('?')) op = 'as?';
        else if (this.eat('|')) op = 'as|';
      }
      const ty = this.ident();
      expr = { kind: 'cast', op, expr, ty, line };
    }
    return expr;
  }

  parseUnary() {
    const line = this.line();
    if (this.at('in') || this.at('inout') || this.at('out') || this.at('sink') || this.at('ghost') || this.at('escrow')) {
      const mode = this.ident();
      return { kind: 'mode', mode, expr: this.parseUnary(), line };
    }
    if (this.at('-') || this.at('!') || this.at('*')) {
      const op = this.peek().value;
      this.pos++;
      return { kind: 'unary', op, expr: this.parseUnary(), line };
    }
    return this.parsePostfix();
  }

  parseArgs() {
    this.expect('(');
    const prevAllow = this.allowStruct;
    this.allowStruct = true;
    const args = [];
    while (!this.eof() && !this.at(')')) {
      args.push(this.parseExpr());
      if (!this.eat(',')) break;
    }
    this.allowStruct = prevAllow;
    this.expect(')');
    return args;
  }

  parsePostfix() {
    let expr = this.parsePrimary();
    while (!this.eof()) {
      const line = this.line();
      if (this.eat('?')) {
        expr = { kind: 'try', expr, line };
        continue;
      }
      if (this.eat('.')) {
        if (this.eat('{')) {
          const projections = [];
          while (!this.eof() && !this.at('}')) {
            let pm = 'in';
            if (this.at('in') || this.at('inout') || this.at('out') || this.at('sink')) pm = this.ident();
            const pathParts = [this.ident()];
            while (this.eat('.')) pathParts.push(this.ident());
            projections.push({ mode: pm, field: pathParts.join('.'), path: pathParts });
            if (!this.eat(',')) break;
          }
          this.expect('}');
          expr = { kind: 'group_proj', expr, projections, line };
          continue;
        }
        const member = this.peek()?.kind === 'int' ? String(this.tokens[this.pos++].value) : this.ident();
        if (this.at('::') && this.peek(1)?.value === '<') { this.pos++; this.skipBalancedGroup(); }
        if (this.at('[') && this.looksLikeTypeArgs()) this.skipBalancedGroup();
        if (this.at('(')) {
          const args = this.parseArgs();
          expr = { kind: 'method_call', receiver: expr, method: member, args, line };
        } else {
          expr = { kind: 'field', expr, field: member, line };
        }
        continue;
      }
      if (this.at('!') && this.peek(1)?.value === '(') {
        this.pos++;
        const args = this.parseArgs();
        expr = { kind: 'macro_call', callee: expr, args, line };
        continue;
      }
      if (this.at('[') && this.looksLikeTypeArgs()) {
        this.skipBalancedGroup();
        continue;
      }
      if (this.eat('[')) {
        const checked = this.eat('?');
        const prevAllow = this.allowStruct;
        this.allowStruct = true;
        const index = this.parseExpr();
        this.allowStruct = prevAllow;
        this.expect(']');
        expr = { kind: 'index', expr, index, checked, line };
        continue;
      }
      if (this.at('(')) {
        const args = this.parseArgs();
        expr = { kind: 'call', callee: expr, args, line };
        continue;
      }
      break;
    }
    return expr;
  }

  looksLikeTypeArgs() {
    if (!this.at('[')) return false;
    const save = this.pos;
    this.skipBalancedGroup();
    const after = this.peek()?.value;
    this.pos = save;
    return after === '(' || after === '::';
  }

  parseClosure() {
    const line = this.line();
    let params = [];
    if (this.eat('||')) {
      params = [];
    } else {
      this.expect('|');
      while (!this.eof() && !this.at('|')) {
        let pm = 'val';
        if (this.at('in') || this.at('inout') || this.at('out') || this.at('sink')) pm = this.ident();
        const isMut = this.eat('mut');
        const name = this.ident();
        let ty = '';
        if (this.eat(':')) ty = this.parseTypeString(new Set([',', '|']));
        params.push({ name, passMode: pm, isMut, ty });
        if (!this.eat(',')) break;
      }
      this.expect('|');
    }
    if (this.eat('->')) this.parseTypeString(new Set(['{']));
    const body = this.parseExpr();
    return { kind: 'closure', params, body, line };
  }

  parsePrimary() {
    const line = this.line();
    const t = this.peek();
    if (!t) throw new Error(`Line ${line}: unexpected EOF`);

    if (this.at('{')) return this.parseBlock();
    if (this.at('if')) return this.parseIf();
    if (this.at('match')) return this.parseMatch();
    if (this.at('region')) return this.parseRegion();
    if (this.at('handle')) return this.parseHandle();
    if (this.at('with') && this.at('model', 1)) {
      this.pos += 2;
      const modelName = this.ident();
      const body = this.parseBlock();
      return { kind: 'with_model', modelName, body, line };
    }
    if (this.at('loop')) { this.pos++; return { kind: 'loop', body: this.parseBlock(), line }; }
    if (this.at('while')) {
      this.pos++;
      if (this.eat('let')) {
        const pat = this.parsePattern();
        this.expect('=');
        const scrut = this.noStruct(() => this.parseExpr());
        return { kind: 'while_let', pat, scrut, body: this.parseBlock(), line };
      }
      const cond = this.noStruct(() => this.parseExpr());
      return { kind: 'while', cond, body: this.parseBlock(), line };
    }
    if (this.at('for')) {
      this.pos++;
      const pat = this.parsePattern();
      this.expect('in');
      const iter = this.noStruct(() => this.parseExpr());
      return { kind: 'for', pat, iter, body: this.parseBlock(), line };
    }
    if (this.at('|') || this.at('||')) return this.parseClosure();

    if (t.kind === 'int') { this.pos++; return { kind: 'int', value: t.value, intType: t.intType, raw: t.raw, line }; }
    if (t.kind === 'float') { this.pos++; return { kind: 'float', value: t.value, floatType: t.floatType, line }; }
    if (t.kind === 'str') { this.pos++; return { kind: 'str', value: t.value, line }; }
    if (t.kind === 'bstr') { this.pos++; return { kind: 'bstr', value: t.value, line }; }
    if (t.kind === 'char') { this.pos++; return { kind: 'char', value: t.value, line }; }
    if (t.value === 'true' || t.value === 'false') { this.pos++; return { kind: 'bool', value: t.value === 'true', line }; }
    if (t.value === 'uninit') { this.pos++; return { kind: 'uninit', line }; }
    if (t.value === '(') {
      this.pos++;
      const prev = this.allowStruct; this.allowStruct = true;
      if (this.eat(')')) { this.allowStruct = prev; return { kind: 'unit', line }; }
      const first = this.parseExpr();
      if (this.eat(',')) {
        const items = [first];
        while (!this.eof() && !this.at(')')) { items.push(this.parseExpr()); if (!this.eat(',')) break; }
        this.allowStruct = prev; this.expect(')');
        return { kind: 'tuple', items, line };
      }
      this.allowStruct = prev; this.expect(')');
      return first;
    }
    if (t.value === '[') {
      this.pos++;
      const prev = this.allowStruct; this.allowStruct = true;
      const items = [];
      if (!this.at(']')) {
        const first = this.parseExpr();
        if (this.eat(';')) {
          const count = this.parseExpr();
          this.allowStruct = prev; this.expect(']');
          return { kind: 'array_repeat', value: first, count, line };
        }
        items.push(first);
        while (this.eat(',') && !this.at(']')) items.push(this.parseExpr());
      }
      this.allowStruct = prev; this.expect(']');
      return { kind: 'array', items, line };
    }

    const segs = [this.ident()];
    while (this.eat('::')) {
      if (this.at('[') || this.at('<')) { this.skipBalancedGroup(); if (!this.eat('::')) break; }
      segs.push(this.ident());
    }
    let typeArgs = '';
    if (this.at('[') && this.looksLikeTypeArgs()) {
      typeArgs = formatTypeTokens(this.skipBalancedGroup().slice(1, -1));
    }
    const path = segs.join('::');

    const lastSeg = segs[segs.length - 1];
    if (this.allowStruct && this.at('{') && (/^[A-Z]/.test(lastSeg) || segs.length > 1)) {
      this.expect('{');
      const prev = this.allowStruct; this.allowStruct = true;
      const fields = [];
      let base = null;
      while (!this.eof() && !this.at('}')) {
        if (this.eat('..')) {
          base = this.parseExpr();
          this.eat(',');
          break;
        }
        const fName = this.ident();
        let expr = { kind: 'path', path: fName, segs: [fName], line: this.line() };
        if (this.eat(':')) expr = this.parseExpr();
        fields.push({ name: fName, expr });
        if (!this.eat(',')) break;
      }
      this.allowStruct = prev;
      this.expect('}');
      return { kind: 'struct_lit', path, segs, fields, base, line };
    }

    return { kind: 'path', path, segs, typeArgs, line };
  }
}

export function parseVesper(source) {
  const raw = tokenize(source);
  const { tokens, sugarDecls, expandedSource, expansionSites } = extractAndExpandSugar(raw);
  const parser = new Parser(tokens, sugarDecls, raw.verifyNotes || [], expandedSource, expansionSites);
  return parser.parseProgram();
}
