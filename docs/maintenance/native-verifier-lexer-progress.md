# Source argument for lexer progress

The corpus postcondition on `lex_step(s)` is `!result.done ==> result.pos > s.pos`. In v2 the native checker could not establish this from the scanner callees. The current implementation obtains the candidate state from `lex_one` and returns it when its EOF flag is set or its signed byte offset exceeds the input offset. A stalled active token raises a lexical diagnostic at the input offset.

The native verifier type-checks and ownership-checks the ordinary compilation unit formed from the complete lexer and cursor modules and the injected input accessors. The proof itself allows the scanner call to return any well-typed candidate, independently of the byte stream. It binds the two signed positions, checks that the success edge returns the tested candidate, and checks that the other edge propagates an explicit error. There is no subtraction or addition in the comparison. This proves progress on every normal return. The scanner argument below explains why the stall diagnostic is unreachable on ordinary inputs. [Native rule](../../packages/vesper-verify-source/src/guarded_record.ves)

## Bounds on successful scanner returns

Reason by induction on the number of calls in a finite evaluation. A recursive call used below has a shorter evaluation. This establishes partial correctness even when the input ends inside a literal and the scanner raises a diagnostic.

| Functions in `lexer.ves` | Bound and reason |
| --- | --- |
| `scan_space`, `scan_ident`, `scan_line`, `scan_decimal`, `scan_hex`, `scan_radix`, `raw_quote` | A return is at least the starting index. Each base case returns that index. Each recursive branch consumes one byte before repeating. If the initial byte satisfies the continuation test, the bound is strict. |
| `scan_block`, `scan_string`, `scan_multiline`, `scan_quoted_end` | A return is at least the current scanning index. A terminating delimiter returns its index or the index after it. Every recursive call advances by one or more bytes. |
| `scan_raw_string` | For a nonnegative hash count, a successful return is at least the current index. On a quote the closing index is one past the quote plus the hash count. The retry on an incomplete closing delimiter starts at `raw_quote(i + 1) >= i + 1`. |
| `check_byte_string` | A normal return equals its fixed `end` argument. The only returning base case is `i == end`, and every recursive call preserves `end`. |
| `integer_token` | The returned end is at least `digits_end`. The suffix branch takes the new end only when it is greater than `digits_end`. |

## Token construction

For `lex_at(i)`, the EOF branch constructs a token ending at `i`. Every other successful branch constructs a token ending strictly after `i`. The `tok` constructor copies its supplied end into the record.

- Whitespace starts `scan_space` on a known space. Identifiers start `scan_ident` on a known identifier byte, since `is_ident` includes both `is_upper` and `is_lower_start`. Line comments start `scan_line` on the slash itself, which differs from EOF and newline. Each scan therefore consumes its first byte.
- A block comment starts scanning at `i + 2`. Slash punctuation and the directly recognized operators end at `i + 1`, `i + 2` or `i + 3`. Every successful arm in `punct` uses one of those same positive widths.
- Ordinary and multiline strings start scanning at `i + 1` and `i + 3` respectively. For a raw string the quote index is at least `i + 1`, so the hash count `quote - i - 1` is nonnegative and the initial scanning index `quote + 1` is greater than `i`.
- Character and byte literals call `scan_quoted_end` after the opening delimiter. A valid literal ends one byte after that scan's result. Byte strings use the checked closing index from `check_byte_string` and likewise add one byte.
- In `number`, `decimal = scan_decimal(i + 1) >= i + 1`. A nonnegative `prefix_end` comes from a radix scan begun at `i + 2`. Otherwise `last_digit` is at least `decimal`. The float and suffix branches select a larger end, and the integer fallback uses `integer_token` with `decimal`. The absent-prefix sentinel never reaches a successful token constructor.

Finally, `lex_one` returns an already-finished state unchanged. On an active state, exceeding the token budget raises a diagnostic. The remaining branch sets the candidate's position to the returned token's end and its done flag to the EOF test. A false done flag therefore selects exactly the strict-progress cases above.

The named scanners, token construction and lexer step can be reviewed in the [lexer](../../packages/vesper-compiler/src/lexer.ves) and [cursor](../../packages/vesper-compiler/src/cursor.ves).

## Lean extraction

The Rust CLI reached the extraction stage on the five Stage 1 sources in manifest order with the generated empty-input accessors. It rejected the unit with `Lean extraction requires a pure CFG for iterative control flow and a tail expression for returns`. Restricting the unit to the scanner's transitive call dependencies reached a separate refusal, `unsupported Lean binary operator "&"`, in the character validation code. Each generated accessor describes one concrete input. A proof over all lexer inputs also needs a shared model for the immutable byte source.
