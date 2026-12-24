# Vesper TextMate grammar

`vesper.tmLanguage.json` (scope `source.vesper`, extension `.ves`) highlights
Vesper source in any editor or tool that reads TextMate grammars: VS Code,
Sublime Text, Zed and Helix through their TextMate importers, Shiki, and
GitHub Linguist.

The rules follow the lexer in `crates/vesper-syntax/src/lexer.rs` and the
Tier 0 classes of `packages/vesper-highlight/src/lib.ves`:

- hard keywords, and the contextual words (`for`, `loop`, `break`,
  `continue`, `let mut`, `pub`, `use`, `trait`, `type`, `where`, `region`,
  `state`, ...) only where the parser reads them as keywords;
- modal specifiers (`copy`, `affine`, `linear`, `mod`), contextual mode
  annotations such as `@ portable + lifo`, and pass modes (`in`, `inout`,
  `out`, `sink`);
- clock binder kinds (`k: clock`), contextual `ghost` modifiers and measures,
  quotient declarations, `ensures` clauses, `~>` arrows, and effect grades;
- effect rows (`eff [Fail[E]]`), `handle ... with` handlers;
- primitive scalars up to `u128`/`i128`, wire scalars (`u16be`, `i64le`);
- integer, hex and float literals, strings with escapes, nested block
  comments, `// @case` / `// @export` directives;
- `@test`, `@test_case(...)`, `@fip`, `@proof` attributes, `@scope/package`
  paths, macro calls (`m!(...)`) and `$x` metavariables.

## `.vsys` v2

`vsys.tmLanguage.json` (scope `source.vsys`, extension `.vsys`) highlights
`.vsys` v2 files, the `sys module` declarations of C and system APIs. Its tokens follow
`packages/vesper-vsys/src/module_lex.ves` and its keywords follow
`packages/vesper-vsys/src/module_parse.ves`: `//` comments, strings that hold
printable ASCII, unsuffixed integers, `@cfg` predicates, attributes and error
contracts, declarations, pass modes, and C types. A word is a keyword only
where the parser reads it as one, so a field may be called `type` or `link`.

The extension also matches `.vsys` files that are not `sys module` files. In
those, only the parts the two forms share are reliably highlighted.

The same files are also classed by `@vesper/highlight`, which `vesper
highlight`, `vesper shot` and the language server's semantic tokens use.

## Test

```sh
cd editors/textmate/test
npm ci
npm test              # every tracked .ves and `sys module` file
npm test -- a.ves     # one file, printing every mismatch
```

The test tokenizes every tracked `.ves` file with the grammar (through
vscode-textmate) and with a port of the lexer's token rules, and requires
every comment, string, number and hard keyword token to get the matching
scope, and nothing else to be scoped as a comment, string or number.

It checks the `.vsys` grammar the same way on every tracked `sys module` file,
and also requires that nothing is marked invalid and that the words a
declaration names get the scopes of their position.

## GitHub

GitHub highlights `.ves` and `.vsys` with Rust's grammar, through the
`linguist-language=Rust` lines in the root `.gitattributes`. Linguist adds a
new language only once its extension is in wide use on GitHub (about 2,000
`.ves` files indexed in the last year, spread over many users, with the
language's own author's repositories filtered out), and it vendors grammars
from a repository under an approved open source license. These grammars are
for editors.
