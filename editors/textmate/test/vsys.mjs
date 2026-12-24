// Checks editors/textmate/vsys.tmLanguage.json against the `.vsys` v2 reader.
//
// Every tracked `sys module` file is tokenized twice: once by a port of the
// token rules in packages/vesper-vsys/src/module_lex.ves, and once by the
// TextMate grammar through vscode-textmate. The grammar must call exactly the
// lexer's comments, strings and integers by those names, must mark nothing
// invalid, and must give the words that a declaration names the scopes of
// their position (packages/vesper-vsys/src/module_parse.ves). A `.vsys` file
// that is not a `sys module` is skipped.
//
// `npm test` runs this after run.mjs; `npm test -- path.vsys ...` checks only
// the given files and prints each mismatch.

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
const grammarPath = join(here, "..", "vsys.tmLanguage.json");

// ---- reference lexer (packages/vesper-vsys/src/module_lex.ves) ----

const RULES = [
  ["ws", /[ \t\r\n\x0B\x0C]+/y],
  ["comment", /\/\/[^\n]*/y],
  ["word", /[A-Za-z_][A-Za-z0-9_]*/y],
  ["number", /(?:0[xX][0-9a-fA-F_]+|0[oO][0-7_]+|0[bB][01_]+|[0-9][0-9_]*)/y],
  ["string", /"(?:[^"\\\n]|\\[^\n])*"/y],
  ["punct", /\.\.\.|->|==|!=|<=|>=|&&|\|\||<<|>>|[{}()\[\],;:=@.+\-*\/%&|^!<>]/y],
];

function lex(src) {
  const toks = [];
  let i = 0;
  while (i < src.length) {
    let found = null;
    for (const [kind, re] of RULES) {
      re.lastIndex = i;
      const m = re.exec(src);
      if (m) {
        found = { kind, text: m[0], start: i, end: i + m[0].length };
        break;
      }
    }
    assert(found, `no token at offset ${i}: ${JSON.stringify(src.slice(i, i + 20))}`);
    toks.push(found);
    i = found.end;
  }
  return toks;
}

// ---- grammar ----

const wasm = readFileSync(require.resolve("vscode-oniguruma/release/onig.wasm")).buffer;
// run.mjs loads the same library; a second load is refused.
await oniguruma.loadWASM(wasm).catch(() => {});
const registry = new vsctm.Registry({
  onigLib: Promise.resolve({
    createOnigScanner: (p) => new oniguruma.OnigScanner(p),
    createOnigString: (s) => new oniguruma.OnigString(s),
  }),
  loadGrammar: async () =>
    vsctm.parseRawGrammar(readFileSync(grammarPath, "utf8"), grammarPath),
});
const grammar = await registry.loadGrammar("source.vsys");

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
    if (base + line.length < src.length) out[base + line.length] = ["source.vsys"];
    state = r.ruleStack;
    base += line.length + 1;
  }
  return out;
}

const has = (stack, prefix) => stack.some((x) => x.startsWith(prefix));

// ---- constructs the tracked files use rarely or never ----

// Each entry: a source line, then [text, scope prefix] pairs for its pieces.
const PROBES = [
  ["sys module os capability StdFs;", [["sys", "storage.type.module"], ["os", "entity.name.namespace"], ["StdFs", "entity.name.type.capability"]]],
  [`link dynamic "gtk" (pkg_config = "gtk4", soname = "libgtk.so");`, [["link", "keyword.other.link"], ["dynamic", "storage.modifier.link"], ["pkg_config", "variable.parameter.option"]]],
  [`@cfg(all(os = "linux", not(ptr_width = 32)))`, [["cfg", "storage.type.annotation"], ["all", "keyword.operator.logical"], ["os", "variable.parameter.cfg"], ["not", "keyword.operator.logical"], ["ptr_width", "variable.parameter.cfg"], ["32", "constant.numeric"]]],
  ["linear portable extern resource Fd: c_int (invalid = [-1, -2]);", [["linear", "storage.modifier.modal"], ["portable", "storage.modifier.modal"], ["extern", "storage.modifier.extern"], ["Fd", "entity.name.type"], ["c_int", "support.type.primitive"], ["invalid", "variable.parameter.option"]]],
  ["affine extern resource H: u64 (invalid = < 1) drop close_h;", [["drop", "keyword.other.drop"], ["close_h", "entity.name.function"]]],
  ["affine extern mapping Ring (invalid = -1);", [["mapping", "storage.type.mapping"], ["Ring", "entity.name.type"]]],
  ["opaque c struct Stat (size = 144, align = 8);", [["opaque", "storage.modifier.opaque"], ["struct", "storage.type.struct"], ["Stat", "entity.name.type"], ["size", "variable.parameter.option"]]],
  ["opaque type Display;", [["type", "storage.type.alias"], ["Display", "entity.name.type"]]],
  [`interface IDevice : IObject (iid = "1-2") { @slot(3) fn map() -> Unit; }`, [["interface", "storage.type.interface"], ["IDevice", "entity.name.type"], ["IObject", "entity.name.type"], ["iid", "variable.parameter.option"], ["slot", "storage.type.annotation"], ["map", "entity.name.function"], ["Unit", "support.type.builtin"]]],
  ["fn open(in path: CStr, ...) -> Option[Fd] @errno(when = ret.is_none(), raw = i32, zero_first);", [["in", "storage.modifier.mode"], ["path", "variable.other.member"], ["CStr", "support.type.builtin"], ["...", "keyword.operator.variadic"], ["Option", "support.type.builtin"], ["errno", "storage.type.annotation.contract"], ["when", "keyword.other.contract"], ["ret", "variable.language.ret"], ["is_none", "support.function.predicate"], ["raw", "keyword.other.contract"], ["zero_first", "keyword.other.contract"]]],
  ["fn f(out: *out u8) -> Validated[(x: i32 where x >= 0 && x < sizeof(Stat) as i32)];", [["out", "variable.other.member"], ["Validated", "support.type.builtin"], ["where", "keyword.other.where"], ["sizeof", "keyword.operator.expression"], ["as", "keyword.operator.cast"]]],
  ["c struct S { link: u32, type: u8, c: ForeignPtr[c_void] }", [["link", "variable.other.member"], ["type", "variable.other.member"], ["c:", "variable.other.member"], ["ForeignPtr", "support.type.builtin"]]],
  ["@len_bytes(n) in p: *const [u8], n: usize", [["len_bytes", "storage.type.annotation"], ["n)", "variable.other.member"]]],
  [`@link_name("a\\x41\\u{41}\\\\")`, [["\\x41", "constant.character.escape"], ["\\u{41}", "constant.character.escape"], ["\\\\", "constant.character.escape"]]],
  [`"\\n" "é" 10u32 @nope`, [["\\n", "invalid.illegal.escape"], ["é", "invalid.illegal.character"], ["10u32", "invalid.illegal.number"], ["@nope", "invalid.illegal.attribute"]]],
  [`const A: u64 = 0xff_00 | 0o7 | 0b1; // "x" fn`, [["A", "variable.other.constant"], ["0xff_00", "constant.numeric.hex"], ["0o7", "constant.numeric.octal"], ["0b1", "constant.numeric.binary"], ["// \"x\" fn", "comment.line"]]],
];

for (const [source, expected] of PROBES) {
  const found = scopes(source);
  let from = 0;
  for (const [text, scope] of expected) {
    let at = source.indexOf(text, from);
    if (at < 0) at = source.indexOf(text);
    assert(at >= 0, `${source}: no ${text}`);
    from = at + text.length;
    // The last byte of `c:` and `n)` only places the probe.
    const width = /[:)]$/.test(text) && text.length > 1 ? text.length - 1 : text.length;
    for (let i = at; i < at + width; i++) {
      assert(has(found[i], scope), `${source}: ${text} is ${found[i].join(" ")}, not ${scope}`);
    }
  }
}

// ---- what a word of a tracked file must be, by the tokens around it ----

const NAMED_AFTER = new Map([
  ["fn", "entity.name.function"],
  ["struct", "entity.name.type"],
  ["union", "entity.name.type"],
  ["fnptr", "entity.name.type"],
  ["callback", "entity.name.type"],
  ["enum", "entity.name.type"],
  ["flags", "entity.name.type"],
  ["resource", "entity.name.type"],
  ["mapping", "entity.name.type"],
  ["interface", "entity.name.type"],
  ["dynload", "entity.name.type"],
  ["const", "variable.other.constant"],
]);
const SCALAR = /^(?:[ui](?:8|16|32|64|size)|f32|f64|bool)$/;
const MODES = new Set(["in", "inout", "out", "sink", "nocapture", "retain"]);

// The scope prefix the word at `tokens[i]` needs, if its neighbours fix one.
function expected(tokens, i) {
  const at = (k) => tokens[k]?.text ?? "";
  const word = (k) => tokens[k]?.kind === "word";
  const text = at(i);
  const before = at(i - 1);
  if (before === "@") return "storage.type.annotation";
  if (before === "*" && (text === "const" || text === "mut" || text === "out")) {
    return "storage.modifier.pointer";
  }
  if (NAMED_AFTER.has(before) && word(i - 1) && word(i) && at(i - 2) !== "*") {
    return NAMED_AFTER.get(before);
  }
  if (NAMED_AFTER.has(text) && word(i + 1)) {
    return text === "resource" || text === "mapping" ? "storage.type" : "storage.";
  }
  if (MODES.has(text) && word(i + 1) && at(i + 2) === ":") return "storage.modifier.mode";
  if (at(i + 1) === ":") return "variable.other.member";
  if (SCALAR.test(text) && (before === ":" || before === ">")) return "support.type.primitive";
  return null;
}

// ---- run ----

const args = process.argv.slice(2);
const files = args.length
  ? args.filter((file) => file.endsWith(".vsys"))
  : execFileSync("git", ["ls-files", "*.vsys"], { cwd: root, encoding: "utf8" })
      .split("\n")
      .filter(Boolean);
const verbose = args.length > 0;

let modules = 0;
let checked = 0;
let bad = 0;
let badFiles = 0;
const t0 = Date.now();
for (const rel of files) {
  const src = readFileSync(resolve(root, rel), "utf8");
  // A v1 file is not lexed: it may hold bytes this lexer has no token for.
  if (!/^(?:\s|\/\/[^\n]*\n)*sys\s+module\b/.test(src)) continue;
  modules++;
  const sc = scopes(src);
  const tokens = lex(src);
  const code = tokens.filter((t) => t.kind !== "ws" && t.kind !== "comment");
  const problems = [];
  const report = (tok, why) => {
    const line = src.slice(0, tok.start).split("\n").length;
    problems.push(`${rel}:${line}: ${tok.kind} ${JSON.stringify(tok.text.slice(0, 40))} ${why}`);
  };
  const literal = { comment: "comment.", string: "string.", number: "constant.numeric." };
  for (const tok of tokens) {
    if (tok.kind === "ws") continue;
    checked++;
    for (let p = tok.start; p < tok.end; p++) {
      if (src[p] === "\r") continue;
      const stack = sc[p] ?? [];
      const want = literal[tok.kind];
      if (has(stack, "invalid.")) report(tok, "is marked invalid");
      else if (want && !has(stack, want)) report(tok, `is not ${want}`);
      else if (!want && Object.values(literal).some((x) => has(stack, x))) report(tok, "reads as a literal");
      else continue;
      break;
    }
  }
  code.forEach((tok, i) => {
    if (tok.kind !== "word") return;
    const scope = expected(code, i);
    const stack = sc[tok.start] ?? [];
    if (scope && !has(stack, scope)) report(tok, `is ${stack.slice(1).join(" ") || "(none)"}, not ${scope}`);
  });
  if (problems.length) {
    bad += problems.length;
    badFiles++;
    if (verbose) for (const p of problems) console.log(p);
    else console.log(problems[0] + (problems.length > 1 ? ` (+${problems.length - 1} more)` : ""));
  }
}
console.log(
  `${modules} sys modules, ${checked} tokens, ${bad} mismatches in ${badFiles} files (${Date.now() - t0} ms)`,
);
if (bad) process.exitCode = 1;
