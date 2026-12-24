// Checks editors/textmate/vesper.tmLanguage.json against the Vesper lexer.
//
// Every tracked `.ves` file is tokenized twice: once by a port of the token
// rules in crates/vesper-syntax/src/lexer.rs (logos: longest match, keywords
// win ties), and once by the TextMate grammar through vscode-textmate. For
// every byte the lexer puts in a comment, string, number or hard keyword
// token, the grammar must give a matching scope, and the grammar must not
// call any other byte a comment, string or number. A grammar rule that
// leaks (an unterminated string or comment carried across lines) shows up as
// mismatches on the lines after it.
//
//   cd editors/textmate/test && npm ci && npm test
//
// `npm test -- path.ves ...` checks only the given files and prints each
// mismatch. The run ends with vsys.mjs, which checks the `.vsys` grammar.

import { execFileSync } from "node:child_process";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { createRequire } from "node:module";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const vsctm = require("vscode-textmate");
const oniguruma = require("vscode-oniguruma");

const here = dirname(fileURLToPath(import.meta.url));
const root = resolve(here, "../../..");
const grammarPath = join(here, "..", "vesper.tmLanguage.json");

// ---- reference lexer (crates/vesper-syntax/src/lexer.rs) ----

const KEYWORDS = new Map(
  Object.entries({
    struct: "decl", enum: "decl", effect: "decl", impl: "decl", fn: "decl",
    let: "decl", eff: "contextual", mod: "modal", copy: "modal", affine: "modal",
    linear: "modal", in: "mode", inout: "mode", out: "mode", sink: "mode", self: "self",
    handle: "control", state: "contextual", with: "control", return: "control",
    match: "control", if: "control", else: "control", true: "bool", false: "bool",
  }),
);
const CONTEXTUAL_FUNCTION_NAMES = new Set([
  "copy", "affine", "linear", "with", "state", "eff", "effect", "handle", "sink", "inout",
]);
const RULES = [
  ["ws", /[ \t\r\n\x0C]+/y],
  ["string", /b?'(?:[^\\'\r\n]|\\[^\r\n])*'/uy],
  ["string", /b"(?:[^"\\\r\n]|\\[^\r\n])*"/uy],
  ["comment", /\/\/[^\n]*/y],
  ["upper", /[A-Z][A-Za-z0-9_]*/y],
  ["lower", /(?:r#)?[a-z_][A-Za-z0-9_]*/y],
  ["number", /(?:0[xX][0-9a-fA-F_]+|0[bB][01][01_]*|0[oO][0-7][0-7_]*|[0-9][0-9_]*)(?:[iu](?:128|64|32|16|8|size))/y],
  ["number", /[0-9][0-9_]*(?:\.[0-9][0-9_]*)?(?:[eE][+-]?[0-9][0-9_]*)?f(?:32|64)/y],
  ["number", /[0-9][0-9_]*\.[0-9][0-9_]*(?:[eE][+-]?[0-9][0-9_]*)?|[0-9][0-9_]*[eE][+-]?[0-9][0-9_]*/y],
  ["number", /0[xX][0-9a-fA-F_]+|0[bB][01][01_]*|0[oO][0-7][0-7_]*|[0-9][0-9_]*/y],
  ["string", /r(#*)"[\s\S]*?"\1/y],
  ["string", /"""(?:\\[\s\S]|(?!""")[^\\])*"""/y],
  ["string", /"(?:[^"\\]|\\[\s\S])*"/y],
];

function lex(src) {
  const toks = [];
  let i = 0;
  let previous = "";
  while (i < src.length) {
    if (src.startsWith("/*", i)) {
      let depth = 1;
      let j = i + 2;
      while (j + 1 < src.length && depth > 0) {
        if (src.startsWith("/*", j)) { depth++; j += 2; }
        else if (src.startsWith("*/", j)) { depth--; j += 2; }
        else j++;
      }
      if (depth > 0) j = src.length;
      toks.push({ kind: "comment", start: i, end: j });
      i = j;
      continue;
    }
    let best = null;
    for (const [kind, re] of RULES) {
      re.lastIndex = i;
      const m = re.exec(src);
      if (m && (!best || m[0].length > best.len)) best = { kind, len: m[0].length };
    }
    if (!best) {
      toks.push({ kind: "punct", start: i, end: i + 1 });
      previous = src[i];
      i++;
      continue;
    }
    let kind = best.kind;
    const text = src.slice(i, i + best.len);
    if (kind === "lower" && KEYWORDS.has(text)) {
      kind = previous === "fn" && CONTEXTUAL_FUNCTION_NAMES.has(text)
        ? "function-name"
        : "kw:" + KEYWORDS.get(text);
    }
    toks.push({ kind, start: i, end: i + best.len });
    if (kind !== "ws" && kind !== "comment") previous = text;
    i += best.len;
  }
  return toks;
}

// ---- what each lexer class must map to in the grammar ----

const want = {
  comment: (s) => s.some((x) => x.startsWith("comment.")),
  string: (s) => s.some((x) => x.startsWith("string.")),
  number: (s) => s.some((x) => x.startsWith("constant.numeric.")),
  "function-name": (s) => s.some((x) => x === "entity.name.function.vesper"),
  "kw:decl": (s) => s.some((x) => x.startsWith("storage.type")),
  "kw:modal": (s) => s.some((x) => x.startsWith("storage.modifier")),
  "kw:mode": (s) => s.some((x) => x.startsWith("storage.modifier")),
  "kw:self": (s) => s.some((x) => x.startsWith("variable.language.self")),
  "kw:control": (s) => s.some((x) => x.startsWith("keyword.control")),
  "kw:bool": (s) => s.some((x) => x.startsWith("constant.language.boolean")),
};
const literalScope = (s) =>
  s.find((x) => /^(comment|string|constant\.numeric)\./.test(x));

// ---- grammar ----

const wasm = readFileSync(require.resolve("vscode-oniguruma/release/onig.wasm")).buffer;
await oniguruma.loadWASM(wasm);
const registry = new vsctm.Registry({
  onigLib: Promise.resolve({
    createOnigScanner: (p) => new oniguruma.OnigScanner(p),
    createOnigString: (s) => new oniguruma.OnigString(s),
  }),
  loadGrammar: async () =>
    vsctm.parseRawGrammar(readFileSync(grammarPath, "utf8"), grammarPath),
});
const grammar = await registry.loadGrammar("source.vesper");

// Scopes for every UTF-16 offset of the file, tokenized line by line.
function scopes(src) {
  const out = new Array(src.length);
  let state = vsctm.INITIAL;
  let base = 0;
  for (const line of src.split("\n")) {
    const r = grammar.tokenizeLine(line, state);
    for (const t of r.tokens) {
      for (let k = t.startIndex; k < Math.min(t.endIndex, line.length); k++) out[base + k] = t.scopes;
    }
    if (base + line.length < src.length) out[base + line.length] = ["source.vesper"];
    state = r.ruleStack;
    base += line.length + 1;
  }
  return out;
}

const literalProbe = '0b10_10 0O7_7 1_000.5_00e-0_3 "\\u0041\\x41\\u{41}\\0\\q"';
const probeScopes = scopes(literalProbe);
const rawProbe = 'r"\\n" r##"\\n"#\n// still text"## let x = 0';
const rawScopes = scopes(rawProbe);
const afterRaw = rawProbe.indexOf(" let");
for (let i = 0; i < afterRaw; i++) {
  if (i === rawProbe.indexOf(" r") || rawProbe[i] === "\n") continue;
  assert(rawScopes[i].includes("string.quoted.raw.vesper"), `raw string at ${i}`);
  assert(!rawScopes[i].some((scope) => scope.includes("escape")), `raw escape at ${i}`);
}
assert(want["kw:decl"](rawScopes[afterRaw + 1]), "declaration after the raw string");
const tripleProbe = '"""\n  // string "text"\\n\n  """ let x = 0';
const tripleScopes = scopes(tripleProbe);
for (let i = 0; i < tripleProbe.indexOf(" let"); i++) {
  if (tripleProbe[i] !== "\n") assert(tripleScopes[i].includes("string.quoted.triple.vesper"));
}
assert(want["kw:decl"](tripleScopes[tripleProbe.indexOf("let")]), "declaration after the multiline string");
for (const text of ["0b10_10", "0O7_7", "1_000.5_00e-0_3"]) {
  const start = literalProbe.indexOf(text);
  assert(probeScopes.slice(start, start + text.length).every(want.number), text);
}
for (const escape of ["\\x41", "\\u{41}", "\\0"]) {
  assert(probeScopes[literalProbe.indexOf(escape)].includes("constant.character.escape.vesper"), escape);
}
assert(probeScopes[literalProbe.indexOf("\\q")].includes("invalid.illegal.escape.vesper"));
assert(probeScopes[literalProbe.indexOf("\\u0041")].includes("invalid.illegal.escape.vesper"));
const suffixProbe = "0xff_u8 -128i8 1_000u64 1.0f32 2e-3f64";
const suffixScopes = scopes(suffixProbe);
for (const literal of ["0xff_u8", "128i8", "1_000u64", "1.0f32", "2e-3f64"]) {
  const at = suffixProbe.indexOf(literal);
  assert(suffixScopes.slice(at, at + literal.length).every(want.number), literal);
}
const characterProbe = "'λ' b'\\xFF' '\\u{1F642}' b'\\u{65}'";
const characterScopes = scopes(characterProbe);
assert(characterScopes[characterProbe.indexOf("λ")].includes("string.quoted.single.vesper"));
assert(characterScopes[characterProbe.indexOf("b'")].includes("string.quoted.byte.vesper"));
assert(characterScopes[characterProbe.indexOf("\\xFF")].includes("constant.character.escape.vesper"));
assert(characterScopes[characterProbe.indexOf("\\u{65}")].includes("invalid.illegal.escape.vesper"));
const byteStringProbe = 'b"\\xFF\\0" b"\\u{65}" b"λ"';
const byteStringScopes = scopes(byteStringProbe);
assert(byteStringScopes[0].includes("string.quoted.double.byte.vesper"));
assert(byteStringScopes[byteStringProbe.indexOf("\\xFF")].includes("constant.character.escape.vesper"));
assert(byteStringScopes[byteStringProbe.indexOf("\\u{65}")].includes("invalid.illegal.escape.vesper"));
assert(byteStringScopes[byteStringProbe.indexOf("λ")].includes("invalid.illegal.character.vesper"));
const optionProbe = "value ?? fallback !? error";
const optionScopes = scopes(optionProbe);
for (const op of ["??", "!?"]) {
  const start = optionProbe.indexOf(op);
  assert(optionScopes.slice(start, start + op.length)
    .every((stack) => stack.includes("keyword.operator.question.vesper")), op);
}
const strongUpdateProbe = "fn update(inout v: Before ~> After) {}";
const strongUpdateStart = strongUpdateProbe.indexOf("~>");
assert(scopes(strongUpdateProbe).slice(strongUpdateStart, strongUpdateStart + "~>".length)
  .every((stack) => stack.includes("keyword.operator.arrow.vesper")));
const partOneProbe = "fn f[k: clock](ghost out dst: Later[k, u8] @ portable + lifo) { let portable = dst; let ghost = true; }";
const partOneScopes = scopes(partOneProbe);
for (const [word, scope] of [
  ["clock", "storage.modifier.clock.vesper"],
  ["ghost", "storage.modifier.ghost.vesper"],
  ["out", "storage.modifier.mode.vesper"],
  ["portable", "storage.modifier.modal.vesper"],
  ["lifo", "storage.modifier.modal.vesper"],
]) {
  const start = partOneProbe.indexOf(word);
  assert(partOneScopes.slice(start, start + word.length).every((stack) => stack.includes(scope)), word);
}
assert(!partOneScopes[partOneProbe.lastIndexOf("portable")].includes("storage.modifier.modal.vesper"));
assert(!partOneScopes[partOneProbe.lastIndexOf("ghost")].includes("storage.modifier.ghost.vesper"));
const declarationProbe = "portable + lifo quotient Key = repr u8 modulo Same {}\nghost  measure cost(in x: u8) -> u64 { 0 }\nfn run() eff [ConstTime @ exact, Stack @ <= 8] ensures true {}\n// @verify";
const declarationScopes = scopes(declarationProbe);
for (const [word, scope] of [
  ["portable", "storage.modifier.modal.vesper"],
  ["lifo", "storage.modifier.modal.vesper"],
  ["quotient", "keyword.other.vesper"],
  ["measure", "keyword.other.vesper"],
  ["exact", "storage.modifier.grade.vesper"],
  ["<=", "keyword.operator.comparison.vesper"],
  ["ensures", "keyword.other.vesper"],
  ["@verify", "storage.type.annotation.directive.vesper"],
]) {
  const start = declarationProbe.indexOf(word);
  assert(declarationScopes.slice(start, start + word.length).every((stack) => stack.includes(scope)), word);
}
const pathProbe = "@vesper-std::collections::flat_table";
const pathScopes = scopes(pathProbe);
const pathStart = pathProbe.lastIndexOf("::");
assert(pathScopes.slice(0, pathStart)
  .every((stack) => stack.includes("entity.name.namespace.package.vesper")));
assert(!pathScopes[pathStart + 2].includes("entity.name.namespace.package.vesper"));
const castProbe = "value as% u8 :> u64 as? u32 as| u16";
const castScopes = scopes(castProbe);
for (const operator of ["as%", ":>", "as?", "as|"]) {
  const start = castProbe.indexOf(operator);
  assert(castScopes.slice(start, start + operator.length)
    .every((stack) => stack.includes("keyword.operator.cast.vesper")), operator);
}
const generatorProbe = "fn gen() {} fn yield() {}\ngen fn values() { yield; yield 1; yield from items; let from = 0; let x = yield; }";
const generatorScopes = scopes(generatorProbe);
const generatorScope = "keyword.control.generator.vesper";
for (const phrase of ["gen fn", "yield;", "yield 1", "yield from", "from items"]) {
  assert(generatorScopes[generatorProbe.indexOf(phrase)].includes(generatorScope), phrase);
}
for (const phrase of ["gen()", "yield()", "from ="]) {
  assert(!generatorScopes[generatorProbe.indexOf(phrase)].includes(generatorScope), phrase);
}
const bareYieldIdent = generatorProbe.indexOf("= yield;") + 2;
assert(!generatorScopes[bareYieldIdent].includes(generatorScope), "= yield;");

// ---- run ----

const args = process.argv.slice(2);
const files = args.length
  ? args.filter((file) => !file.endsWith(".vsys"))
  : execFileSync("git", ["ls-files", "*.ves"], { cwd: root, encoding: "utf8" })
      .split("\n")
      .filter(Boolean);
const verbose = args.length > 0;

let checked = 0;
let bad = 0;
const badFiles = [];
const t0 = Date.now();
for (const rel of files) {
  const src = readFileSync(resolve(root, rel), "utf8");
  const sc = scopes(src);
  const problems = [];
  const lineOf = (i) => src.slice(0, i).split("\n").length;
  for (const tok of lex(src)) {
    checked++;
    const s = sc[tok.start] ?? [];
    const text = src.slice(tok.start, tok.end);
    const check = want[tok.kind];
    if (check) {
      // Every byte of the token (a comment or string can span lines; newlines carry no scope).
      for (let p = tok.start; p < tok.end; p++) {
        if (src[p] === "\n" || src[p] === "\r") continue;
        if (!check(sc[p] ?? [])) {
          problems.push(`${rel}:${lineOf(p)}: ${tok.kind} ${JSON.stringify(text.slice(0, 40))} got ${(sc[p] ?? []).slice(1).join(" ") || "(none)"}`);
          break;
        }
      }
    } else if (tok.kind !== "ws") {
      const lit = literalScope(s);
      if (lit) problems.push(`${rel}:${lineOf(tok.start)}: ${tok.kind} ${JSON.stringify(text.slice(0, 40))} got ${lit}`);
    }
  }
  if (problems.length) {
    bad += problems.length;
    badFiles.push([rel, problems.length]);
    if (verbose) for (const p of problems) console.log(p);
    else console.log(problems[0] + (problems.length > 1 ? ` (+${problems.length - 1} more)` : ""));
  }
}
console.log(
  `${files.length} files, ${checked} tokens, ${bad} mismatches in ${badFiles.length} files (${Date.now() - t0} ms)`,
);
if (bad) process.exitCode = 1;

await import("./vsys.mjs");
