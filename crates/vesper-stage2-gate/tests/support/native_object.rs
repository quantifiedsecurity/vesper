//! Stage 2 builds @vesper/stage2-native and checks the architecture,
//! symbols and relocations of its ELF, Mach-O, and COFF objects. A C caller
//! links and exercises the x86-64 Linux entries (SH7, #2209).
use super::support::*;
use std::path::Path;

/// The package Stage 2 builds into the native object compiler.
const STAGE2_NATIVE_PACKAGE: &str = "packages/vesper-stage2-native";
const REGION_FAULT_STATUS: i32 = 70;
const LINEARITY_STAGE: &str = "stage=linearity";
const LOAN_CONFLICT: &str = "E0301";

pub fn check_stage2_native_object(stage2: &Compiler, dir: &Path) -> Compiler {
    let native_out = dir.join("stage2_native.wasm");
    let native_bytes = stage2
        .build(
            dir,
            &[STAGE2_NATIVE_PACKAGE, "/out/stage2_native.wasm"],
            &native_out,
        )
        .unwrap_or_else(|e| panic!("{} building @vesper/stage2-native:\n{e}", stage2.label));
    let native = Compiler::new("stage2-native", native_bytes, None);
    use object::{Object, ObjectSection, ObjectSymbol};

    let package = dir.join("native-scalar");
    std::fs::create_dir_all(package.join("src")).unwrap();
    std::fs::write(
        package.join("Loom.toml"),
        "[package]\nname = \"@vesper-test/native-scalar\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();
    std::fs::write(
        package.join("src/lib.ves"),
        "pub fn mix(x: u64, y: u64) -> u64 { wrapping_add(wrapping_mul(x, 5), y ^ 11) }\n\
         pub fn choose(x: u64, y: u64) -> u64 {\n\
             wrapping_add(\n\
                 if x < y { if x == 0 { y } else { wrapping_mul(x, 3) } } else { y ^ 8 },\n\
                 if y >= 2 && x != 0 { x } else { y }\n\
             )\n\
         }\n\
         fn twist(x: u64, y: u64) -> u64 { wrapping_mul(x ^ 5, wrapping_add(y, 1)) }\n\
         fn factorial(x: u64) -> u64 {\n\
             if x <= 1 { 1 } else { wrapping_mul(x, factorial(wrapping_sub(x, 1))) }\n\
         }\n\
         pub fn calls(x: u64, y: u64) -> u64 {\n\
             wrapping_add(twist(y, x), wrapping_add(twist(x, y), factorial(x & 7)))\n\
         }\n\
         fn stack_sum(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> u64 {\n\
             wrapping_add(twist(a, b), wrapping_add(twist(c, d), wrapping_add(twist(e, f), twist(g, h))))\n\
         }\n\
         pub fn stack_args(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64) -> u64 {\n\
             wrapping_add(stack_sum(h, g, f, e, d, c, b, a), if g < h { h } else { g })\n\
         }\n\
         fn offset(a: i64, b: i64) -> i64 {\n\
             if a < b { wrapping_add(a, -7) } else { wrapping_sub(a, -11) }\n\
         }\n\
         pub fn select_signed(a: i64, b: u64) -> i64 {\n\
             let right = wrapping_i64(b);\n\
             let a = if !(a > right) { offset(a, right) }\n\
                 else { wrapping_i64(wrapping_u64(a) ^ b) };\n\
             let _ = wrapping_add(a, 1);\n\
             a\n\
         }\n\
         pub fn mutate(a: i64, b: i64) -> i64 {\n\
             let mut x = a;\n\
             let original = x;\n\
             if b < 0 { x = offset(x, b); } else { x = wrapping_sub(x, b); };\n\
             if b == 0 { x = -20; };\n\
             let mut y = x;\n\
             y = wrapping_add(y, b);\n\
             x = offset(y, x);\n\
             wrapping_sub(x, original)\n\
         }\n\
         pub fn sum_odd(n: u64, seed: u64) -> u64 {\n\
             let mut i = n & 31;\n\
             let mut acc = seed;\n\
             loop {\n\
                 if i == 0 { break acc; };\n\
                 i = wrapping_sub(i, 1);\n\
                 if (i & 1) == 0 { continue; };\n\
                 acc = wrapping_add(acc, i);\n\
             }\n\
         }\n\
         pub fn range_score(lo: u64, hi: u64, stop: u64) -> u64 {\n\
             let mut score: u64 = 0;\n\
             for i in lo..=hi {\n\
                 if i == stop { return score; };\n\
                 score = wrapping_add(score, i);\n\
             };\n\
             score\n\
         }\n\
         fn invert_truth(value: bool) -> bool { !value }\n\
         pub fn bit_truth(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, flip: bool) -> bool {\n\
             let equal = ~a == b;\n\
             if flip { invert_truth(equal) } else { equal }\n\
         }\n\
         fn narrow_call(x: u8, a: u8, b: u8) -> i32 {\n\
             if a < x { widen_i32(~wrapping_add(a, b)) } else { widen_i32(wrapping_i8(x)) }\n\
         }\n\
         pub fn mixed_narrow(a: u8, b: i16, c: u32, d: u8, e: u8, f: u8, g: i8) -> i64 {\n\
             let x = wrapping_add(a, d);\n\
             let mut y = widen_i16(g);\n\
             if y < b { y = wrapping_add(y, b); };\n\
             let z = wrapping_mul(c, widen_u32(x));\n\
             wrapping_add(wrapping_add(widen_i64(y), widen_i64(z)), widen_i64(narrow_call(x, e, f)))\n\
         }\n\
         fn scale_reply(scale: bool, seed: i64) -> i64 {\n\
             match scale { true => wrapping_mul(seed, 13), false => wrapping_add(seed, 21) }\n\
         }\n\
         pub fn match_score(x: i64, seed: i64, scale: bool) -> i64 {\n\
             let value = match x {\n\
                 -9223372036854775808 => return seed,\n\
                 -9 | -8 => wrapping_add(seed, 3),\n\
                 -7..=-4 => wrapping_add(seed, 7),\n\
                 0 => 17,\n\
                 9223372036854775807 => wrapping_add(seed, 5),\n\
                 fallback => wrapping_sub(fallback, seed),\n\
             };\n\
             scale_reply(scale, value)\n\
         }\n\
         pub fn integer_ops(x: i16, amount: u64) -> i16 {\n\
             let quotient = x / -5;\n\
             let remainder = x % -8;\n\
             let right = x >> (amount & 15);\n\
             let left = x << 14;\n\
             wrapping_add(wrapping_sub(quotient, remainder), left ^ right)\n\
         }\n\
         pub fn proven_arithmetic(x: i8) -> i64 {\n\
             let low: i8 = -128;\n\
             let product = (x & 1) * low;\n\
             let negative = -(x & 15);\n\
             let zero = product - product;\n\
             let constant = 7 * 3 + 1;\n\
             wrapping_add(widen_i64(negative),\n\
                          wrapping_add(widen_i64(product), wrapping_add(widen_i64(zero), constant)))\n\
         }\n\
         pub fn guarded_division(x: i64) -> i64 { if x == 0 { 41 } else { 10 / x } }\n\
         fn choose_delta(positive: bool) -> copy fn(i64) -> i64 {\n\
             if positive { |n| wrapping_add(n, 1) } else { |n| wrapping_sub(n, 2) }\n\
         }\n\
         fn add_one(value: i64) -> i64 { let apply = choose_delta(value > 0); apply(value) }\n\
         pub fn apply_callback(callback: copy fn(i64) -> i64, x: i64, local: bool) -> i64 {\n\
             let apply = if local { add_one } else { callback };\n\
             apply(x)\n\
         }\n\
         fn gcd(a: i64, b: i64) -> i64 eff [Fail[RuntimeError]] {\n\
             if b == 0 { a } else { gcd(b, a % b) }\n\
         }\n\
         pub fn caught_product(a: i16, b: i16) -> i16 {\n\
             handle Fail[ArithOverflow] in { a * b } with { return n => n, raise(_, _) => 17, }\n\
         }\n\
         fn checked_factorial(n: i64) -> i64 eff [Fail[ArithOverflow]] {\n\
             if n <= 1 { 1 } else { n * checked_factorial(n - 1) }\n\
         }\n\
         pub fn factorial_pair(n: i64) -> (i64, i64) {\n\
             handle Fail[ArithOverflow] in { (checked_factorial(n), n) } with {\n\
                 return pair => pair, raise(_, _) => (-1, -2),\n\
             }\n\
         }\n\
         pub fn wrap_factorial(n: i64) -> (i64, i64) {\n\
             handle Fail[ArithOverflow] in { checked_factorial(n) } with {\n\
                 return value => (value, n), raise(_, _) => (-1, -2),\n\
             }\n\
         }\n\
         pub fn caught_factorial(n: i64) -> i64 {\n\
             handle Fail[ArithOverflow] in { wrapping_add(checked_factorial(n), 2) } with {\n\
                 return v => wrapping_add(v, 10), raise(_, _) => -99,\n\
             }\n\
         }\n\
         fn checked_square(d: i16) -> i16 eff [Fail[ArithOverflow]] { d * d }\n\
         fn increment_square(d: i16) -> i16 eff [Fail[ArithOverflow]] { wrapping_add(checked_square(d), 1) }\n\
         pub fn captured_fault(n: i16, scale: f64, delta: i16, enabled: bool) -> f64 {\n\
             let mut adjustment = delta;\n\
             if enabled { adjustment = wrapping_add(adjustment, 1); };\n\
             handle Fail[ArithOverflow] in { increment_square(n) } with {\n\
                 return value => if value == adjustment { scale + 1.0 } else { scale + 2.0 },\n\
                 raise(e, _) => if adjustment == 5 { scale * 2.0 } else { scale * 3.0 },\n\
             }\n\
         }\n\
         fn read_result(ok: bool) -> Result[i16, f64] { if ok { Ok(-13) } else { Err(3.25) } }\n\
         pub fn tried_result(ok: bool) -> f64 {\n\
             handle Fail[f64] in { let n = read_result(ok)?; wrapping_add(n, 2) } with {\n\
                 return n => if n == -11 { 7.5 } else { -1.0 }, raise(e, _) => e * 2.0,\n\
             }\n\
         }\n\
         fn discard_square(d: i16) -> () eff [Fail[ArithOverflow]] { let square = checked_square(d); () }\n\
         pub fn changed_result(d: i16) -> f64 {\n\
             handle Fail[ArithOverflow] in { discard_square(d); checked_square(d) } with {\n\
                 return n => if n == 4 { 3.5 } else { 5.25 }, raise(e, _) => -19.25,\n\
             }\n\
         }\n\
         fn divide_by(divisor: i64) -> i64 eff [Fail[RuntimeError]] { 84 / divisor }\n\
         fn forward_divide(d: i64) -> i64 eff [Fail[RuntimeError]] {\n\
             if d == 1 { 84 } else { divide_by(d) }\n\
         }\n\
         pub fn checked_branch(a: i64, b: i64, sub: bool) -> i64 {\n\
             handle Fail[ArithOverflow] in { if sub { a - b } else { a + b } } with {\n\
                 return n => n, raise(e, _) => 17,\n\
             }\n\
         }\n\
         pub fn caught_division(x: i64, y: i64) -> i64 {\n\
             let a = handle Fail[RuntimeError] in { forward_divide(x) } with {\n\
                 return n => wrapping_add(n, 1),\n\
                 raise(e, _) => match e { RuntimeError::DivisionByZero => 31, RuntimeError::IndexOutOfBounds => -99, },\n\
             };\n\
             let b = handle Fail[RuntimeError] in { forward_divide(y) } with {\n\
                 return n => wrapping_sub(n, 1), raise(e, resume) => 17,\n\
             };\n\
             wrapping_add(wrapping_mul(a, 100), b)\n\
         }\n\
         pub fn handled_exits(x: i64) -> i64 {\n\
             let done = handle Fail[i64] in { () } with { return u => u, raise(e, _) => (), };\n\
             let fallback = handle Fail[i64] in { done } with { return _ => 3, raise(e, _) => -1, };\n\
             handle Fail[i64] in {\n\
                 let value = if x == 0 { fallback } else { Fail::raise(x) };\n\
                 wrapping_add(value, 7)\n\
             } with { return r => wrapping_add(r, 1), raise(e, _) => wrapping_mul(e, 2), }\n\
         }\n\
         pub fn captured_handler(x: i64, scale: f64, plus: bool) -> f64 {\n\
             let mut n = x;\n\
             if plus { n = wrapping_add(n, 3); };\n\
             handle Fail[RuntimeError] in { scale } with {\n\
                 return value => if n == 0 { value } else { value + scale },\n\
                 raise(e, _) => 0.0,\n\
             }\n\
         }\n\
         pub fn normal_handler() -> i64 {\n\
             handle Fail[ArithOverflow] in {\n\
                 handle Fail[RuntimeError] in { gcd(1071, 462) } with {\n\
                     return n => n, raise(e, _) => -1,\n\
                 }\n\
             } with { return n => wrapping_mul(n, 2), raise(e, _) => -2, }\n\
         }\n\
         pub fn factored_bounds(x: i64, amount: i64) -> i8 {\n\
             let quotient = x / (((amount & 7) * 2) + 1);\n\
             let remainder = x % ((amount & 3) - 4);\n\
             let shifted = quotient >> (((amount & 3) * 2) + 1);\n\
             let low: i64 = -128;\n\
             narrow_i8(low + ((wrapping_add(shifted, remainder) & 31) * 4))\n\
         }\n\
         fn mixed_stack(a: u64, b: u64, c: u64, d: u64, e: u64, f: u64, g: u64, h: u64,\n\
                        s0: f32, s1: f32, s2: f32, s3: f32, s4: f32, s5: f32, s6: f32, s7: f32,\n\
                        x: u64, s8: f32, y: u64, s9: f64) -> u64 {\n\
             if s8 == 8.5 && s9 == 9.25 && s0 == 1.0 && s7 == 7.0 {\n\
                 wrapping_add(wrapping_mul(x, 3), wrapping_add(y, wrapping_add(a, h)))\n\
             } else { 255 }\n\
         }\n\
         pub fn mixed_stack_call() -> u64 {\n\
             mixed_stack(1,2,3,4,5,6,7,8,1.0,2.0,3.0,4.0,5.0,6.0,7.0,7.0,13,8.5,17,9.25)\n\
         }\n\
         fn magnitude(a: f32, b: f32, c: f32, d: f32, e: f32, f: f32, g: f32, h: f32, last: f32) -> f32 { sqrt(a * a + last * last) }\n\
         pub fn floating_call(scale: f64, mode: i64, a: f32, b: f32) -> f64 {\n\
             let mut result: f64 = widen_f64(magnitude(a, a, a, a, a, a, a, a, b));\n\
             if mode < 0 { result = result / scale; } else { result = result * scale; };\n\
             result + 2.5\n\
         }\n\
         fn apply_delta(inout value: u64, done: (), delta: u64, active: bool) {\n\
             if !active { return (); };\n\
             value = wrapping_add(value, delta);\n\
         }\n\
         pub fn procedure_value(seed: u64, delta: u64, active: bool) -> u64 {\n\
             let mut value = seed;\n\
             let prior = value;\n\
             let done = apply_delta(inout value, (), delta, active);\n\
             apply_delta(inout value, done, 1, true);\n\
             wrapping_add(wrapping_mul(prior, 3), value)\n\
         }\n\
         fn tuple_tick(inout state: i64) -> i64 {\n\
             let prior = state;\n\
             state = wrapping_add(state, 1);\n\
             prior\n\
         }\n\
         fn twice_field(value: i64) -> i64 { wrapping_mul(value, 2) }\n\
         pub fn tuple_value(a: i64, b: i64, flag: bool) -> i64 {\n\
             let mut state = a;\n\
             let tuple = (tuple_tick(inout state), b, tuple_tick(inout state));\n\
             let alias = tuple;\n\
             if flag {\n\
                 let (first, _, last) = alias;\n\
                 wrapping_add(wrapping_mul(first, 5), last)\n\
             } else {\n\
                 let (_, middle, _) = alias;\n\
                 wrapping_sub(twice_field(middle), state)\n\
             }\n\
         }\n\
         copy struct FieldValues { left: i64, right: i64, bias: i64 }\n\
         linear struct NativeTicket { id: i64 }\n\
         fn consume_ticket(sink ticket: NativeTicket) -> i64 {\n\
             let NativeTicket { id } = ticket;\n\
             id\n\
         }\n\
         pub fn record_value(a: i64, b: i64, flag: bool) -> i64 {\n\
             let mut state = consume_ticket(sink NativeTicket { id: a });\n\
             let record = FieldValues { right: tuple_tick(inout state), bias: b, left: tuple_tick(inout state) };\n\
             let alias = record;\n\
             if flag { wrapping_add(twice_field(alias.left), alias.bias) }\n\
             else { wrapping_sub(alias.right, alias.left) }\n\
         }\n\
         pub fn constant_after_branch(flag: bool) -> i64 {\n\
             let base = 9223372036854775799;\n\
             let step = if flag { 5 } else { 7 };\n\
             let next = base + 1;\n\
             wrapping_add(next, step)\n\
         }\n\
         fn step_scalars(inout byte: i8, inout active: bool, inout single: f32, inout double: f64, step: f32, scale: f64) {\n\
             byte = wrapping_sub(byte, 3);\n\
             active = !active;\n\
             single = single + step;\n\
             double = double * scale;\n\
         }\n\
         pub fn scalar_inout(inout byte: i8, inout active: bool, inout single: f32, inout double: f64, step: f32, scale: f64, change: bool) -> u64 {\n\
             if change { step_scalars(inout byte, inout active, inout single, inout double, step, scale); };\n\
             let mut local = byte;\n\
             let mut flipped = active;\n\
             let mut s = single;\n\
             let mut d = double;\n\
             step_scalars(inout local, inout flipped, inout s, inout d, step, scale);\n\
             if flipped { to_bits_f64(d) } else {\n\
                 let bits: u32 = to_bits_f32(s);\n\
                 wrapping_add(widen_u64(bits), wrapping_u64(widen_i64(local)))\n\
             }\n\
         }\n\
         copy struct NestedFields { pair: FieldValues, ready: bool }\n\
         pub fn nested_value(a: i64, b: i64, flag: bool) -> i64 {\n\
             let inner = FieldValues { bias: 3, left: a, right: b };\n\
             let outer = NestedFields { ready: flag, pair: inner };\n\
             let holder = (outer, a);\n\
             let (row, base) = holder;\n\
             let field = row.pair;\n\
             if row.ready { wrapping_add(field.left, base) } else {\n\
                 let right = (NestedFields { ready: true, pair: inner }).pair.right;\n\
                 wrapping_sub(right, row.pair.bias)\n\
             }\n\
         }\n\
         copy struct ComparableFields { sample: f64, tag: i8, ready: bool }\n\
         pub fn product_equality(a: u64, b: u64, x: u64, y: u64, flags: u64) -> bool {\n\
             let left = ComparableFields { sample: from_bits_f64(a), tag: wrapping_i8(x), ready: true };\n\
             let right = ComparableFields { ready: (flags & 2) != 0, tag: wrapping_i8(y), sample: from_bits_f64(b) };\n\
             let left = (left, ((), 3));\n\
             let right = (right, ((), 3));\n\
             if (flags & 1) != 0 { left == right } else { left != right }\n\
         }\n\
         copy struct ResultFields { tag: i8, single: f32, wide: f64 }\n\
         pub fn result_value(a: i64, b: u64, c: u64, d: u64, e: u64, f: u64, flag: bool, single: f32, wide: f64) -> (u64, ResultFields, (), i64) {\n\
             let state = ResultFields { wide: wide, single: single, tag: wrapping_i8(a) };\n\
             if flag { return (wrapping_add(wrapping_add(e, f), b), state, (), wrapping_sub(a, 3)); };\n\
             (twist(c, d), state, (), wrapping_add(a, 7))\n\
         }\n\
         fn literal_shift(value: f32) -> f32 { value + 0.25 }\n\
         pub fn float_literals(flag: bool) -> (f32, f32, f32, f32, f32, f32, f32) {\n\
             let even: f32 = 1.000000059604644775390625;\n\
             let odd: f32 = 1.000000178813934326171875;\n\
             let subnormal: f32 = 1.401298464324817e-45;\n\
             let underflow: f32 = -1.0e-50;\n\
             let finite: f32 = 3.4028234663852886e38;\n\
             let overflow: f32 = 3.4028236692093846e38;\n\
             let x: f32 = if flag { 1.5 } else { 1.75 };\n\
             (even, odd, subnormal, underflow, finite, overflow, literal_shift(x))\n\
         }\n\
         copy struct CallFields { tag: i8, sample: f32, active: bool }\n\
         fn sample_cells(inout state: i64, step: i64, sample: f32, active: bool) -> CallFields {\n\
             let prior = state;\n\
             state = wrapping_add(state, step);\n\
             CallFields { active: active, sample: sample, tag: wrapping_i8(prior) }\n\
         }\n\
         fn pair_cells(inout state: i64, step: i64) -> (i16, u64) {\n\
             let prior = state;\n\
             state = wrapping_add(state, step);\n\
             (wrapping_i16(prior), wrapping_u64(state))\n\
         }\n\
         pub fn aggregate_calls(seed: i64, choose: bool, sample: f32) -> u64 {\n\
             let mut state = seed;\n\
             let first = sample_cells(inout state, 2, sample, choose);\n\
             let (short, changed) = pair_cells(inout state, 5);\n\
             let last = sample_cells(inout state, 19, sample, !choose);\n\
             if first.active {\n\
                 let bits: u32 = to_bits_f32(first.sample);\n\
                 wrapping_add(widen_u64(bits), wrapping_u64(widen_i64(last.tag)))\n\
             } else {\n\
                 let tag_bits = wrapping_u64(widen_i64(first.tag));\n\
                 wrapping_add(wrapping_add(tag_bits, wrapping_u64(widen_i64(short))), changed)\n\
             }\n\
         }\n\
         fn remainder_helper(a: f64, b: f64) -> f64 { a % b }\n\
         pub fn float_remainders(a: f64, b: f64, x: f32, y: f32) -> f64 {\n\
             let first = a % b;\n\
             let second = remainder_helper(b, a);\n\
             (first + second) + widen_f64(x % y)\n\
         }\n\
         fn fmod(a: f64, b: f64) -> f64 { a % b }\n\
         pub fn floating_math(x: f64, y: f32) -> (f64, f64, f64, f64, f64, f64, f64, f32, f32, f32, f32, f32, f32, f32) {\n\
             let fused64 = fma(1.0000000000000002, 0.9999999999999998, -1.0);\n\
             let fused32: f32 = fma(1.00000011920928955078125, 0.99999988079071044921875, -1.0);\n\
             let minimum32 = min(-0.0, y);\n\
             (floor(x), ceil(x), trunc(x), round(x), min(-0.0, x), max(0.0, x), fused64,\n\
              floor(y), ceil(y), trunc(y), round(y), minimum32, max(0.0, y), fused32)\n\
         }\n\
         pub fn float_conversions(i: i16, u: u64, x: f32, y: f64) -> (u32, u64, u32, u64, i64, u64, i64, u64) {\n\
             let signed = saturating_i8(y);\n\
             let unsigned = saturating_u16(x);\n\
             (to_bits_f32(widen_f32(i)), to_bits_f64(widen_f64(i)),\n\
              to_bits_f32(nearest_f32(u)), to_bits_f64(nearest_f64(u)),\n\
              widen_i64(signed), widen_u64(unsigned), saturating_i64(x), saturating_u64(y))\n\
         }\n\
         pub fn integer_bits(x: i8, n: i8, y: u16, shift: u16, rotation: i64) -> (i64, u64, u64, u64, i64) {\n\
             let left = bit_shl(y, shift);\n\
             let flags = bit_xor(bit_or(bit_and(left, 255), 256), 3);\n\
             let tag: u32 = 2147483649;\n\
             (widen_i64(bit_shr(x, n)), widen_u64(flags), widen_u64(rotate_left(y, rotation)),\n\
              widen_u64(rotate_right(tag, 33)), widen_i64(~x))\n\
         }\n\
         copy struct NestedCallMarker {}\n\
         copy struct NestedCallBits { measurement: (f32, f64), tag: i8, marker: NestedCallMarker }\n\
         copy struct NestedCallRow { data: NestedCallBits, ready: bool }\n\
         fn nested_result(x: i64, y: f32, ready: bool) -> (NestedCallRow, ((), i16)) {\n\
             let data = NestedCallBits { tag: wrapping_i8(x), marker: NestedCallMarker {}, measurement: (y, widen_f64(y) + 0.5) };\n\
             if ready { return (NestedCallRow { ready: true, data: data }, ((), wrapping_i16(x))); };\n\
             (NestedCallRow { ready: false, data: data }, ((), wrapping_i16(wrapping_add(x, 1))))\n\
         }\n\
         pub fn nested_call_entry(x: i64, y: f32, ready: bool) -> (NestedCallRow, ((), i16), bool, i64) {\n\
             let (earlier, payload) = nested_result(x, y, ready);\n\
             let later = nested_result(wrapping_add(x, 1), y + 1.0, !ready);\n\
             let (later_row, _) = later;\n\
             let equal = earlier.data == later_row.data;\n\
             if earlier.ready { return (earlier, payload, equal, widen_i64(earlier.data.tag)); };\n\
             (earlier, payload, equal, widen_i64(later_row.data.tag))\n\
         }\n\
         pub fn product_inputs(a: u64, b: u64, c: u64, d: u64, row: NestedCallRow, sample: (i16, f32), delta: f64)\n\
             -> (NestedCallRow, (i16, f32), i64, f64, u64) {\n\
             let (tag, reading) = sample;\n\
             let signed = widen_i64(row.data.tag);\n\
             let mixed = if row.ready { wrapping_add(signed, widen_i64(tag)) }\n\
                 else { wrapping_sub(signed, widen_i64(tag)) };\n\
             let (_, wide) = row.data.measurement;\n\
             let scaled = (wide + delta) + widen_f64(reading);\n\
             let sum = wrapping_add(wrapping_add(a, b), wrapping_add(c, d));\n\
             (row, sample, mixed, scaled, sum)\n\
         }\n\
         pub fn product_caller(x: i64, y: f32, ready: bool) -> (NestedCallRow, (i16, f32), i64, f64, u64) {\n\
             let (row, _) = nested_result(x, y, ready);\n\
             let sample = (wrapping_i16(wrapping_add(x, 2)), y + 1.0);\n\
             if ready { return product_inputs(10, 20, 30, 40, row, sample, 1.5); };\n\
             product_inputs(1, 2, 3, 4, row, sample, -0.5)\n\
         }\n\
         fn adjust_sample(inout sample: f32, delta: f32) {\n\
             sample += delta;\n\
             sample *= 2.0;\n\
             sample -= 1.0;\n\
             sample /= 2.0;\n\
             sample %= 3.0;\n\
         }\n\
         pub fn compound_values(a: f64, b: f64, x: f32, choose: bool) -> (f64, f32, u64, i8) {\n\
             let mut wide = a;\n\
             wide += b;\n\
             wide -= 0.5;\n\
             wide *= 2.0;\n\
             wide /= 4.0;\n\
             wide %= 3.0;\n\
             let mut sample = x;\n\
             if choose { adjust_sample(inout sample, 1.25); } else { sample -= 0.25; };\n\
             let mut count: u64 = 6;\n\
             count += 4;\n\
             count *= 3;\n\
             count -= 1;\n\
             count /= 2;\n\
             count %= 6;\n\
             let mut signed: i8 = -9;\n\
             signed /= 2;\n\
             signed %= -3;\n\
             (wide, sample, count, signed)\n\
         }\n\
         pub fn overflowing_compound(a: u64, b: u64) -> u64 eff [Fail[ArithOverflow]] {\n\
             let mut value = a;\n\
             value += b;\n\
             value\n\
         }\n\
         pub fn tuple_match_native(x: i8, y: u16, ready: bool) -> u64 {\n\
             let pair = (x, (y, ready));\n\
             match pair {\n\
                 (-1, (0, true)) | (-2, (1, false)) => 100,\n\
                 (-8..=-4, (3..=7, true)) => 300,\n\
                 (0, (n, true)) | (1, (n, false)) => wrapping_add(200, widen_u64(n)),\n\
                 (_, (n, false)) => widen_u64(n),\n\
                 _ => { let (_, (n, _)) = pair; wrapping_add(1000, widen_u64(n)) },\n\
             }\n\
         }\n\
         struct NativePacket { value: u64 }\n\
         fn packet_value(sink p: NativePacket) -> u64 { p.value }\n\
         pub fn affine_branch(value: u64, consume: bool) -> u64 {\n\
             let p = NativePacket { value };\n\
             if consume { packet_value(sink p) } else { 1 }\n\
         }\n\
         pub fn short_circuit_fault() -> bool { false && 1 / 0 == 1 }\n\
         fn checked_product(a: i64, b: i64) -> Result[i64, i64] eff [Fail[ArithOverflow]] {\n\
             if a == 0 { Err(-1) } else { Ok(a * b) }\n\
         }\n\
         copy enum NestedPayload {\n\
             Empty,\n\
             Fields { inner: Option[Option[i64]], middle: i64, flag: Option[u8] }\n\
         }\n\
         fn nested_depth(value: Option[Option[i64]]) -> i64 {\n\
             match value { Some(Some(n)) => n, Some(None) => -1, None => -2 }\n\
         }\n\
         fn inspect_nested(value: NestedPayload) -> i64 {\n\
             match value {\n\
                 NestedPayload::Fields { inner: Some(Some(7)), middle, flag: None } => middle,\n\
                 NestedPayload::Fields { inner, middle, flag: Some(5) } => wrapping_add(nested_depth(inner), middle),\n\
                 NestedPayload::Fields { inner: _, middle: _, flag: _ } => -3,\n\
                 NestedPayload::Empty => -4,\n\
             }\n\
         }\n\
         pub fn nested_payloads(value: i64) -> (Option[Option[i64]], i64, i64, i64) {\n\
             let inner = Some(Some(value));\n\
             let a = inspect_nested(NestedPayload::Fields { middle: 19, inner, flag: None });\n\
             let b = inspect_nested(NestedPayload::Fields { inner, middle: 20, flag: Some(5) });\n\
             (inner, a, b, nested_depth(Some(None)))\n\
         }\n\
         pub fn handle_product(a: i64, b: i64) -> i64 {\n\
             handle Fail[ArithOverflow] in {\n\
                 match checked_product(a, b) { Ok(v) => wrapping_add(v, 1), Err(e) => e }\n\
             } with { return v => wrapping_mul(v, 2), raise(e, _) => -5, }\n\
         }\n\
         copy struct BorrowedRow { left: i64, right: i64 }\n\
         fn update_fields(inout a.{left}: BorrowedRow, inout b.{right}: BorrowedRow) {\n\
             a.left = wrapping_add(a.left, 3);\n\
             b.right = wrapping_add(b.right, 5);\n\
         }\n\
         fn bump_field(inout v: i64) { v = wrapping_add(v, 1); }\n\
         pub fn borrowed_fields(inout input: BorrowedRow, change: bool) -> (i64, i64, i64) {\n\
             let before = input;\n\
             if change { update_fields(inout input, inout input); };\n\
             let mut row = input;\n\
             bump_field(inout row.left);\n\
             input = BorrowedRow { right: row.left, left: row.right };\n\
             (before.left, input.left, input.right)\n\
         }\n\
         pub fn nested_arithmetic(a: i64, b: i64) -> i64 {\n\
             handle Fail[RuntimeError] in {\n\
                 handle Fail[ArithOverflow] in { a / b + 1 } with {\n\
                     return v => wrapping_add(v, 10), raise(e, _) => -1,\n\
                 }\n\
             } with { return v => v, raise(e, _) => -2, }\n\
         }\n\
         fn forwarded_divide(a: i64, b: i64) -> i64 eff [Fail[ArithOverflow], Fail[RuntimeError]] {\n\
             a / b\n\
         }\n\
         fn alternate_divide(a: i64, b: i64) -> i64 eff [Fail[ArithOverflow]] {\n\
             handle Fail[RuntimeError] in {\n\
                 wrapping_add(forwarded_divide(a, b), 5)\n\
             } with { return v => v, raise(_, _) => -8, }\n\
         }\n\
         pub fn forwarded_arithmetic(a: i64, b: i64, fallback: f64) -> f64 {\n\
             handle Fail[ArithOverflow] in {\n\
                 wrapping_mul(alternate_divide(a, b), 2)\n\
             } with { return v => nearest_f64(v) + 0.5, raise(_, _) => fallback, }\n\
         }\n\
         fn followed_by_increment(x: u64) -> u64 eff [Fail[ArithOverflow]] {\n\
             handle Fail[ArithOverflow] in { x + 2 } with {\n\
                 return v => v + 1, raise(_, _) => 7,\n\
             }\n\
         }\n\
         pub fn forwarded_return(x: u64, after: u64) -> (u64, u64) {\n\
             handle Fail[ArithOverflow] in {\n\
                 (wrapping_add(followed_by_increment(x), 1), after)\n\
             } with { return value => value, raise(_, _) => (99, 0), }\n\
         }\n\
         fn reject_if(n: u64, reject: bool) -> u64 eff [stop: Fail[u64]] {\n\
             if reject { stop.raise(n) } else { n }\n\
         }\n\
         pub fn labeled_failure(n: u64, reject: bool) -> u64 {\n\
             handle stop: Fail[u64] in { reject_if(n, reject) } with {\n\
                 return v => v, raise(error, _) => wrapping_add(error, 7),\n\
             }\n\
         }\n\
         linear effect NativeAsk { fn get(n: i64) -> i64; }\n\
         linear effect NativeSample { fn sample() -> i64; }\n\
         linear effect NestedSample { fn nested() -> i64; }\n\
         effect NativeStop { fn stop() -> i64; }\n\
         fn two_samples() -> i64 eff [NativeSample, Fail[ArithOverflow]] {\n\
             NativeSample::sample() + NativeSample::sample()\n\
         }\n\
         pub fn stateful_samples(seed: i64, delta: i64) -> i64 {\n\
             handle Fail[ArithOverflow] in {\n\
                 handle NativeSample state count = seed in { two_samples() } with {\n\
                     return (v, count) => v + count,\n\
                     sample(count, k) => k(count, wrapping_add(count, delta)),\n\
                 }\n\
             } with { return v => v, raise(e, _) => -99, }\n\
         }\n\
         pub fn resumed_sample(bias: i64) -> i64 {\n\
             handle NativeSample in { NativeSample::sample() } with {\n\
                 return v => wrapping_add(v, 5),\n\
                 sample(k) => { let again = k; wrapping_mul(again(bias), 2) },\n\
             }\n\
         }\n\
         pub fn shadowed_resume(prefer_first: bool) -> i64 {\n\
             handle NativeSample in { NativeSample::sample() } with {\n\
                 return value => wrapping_add(value, 100),\n\
                 sample(k) => {\n\
                     let v = handle NativeSample in {\n\
                         if prefer_first { 5 } else { 9 }\n\
                     } with { return k => k, sample(q) => q(999), };\n\
                     k(v)\n\
                 },\n\
             }\n\
         }\n\
         pub fn enclosing_resume(bias: i64) -> i64 {\n\
             handle NativeSample in {\n\
                 handle NestedSample in { NestedSample::nested() } with {\n\
                     return value => wrapping_add(value, 100),\n\
                     nested(k) => wrapping_add(k(NativeSample::sample()), bias),\n\
                 }\n\
             } with {\n\
                 return value => wrapping_mul(value, 2),\n\
                 sample(k) => k(3),\n\
             }\n\
         }\n\
         pub fn enclosing_resume_state(start: i64, step: i64) -> i64 {\n\
             handle NativeSample state total = start in {\n\
                 let first = handle NestedSample in { NestedSample::nested() } with {\n\
                     return value => wrapping_add(value, 100),\n\
                     nested(k) => k(NativeSample::sample()),\n\
                 };\n\
                 wrapping_add(first, NativeSample::sample())\n\
             } with {\n\
                 return (value, total) => wrapping_add(value, total),\n\
                 sample(total, k) => k(total, wrapping_add(total, step)),\n\
             }\n\
         }\n\
         pub fn enclosing_abandon(answer: i64) -> i64 {\n\
             handle NativeStop in {\n\
                 let skipped = handle NativeSample in { NativeStop::stop() } with {\n\
                     return value => wrapping_add(value, 200),\n\
                     sample(k) => k(9),\n\
                 };\n\
                 wrapping_add(skipped, NativeStop::stop())\n\
             } with {\n\
                 return value => wrapping_add(value, 100),\n\
                 stop(k) => answer,\n\
             }\n\
         }\n\
         pub fn shared_handler_locals(initial: i64, delta: i64) -> i64 {\n\
             let mut x = initial;\n\
             let mut y = 2;\n\
             let result = handle NativeSample in {\n\
                 x = 40;\n\
                 let got = NativeSample::sample();\n\
                 y = wrapping_add(y, got);\n\
                 got\n\
             } with {\n\
                 return value => wrapping_add(value, x),\n\
                 sample(k) => { x = wrapping_add(x, delta); k(x) },\n\
             };\n\
             wrapping_add(wrapping_mul(x, 1000), wrapping_add(wrapping_mul(y, 100), result))\n\
         }\n\
         fn widened_add_one(x: i64) -> i64 { wrapping_add(x, 1) }\n\
         fn widened_sub_four(x: i64) -> i64 { wrapping_sub(x, 4) }\n\
         fn apply_widened_native(sink f: fn @copy(i64) -> i64 eff [NativeSample], x: i64) -> i64 eff [NativeSample] {\n\
             wrapping_add(f(x), NativeSample::sample())\n\
         }\n\
         fn forward_widened_native(sink f: fn @copy(i64) -> i64 eff [NativeSample], x: i64) -> i64 eff [NativeSample] {\n\
             let alias = f;\n\
             apply_widened_native(sink alias, x)\n\
         }\n\
         pub fn widened_native(value: i64) -> i64 {\n\
             handle NativeSample in {\n\
                 let first = forward_widened_native(widened_add_one, value);\n\
                 let second = forward_widened_native(widened_sub_four, value);\n\
                 wrapping_add(first, wrapping_mul(second, 100))\n\
             } with { return v => v, sample(k) => k(3), }\n\
         }\n\
         pub fn decline_unproved_widened(change: bool) -> i64 {\n\
             handle NativeSample in {\n\
                 let mut target = widened_add_one;\n\
                 if change { target = widened_sub_four; };\n\
                 forward_widened_native(sink target, 42)\n\
             } with { return v => v, sample(k) => k(3), }\n\
         }\n\
         fn invoke_failing_item(sink f: fn(u64) -> u64 eff [Fail[u64]], n: u64) -> u64 eff [Fail[u64]] { f(n) }\n\
         fn failing_item(n: u64) -> u64 eff [Fail[u64]] {\n\
             if n == 0 { Fail::raise(17) } else { invoke_failing_item(failing_item, wrapping_sub(n, 1)) }\n\
         }\n\
         pub fn decline_recursive_failing_item(n: u64) -> u64 {\n\
             handle Fail[u64] in { failing_item(n) } with { return v => v, raise(error, _) => error, }\n\
         }\n\
         pub fn resumed_branch(bias: i64) -> i64 {\n\
             handle NativeSample in {\n\
                 let x = NativeSample::sample();\n\
                 if x > 0 { wrapping_add(x, 1) } else { wrapping_sub(x, 3) }\n\
             } with {\n\
                 return v => wrapping_add(v, 5),\n\
                 sample(k) => { let again = k; wrapping_mul(again(bias), 2) },\n\
             }\n\
         }\n\
         fn ask_pair(x: i64) -> i64 eff [NativeAsk] {\n\
             wrapping_add(NativeAsk::get(x), NativeAsk::get(0))\n\
         }\n\
         pub fn handled_ask(x: i64, bias: i64) -> i64 {\n\
             handle NativeAsk in { ask_pair(x) } with {\n\
                 return v => wrapping_add(v, 1),\n\
                 get(n, k) => if n == 0 { k(bias) } else { k(wrapping_mul(n, bias)) },\n\
             }\n\
         }\n\
         effect NativeLabel { fn send(value: u64) -> u64; }\n\
         fn implicit_label(value: u64) -> u64 eff [NativeLabel] { NativeLabel::send(value) }\n\
         pub fn nested_handler_labels() -> u64 {\n\
             handle outer: NativeLabel in {\n\
                 let before = implicit_label(7);\n\
                 let inside = handle inner: NativeLabel in { implicit_label(7) } with {\n\
                     return v => v, send(v, k) => k(wrapping_add(v, 10)),\n\
                 };\n\
                 wrapping_add(wrapping_add(before, inside), implicit_label(7))\n\
             } with { return v => v, send(v, k) => k(wrapping_add(v, 1)), }\n\
         }\n\
         pub fn decline_explicit_handler_label() -> u64 {\n\
             handle outer: NativeLabel in {\n\
                 handle inner: NativeLabel in { outer.send(7) } with {\n\
                     return v => v, send(v, k) => k(wrapping_add(v, 10)),\n\
                 }\n\
             } with { return v => v, send(v, k) => k(wrapping_add(v, 1)), }\n\
         }\n\
         copy struct NativeRecord { head: i8, tail: (u16, bool) }\n\
         pub fn record_match_native(x: i8, y: u16, ready: bool) -> u64 {\n\
             let row = NativeRecord { head: x, tail: (y, ready) };\n\
             match row {\n\
                 NativeRecord { tail: (7, true), head: -3..=-1 } => 100,\n\
                 NativeRecord { head: 0, tail: (n, false) } => widen_u64(n),\n\
                 NativeRecord { head: _, tail: (n, _) } => wrapping_add(1000, widen_u64(n)),\n\
             }\n\
         }\n\
         copy enum NativeChoice { Empty, Number(i8, bool), Sample { raw: f32, count: u64 } }\n\
         pub fn enum_packer(pick: u64, tag: i8, raw: f32, ready: bool) -> NativeChoice {\n\
             if pick == 0 { return NativeChoice::Number(tag, ready); };\n\
             if pick == 1 { return NativeChoice::Sample { count: 9, raw: raw }; };\n\
             NativeChoice::Empty\n\
         }\n\
         pub fn enum_reader(value: NativeChoice) -> u64 {\n\
             match value {\n\
                 NativeChoice::Number(-1, true) => 100,\n\
                 NativeChoice::Number(-8..=-4, true) => 101,\n\
                 NativeChoice::Number(tag, ready) => if ready { wrapping_u64(tag) } else { 200 },\n\
                 NativeChoice::Sample { count: n, raw: x } => wrapping_add(n, widen_u64(to_bits_f32(x))),\n\
                 NativeChoice::Empty => 300,\n\
             }\n\
         }\n\
         copy enum NativeArgs { Fields(i8, f32, bool) }\n\
         pub fn enum_pipeline(pick: u64, tag: i8, raw: f32, ready: bool) -> u64 {\n\
             let NativeArgs::Fields(tag, raw, ready) = NativeArgs::Fields(tag, raw, ready);\n\
             enum_reader(enum_packer(pick, tag, raw, ready))\n\
         }\n\
         fn forwarded_source(tag: i8, sample: f32) -> CallFields {\n\
             CallFields { tag: tag, sample: sample, active: true }\n\
         }\n\
         copy struct NativePair[A: mod copy, B: mod copy] { left: A, right: B }\n\
         fn native_pair_values(pair: NativePair[i8, f32]) -> (i8, f32) {\n\
             let NativePair { right, left } = pair;\n\
             (left, right)\n\
         }\n\
         fn forwarded_update(row: CallFields) -> CallFields {\n\
             let CallFields { active: enabled, tag, sample } = row;\n\
             let pair: NativePair[i8, f32] = NativePair { right: sample, left: tag };\n\
             let (prior, raw) = native_pair_values(pair);\n\
             CallFields { tag: wrapping_add(prior, 1), sample: raw + 1.0, active: !enabled }\n\
         }\n\
         fn forwarded_fields(a: CallFields, b: CallFields, prior: CallFields) -> (i64, f32, i64, f32, bool) {\n\
             let same = a.tag == b.tag && to_bits_f32(a.sample) == to_bits_f32(b.sample) && a.active == b.active;\n\
             (widen_i64(a.tag), a.sample, widen_i64(prior.tag), prior.sample, same && prior.active && !a.active)\n\
         }\n\
         pub fn forwarded_results(tag: i8, sample: f32) -> (i64, f32, i64, f32, bool) {\n\
             let prior = forwarded_source(tag, sample);\n\
             let alias = prior;\n\
             let updated = forwarded_update(alias);\n\
             forwarded_fields(updated, updated, prior)\n\
         }\n\
         fn scalar_option(tag: i8, present: bool) -> Option[i8] {\n\
             if present { return Option::Some(tag); }\n\
             Option::None\n\
         }\n\
         fn scalar_result(sample: f32, tag: i8) -> Result[f32, i16] {\n\
             if tag < 0 { return Result::Err(widen_i16(tag)); }\n\
             Result::Ok(sample)\n\
         }\n\
         pub fn generic_enum_pipeline(outcome: bool, sample: f32, tag: i8) -> u64 {\n\
             let option = scalar_option(tag, outcome);\n\
             let value = match option { Option::Some(n) => n, Option::None => 1 };\n\
             match scalar_result(sample, value) {\n\
                 Result::Ok(x) => widen_u64(to_bits_f32(x)),\n\
                 Result::Err(n) => wrapping_u64(n),\n\
             }\n\
         }\n\
         pub fn aggregate_join(swap: bool, x: i16, y: i16, sample: f32) -> (i16, f32, i16, u64) {\n\
             let selected: ((i16, f32), Option[i16]) = if swap {\n\
                 ((y, sample), Option::Some(x))\n\
             } else {\n\
                 let option: Option[i16] = if sample == 0.0 { Option::None } else { Option::Some(y) };\n\
                 ((x, sample), option)\n\
             };\n\
             let ((a, b), option) = selected;\n\
             let result: (i16, u64) = match option {\n\
                 Option::Some(n) => (n, 17),\n\
                 Option::None => (0, 9),\n\
             };\n\
             let (c, marker) = result;\n\
             (a, b, c, marker)\n\
         }\n\
         fn enum_plain_route(present: bool, tag: i8) -> u64 {\n\
             let option: Option[i8] = if present { Option::Some(tag) } else { Option::None };\n\
             match option { Option::None => 17, Option::Some(n) => wrapping_u64(n) }\n\
         }\n\
         fn enum_literal_route(present: bool, tag: i8) -> u64 {\n\
             let option: Option[i8] = if present { Option::Some(tag) } else { Option::None };\n\
             match option {\n\
                 Option::Some(-1) => 23,\n\
                 Option::Some(n) => wrapping_u64(n),\n\
                 Option::None => 29,\n\
             }\n\
         }\n\
         fn enum_observed_route(inout seen: u64, present: bool, tag: i8) -> u64 {\n\
             let observed: Option[i8] = if present { Option::Some(tag) } else { Option::None };\n\
             seen = wrapping_add(seen, 1);\n\
             match observed { Option::None => 39, Option::Some(n) => wrapping_u64(n) }\n\
         }\n\
         fn enum_direct_route(tag: i8) -> u64 {\n\
             match Option::Some(tag) { Option::None => 31, Option::Some(n) => wrapping_u64(n) }\n\
         }\n\
         pub fn enum_routes(inout seen: u64, present: bool, tag: i8) -> (u64, u64, u64, u64) {\n\
             (enum_direct_route(tag), enum_plain_route(present, tag),\n\
              enum_literal_route(present, tag), enum_observed_route(inout seen, present, tag))\n\
         }\n\
         copy struct NumericPayload { signed: i16, factor: f32 }\n\
         fn payload_option(signed: i16) -> Option[(NumericPayload, i8)] {\n\
             let offset: i8 = -3;\n\
             Some((NumericPayload { factor: 1.5, signed }, offset))\n\
         }\n\
         pub fn product_payload(signed: i16) -> i64 {\n\
             match payload_option(signed) {\n\
                 Some((NumericPayload { signed: value, factor }, offset)) => {\n\
                     if factor == 1.5 { wrapping_add(widen_i64(value), widen_i64(offset)) } else { 7 }\n\
                 },\n\
                 None => 0,\n\
             }\n\
         }\n\
         pub fn bound_product_payload(signed: i16) -> i64 {\n\
             match payload_option(signed) {\n\
                 Some(pair) => {\n\
                     let (record, offset) = pair;\n\
                     if record.factor == 1.5 { wrapping_add(widen_i64(record.signed), widen_i64(offset)) } else { 7 }\n\
                 },\n\
                 None => 0,\n\
             }\n\
         }\n\
         fn wide_math(lhs: u128, rhs: u128) -> u128 {\n\
             wrapping_sub(wrapping_add(lhs, rhs), 1)\n\
         }\n\
         pub fn wide_flow(a: u64, b: u64) -> u64 {\n\
             match wide_math(widen_u128(a), widen_u128(b)) {\n\
                 0 => 17,\n\
                 18446744073709551616 => 23,\n\
                 340282366920938463463374607431768211455 => 37,\n\
                 _ => 44,\n\
             }\n\
         }\n\
         pub fn wide_signed(a: i8, b: i64) -> bool {\n\
             wrapping_add(widen_i128(a), widen_i128(b)) == -9223372036854775936\n\
         }\n\
         pub fn decline_wide_result() -> i128 {\n\
             -170141183460469231731687303715884105728\n\
         }\n\
         pub fn decline_wide_parameter(value: u128) -> bool { value == 0 }\n\
         fn closure_offset(sink amount: i64) -> fn @copy(i64) -> i64 eff [Fail[ArithOverflow]] {\n\
             |x| x + amount\n\
         }\n\
         fn closure_compose(\n\
             sink first: fn @copy(i64) -> i64 eff [Fail[ArithOverflow]],\n\
             sink second: fn @copy(i64) -> i64 eff [Fail[ArithOverflow]],\n\
         ) -> fn @copy(i64) -> i64 eff [Fail[ArithOverflow]] {\n\
             |x| first(second(x))\n\
         }\n\
         pub fn captured_calls(a: i64, b: i64, x: i64) -> i64 {\n\
             handle Fail[ArithOverflow] in {\n\
                 let transform = closure_compose(closure_offset(a), closure_offset(b));\n\
                 transform(x)\n\
             } with {\n\
                 return value => value,\n\
                 raise(overflow, resume) => -1,\n\
             }\n\
         }\n\
         pub fn decline_capture_escape(a: i64) -> fn @copy(i64) -> i64 eff [Fail[ArithOverflow]] {\n\
             closure_offset(a)\n\
         }\n\
         pub fn decline_local_copy_escape(amount: u64) -> fn @copy(u64) -> u64 {\n\
             let callback = |x: u64| wrapping_add(x, amount);\n\
             callback\n\
         }\n\
         linear effect NativeTypedTell[T] { fn tell(sink payload: T) -> i64; }\n\
         pub fn typed_scope_shadow(input: i64) -> i64 {\n\
             handle NativeTypedTell[i64] in {\n\
                 let inside = handle NativeTypedTell[i64] in { NativeTypedTell::tell[i64](3) } with {\n\
                     return value => value,\n\
                     tell(value, resume) => resume(wrapping_add(value, 100)),\n\
                 };\n\
                 wrapping_add(inside, NativeTypedTell::tell[i64](input))\n\
             } with {\n\
                 return value => value,\n\
                 tell(value, resume) => resume(wrapping_mul(value, 2)),\n\
             }\n\
         }\n\
         pub fn decline_typed_scope_alias(input: i64) -> i64 {\n\
             handle NativeTypedTell[i64] in { NativeTypedTell::tell[i64](input) } with {\n\
                 return value => value,\n\
                 tell(value, resume) => { let saved = resume; saved(value) },\n\
             }\n\
         }\n\
         pub fn decline_scoped_without_provenance(\n\
             f: fn @copy(i64) -> i64 eff [Fail[ArithOverflow], NativeSample], x: i64\n\
         ) -> i64 eff [Fail[ArithOverflow], NativeSample] {\n\
             f(x)\n\
         }\n\
         copy struct RegionPair { left: i64, right: i64 }\n\
         pub fn region_sequence_f32(x: f32, y: f32) -> f32 {\n\
             region r(cap = 64) {\n\
                 let mut a = r.seq[f32]();\n\
                 a.push(x);\n\
                 let ok = a.try_set(0, y);\n\
                 let mut b = r.seq[f32]();\n\
                 b.push(x);\n\
                 a.push(x);\n\
                 a.try_get(0).unwrap_or(x)\n\
             }\n\
         }\n\
         pub fn region_sequence_f64(x: f64, y: f64) -> f64 {\n\
             region r(cap = 64) {\n\
                 let mut a = r.seq[f64]();\n\
                 a.push(x);\n\
                 let ok = a.try_set(0, y);\n\
                 let mut b = r.seq[f64]();\n\
                 b.push(x);\n\
                 a.push(x);\n\
                 a.try_get(0).unwrap_or(x)\n\
             }\n\
         }\n\
         pub fn region_sequence_growth() -> u64 {\n\
             region r(cap = 32) {\n\
                 let mut work = r.seq[u32]();\n\
                 work.push(1u32);\n\
                 work.push(2u32);\n\
                 work.push(3u32);\n\
                 work.push(4u32);\n\
                 work.push(5u32);\n\
                 r.used()\n\
             }\n\
         }\n\
         pub fn region_sequence_wide_relocation() -> u64 {\n\
             region r(cap = 64) {\n\
                 let mut a = r.seq[u128]();\n\
                 a.push(123456789123456789123456789u128);\n\
                 let mut b = r.seq[u8]();\n\
                 b.push(5u8);\n\
                 a.push(9u128);\n\
                 match a.try_get(0) {\n\
                     Some(x) => match x { 123456789123456789123456789u128 => r.used(), _ => 0u64 },\n\
                     None => 0u64,\n\
                 }\n\
             }\n\
         }\n\
         pub fn region_sequence_rollback() -> u64 {\n\
             region r(cap = 7) {\n\
                 let mut a = r.seq[u8]();\n\
                 a.push(1u8);\n\
                 if a.try_reserve_exact(7) { 0u64 } else {\n\
                     a.reserve_exact(6);\n\
                     a.clear();\n\
                     a.push(2u8);\n\
                     r.used()\n\
                 }\n\
             }\n\
         }\n\
         pub fn region_sequence_mixed() -> u64 {\n\
             region r(cap = 18) {\n\
                 let mut a = r.seq[u8]();\n\
                 a.push(7u8);\n\
                 let x = r.box(6u64);\n\
                 a.push(5u8);\n\
                 r.used() +% *x +% (a.try_get(0).unwrap_or(0u8) :> u64)\n\
             }\n\
         }\n\
         copy struct Triple { a: u64, b: u64, c: u64 }\n\
         pub fn region_sequence_product() -> u64 {\n\
             region r(cap = 104) {\n\
                 let mut a = r.seq[Triple]();\n\
                 a.push(Triple { a: 5u64, b: 7u64, c: 11u64 });\n\
                 let mut b = r.seq[u8]();\n\
                 b.push(1u8);\n\
                 a.push(Triple { a: 2u64, b: 4u64, c: 6u64 });\n\
                 let miss = a.try_set(9, Triple { a: 0u64, b: 0u64, c: 0u64 });\n\
                 let hit = a.try_set(1, Triple { a: 3u64, b: 9u64, c: 15u64 });\n\
                 match a.pop() {\n\
                     Some(t) => if miss || !hit { 0u64 } else { r.used() +% t.b +% match a.try_get(0) { Some(first) => first.b, None => 0u64 } },\n\
                     None => 0u64,\n\
                 }\n\
             }\n\
         }\n\
         pub fn region_sequence_record_limit() -> u64 {\n\
             region r(cap = 1048577) {\n\
                 for i in 0..1048576u64 {\n\
                     let mut a = r.seq[u8]();\n\
                     a.push(i as% u8);\n\
                 }\n\
                 let mut b = r.seq[u8]();\n\
                 if b.try_reserve_exact(1) { 0u64 } else { r.used() }\n\
             }\n\
         }\n\
         pub fn region_sequence_early() -> u64 {\n\
             let used = region r(cap = 8192) {\n\
                 let mut a = r.seq[u32]();\n\
                 a.push(42u32);\n\
                 if a.len() == 1 { return r.used(); }\n\
                 0u64\n\
             };\n\
             used +% 1u64\n\
         }\n\
         fn append_countdown[r: Region](inout work: RegionSeq[r, u32], n: u32) -> u64 eff [r: Region] {\n\
             if n == 0u32 { return work.len(); }\n\
             work.push(n);\n\
             append_countdown[r: Region](inout work, n -% 1u32)\n\
         }\n\
         pub fn region_sequence_recursive() -> u64 {\n\
             region r(cap = 32) {\n\
                 let mut a = r.seq[u32]();\n\
                 let count = append_countdown[r: Region](inout a, 8u32);\n\
                 r.used() +% count +% (a.try_get(0).unwrap_or(0u32) :> u64)\n\
             }\n\
         }\n\
         pub fn region_sequence_indexed() -> u64 {\n\
             region r(cap = 106) {\n\
                 let mut a = r.seq[u8]();\n\
                 a.push(5u8);\n\
                 let items = r.slice(1u64, 2u64);\n\
                 let slots = r.slots(40u64, 3u64);\n\
                 r.set(items, r.get(slots));\n\
                 a.push(6u8);\n\
                 r.used() +% r.get(r.at(items, 0u64)) +% (a.try_get(0).unwrap_or(0u8) :> u64)\n\
             }\n\
         }\n\
         pub fn region_sequence_marks() -> u64 {\n\
             region r(cap = 16) {\n\
                 let m = r.checkpoint();\n\
                 let _ = r.box(99u64);\n\
                 r.rewind(sink m);\n\
                 let mut a = r.seq[u32]();\n\
                 a.push(42u32);\n\
                 let _ = a;\n\
                 let k = r.checkpoint();\n\
                 let _ = r.box(99u64);\n\
                 r.commit(sink k);\n\
                 r.used()\n\
             }\n\
         }\n\
         pub fn region_sequence_default() -> u64 {\n\
             region r {\n\
                 let mut a = r.seq[u8]();\n\
                 a.reserve_exact(8192);\n\
                 let x = r.box(10u64);\n\
                 a.push(22u8);\n\
                 r.used() +% *x\n\
             }\n\
         }\n\
         pub fn region_sequence_large() -> u64 {\n\
             region r(cap = 4194304) {\n\
                 let mut a = r.seq[u8]();\n\
                 a.reserve_exact(4194304);\n\
                 a.push(1u8);\n\
                 r.used()\n\
             }\n\
         }\n\
         pub fn region_storage(extra: bool) -> u64 {\n\
             region r(128) {\n\
                 let a = r.box(());\n\
                 let b = r.box(());\n\
                 let stored = r.box(RegionPair { left: 9, right: 12 });\n\
                 r.set(stored, RegionPair { left: 31, right: 17 });\n\
                 if extra { let _ = r.box((7, 8)); };\n\
                 let got = r.get(stored);\n\
                 if a == b || got.left != 31 || got.right != 17 { 0 } else { r.used() }\n\
             }\n\
         }\n\
         pub fn decline_region_capacity(extra: bool) -> bool {\n\
             region r(8) {\n\
                 let a = r.box(());\n\
                 if extra { let b = r.box(()); a == b } else { false }\n\
             }\n\
         }\n\
         pub fn region_timeline_reuse() -> u64 {\n\
             region r(16) {\n\
                 let m = r.checkpoint();\n\
                 let _ = r.box((1u64, 2u64));\n\
                 r.rewind(sink m);\n\
                 let b = r.box((11u64, 12u64));\n\
                 let (left, right) = r.get(b);\n\
                 wrapping_add(r.used(), wrapping_add(left, right))\n\
             }\n\
         }\n\
         fn ambient_box(value: u64) -> RegionBox[r, u64] eff [r: Region] { r.box(value) }\n\
         fn ambient_forward(value: u64) -> RegionBox[r, u64] eff [r: Region] { ambient_box(value) }\n\
         fn ambient_inner_box(value: u64) -> RegionBox[q, u64] eff [q: Region] { q.box(value) }\n\
         pub fn ambient_region_calls() -> u64 {\n\
             region r(32) {\n\
                 let first = ambient_box(5);\n\
                 let second = ambient_box(9);\n\
                 let own = r.box(13u64);\n\
                 let inner = region q(8) {\n\
                     let external = ambient_forward(17);\n\
                     let local = ambient_inner_box(11);\n\
                     wrapping_add(wrapping_add(r.get(external), q.get(local)), q.used())\n\
                 };\n\
                 let values = wrapping_add(r.get(first), wrapping_add(r.get(second), r.get(own)));\n\
                 if first == second { 0 } else { wrapping_add(r.used(), wrapping_add(values, inner)) }\n\
             }\n\
         }\n\
         pub fn decline_ambient_capacity() -> u64 {\n\
             region r(8) {\n\
                 let first = ambient_box(5);\n\
                 let second = ambient_box(9);\n\
                 wrapping_add(r.get(first), r.get(second))\n\
             }\n\
         }\n\
         pub fn constant_time_equal(x: u64, y: u64) -> bool eff [ConstTime] {\n\
             wrapping_sub(x, y) == 0\n\
         }\n\
         pub fn decline_consttime_divide(x: u64) -> u64 eff [ConstTime] { x / 3 }\n\
         fn unsupported(x: u64) -> u64 {\n\
             let value: Option[(u64, String)] = Option::Some((x, \"payload\"));\n\
             match value { Option::Some(_) => 7, _ => 9 }\n\
         }\n\
         pub fn decline(x: u64) -> u64 { unsupported(x) }\n",
    )
    .unwrap();
    let object = dir.join("native-scalar.o");
    let compile_with = |arguments: &[&'static str]| {
        let mut args = vec!["stage2-native", "native-scalar", "/out/native-scalar.o"];
        args.extend_from_slice(arguments);
        native
            .prepared
            .run(&Ctx {
                args,
                dirs: vec![(dir.into(), ".".into()), (dir.into(), "/out".into())],
                fuel: Some(u64::MAX),
                diag_base: Some(object.clone()),
                ..Ctx::default()
            })
            .expect("Stage 2 native object request")
    };
    let compile = |entry| compile_with(&[entry]);
    assert_eq!(
        compile("mix"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let leaf = dir.join("native-mix.o");
    std::fs::rename(&object, &leaf).unwrap();
    assert_eq!(
        compile("choose"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let branch = dir.join("native-choose.o");
    std::fs::rename(&object, &branch).unwrap();
    assert_eq!(
        compile("calls"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let bytes = std::fs::read(&object).unwrap();
    let file = object::File::parse(bytes.as_slice()).unwrap();
    assert_eq!(file.format(), object::BinaryFormat::Elf);
    assert!(file.symbol_by_name("calls").unwrap().is_global());
    for name in ["twist", "factorial"] {
        let symbol = file.symbol_by_name(name).unwrap();
        assert!(symbol.is_definition() && !symbol.is_global());
    }
    assert_eq!(
        file.section_by_name(".text").unwrap().relocations().count(),
        4
    );
    let calls = dir.join("native-calls.o");
    std::fs::rename(&object, &calls).unwrap();
    assert_eq!(
        compile_with(&["calls", "--target", "aarch64-unknown-linux-gnu"]),
        0
    );
    let arm_bytes = std::fs::read(&object).unwrap();
    let arm = object::File::parse(arm_bytes.as_slice()).unwrap();
    assert_eq!(arm.architecture(), object::Architecture::Aarch64);
    let text = arm.section_by_name(".text").unwrap();
    assert_eq!(text.align(), 4);
    assert_eq!(text.relocations().count(), 4);
    assert!(text.relocations().all(|(_, relocation)| relocation.flags()
        == object::RelocationFlags::Elf {
            r_type: object::elf::R_AARCH64_CALL26
        }));
    assert_eq!(
        compile_with(&["mixed_stack_call", "--target", "aarch64-unknown-linux-gnu"]),
        0
    );
    assert_eq!(
        compile_with(&["calls", "--target", "x86_64-apple-darwin"]),
        0
    );
    let mac_bytes = std::fs::read(&object).unwrap();
    let mac = object::File::parse(mac_bytes.as_slice()).unwrap();
    assert_eq!(mac.format(), object::BinaryFormat::MachO);
    assert_eq!(mac.architecture(), object::Architecture::X86_64);
    assert!(mac.symbol_by_name("_calls").unwrap().is_global());
    let text = mac.section_by_name("__text").unwrap();
    assert_eq!(text.relocations().count(), 4);
    assert!(text.relocations().all(|(_, reloc)| matches!(
        reloc.flags(),
        object::RelocationFlags::MachO {
            r_type: object::macho::X86_64_RELOC_BRANCH,
            r_pcrel: true,
            ..
        }
    )));
    let arm_target = "aarch64-apple-darwin";
    assert_eq!(compile_with(&["calls", "--target", arm_target]), 0);
    let mac_bytes = std::fs::read(&object).unwrap();
    let mac = object::File::parse(mac_bytes.as_slice()).unwrap();
    assert_eq!(mac.format(), object::BinaryFormat::MachO);
    assert_eq!(mac.architecture(), object::Architecture::Aarch64);
    assert!(mac.symbol_by_name("_calls").unwrap().is_global());
    let text = mac.section_by_name("__text").unwrap();
    assert_eq!(text.align(), 4);
    assert_eq!(text.relocations().count(), 4);
    assert!(text.relocations().all(|(_, reloc)| matches!(
        reloc.flags(),
        object::RelocationFlags::MachO {
            r_type: object::macho::ARM64_RELOC_BRANCH26,
            r_pcrel: true,
            r_length: 2,
        }
    )));
    assert_eq!(
        compile_with(&["mixed_stack_call", "--target", arm_target]),
        0
    );
    assert_eq!(compile_with(&["mixed_stack", "--target", arm_target]), 0);
    assert_eq!(compile_with(&["add_one", "--target", arm_target]), 0);
    let mac_bytes = std::fs::read(&object).unwrap();
    let mac = object::File::parse(mac_bytes.as_slice()).unwrap();
    let text = mac.section_by_name("__text").unwrap();
    for (kind, pc_relative) in [
        (object::macho::ARM64_RELOC_GOT_LOAD_PAGE21, true),
        (object::macho::ARM64_RELOC_GOT_LOAD_PAGEOFF12, false),
    ] {
        assert!(text.relocations().any(|(_, reloc)| {
            reloc.flags()
                == object::RelocationFlags::MachO {
                    r_type: kind,
                    r_pcrel: pc_relative,
                    r_length: 2,
                }
        }));
    }
    let windows_target = "x86_64-pc-windows-msvc";
    assert_eq!(compile_with(&["calls", "--target", windows_target]), 0);
    let coff_bytes = std::fs::read(&object).unwrap();
    let coff = object::File::parse(coff_bytes.as_slice()).unwrap();
    assert_eq!(coff.format(), object::BinaryFormat::Coff);
    assert_eq!(coff.architecture(), object::Architecture::X86_64);
    assert!(coff.symbol_by_name("calls").unwrap().is_global());
    let text = coff.section_by_name(".text").unwrap();
    assert_eq!(text.relocations().count(), 4);
    assert!(text.relocations().all(|(_, reloc)| reloc.flags()
        == object::RelocationFlags::Coff {
            typ: object::pe::IMAGE_REL_AMD64_REL32
        }));
    let pdata = coff.section_by_name(".pdata").unwrap();
    assert_eq!(pdata.relocations().count(), 6);
    assert!(pdata.relocations().all(|(_, reloc)| reloc.flags()
        == object::RelocationFlags::Coff {
            typ: object::pe::IMAGE_REL_AMD64_ADDR32NB
        }));
    assert!(coff.section_by_name(".xdata").unwrap().size() > 0);
    assert_eq!(
        compile_with(&["mixed_stack_call", "--target", windows_target]),
        0
    );
    assert_eq!(
        compile_with(&["apply_callback", "--target", windows_target]),
        0
    );
    assert_eq!(
        compile("stack_args"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let stack = dir.join("native-stack-args.o");
    std::fs::rename(&object, &stack).unwrap();
    assert_eq!(
        compile("select_signed"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let signed = dir.join("native-signed.o");
    std::fs::rename(&object, &signed).unwrap();
    assert_eq!(
        compile("mutate"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let mutable = dir.join("native-mutable.o");
    std::fs::rename(&object, &mutable).unwrap();
    assert_eq!(
        compile("sum_odd"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let loop_object = dir.join("native-loop.o");
    std::fs::rename(&object, &loop_object).unwrap();
    assert_eq!(
        compile("range_score"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let range_object = dir.join("native-range.o");
    std::fs::rename(&object, &range_object).unwrap();
    assert_eq!(
        compile("bit_truth"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let bool_object = dir.join("native-bool.o");
    std::fs::rename(&object, &bool_object).unwrap();
    assert_eq!(
        compile("mixed_narrow"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let narrow_object = dir.join("native-narrow.o");
    std::fs::rename(&object, &narrow_object).unwrap();
    assert_eq!(
        compile("match_score"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let match_object = dir.join("native-match.o");
    std::fs::rename(&object, &match_object).unwrap();
    assert_eq!(
        compile("integer_ops"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let integer_object = dir.join("native-integer.o");
    std::fs::rename(&object, &integer_object).unwrap();
    assert_eq!(
        compile("proven_arithmetic"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let arithmetic_object = dir.join("native-checked-arithmetic.o");
    std::fs::rename(&object, &arithmetic_object).unwrap();
    assert_eq!(
        compile("factored_bounds"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let bounds_object = dir.join("native-bounds.o");
    std::fs::rename(&object, &bounds_object).unwrap();
    assert_eq!(
        compile("guarded_division"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let guarded_object = dir.join("native-guarded-division.o");
    std::fs::rename(&object, &guarded_object).unwrap();
    assert_eq!(
        compile("apply_callback"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let callback_object = dir.join("native-callback.o");
    std::fs::rename(&object, &callback_object).unwrap();
    assert_eq!(
        compile("normal_handler"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let handler_object = dir.join("native-normal-handler.o");
    std::fs::rename(&object, &handler_object).unwrap();
    assert_eq!(
        compile("captured_handler"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let captured_handler_object = dir.join("native-captured-handler.o");
    std::fs::rename(&object, &captured_handler_object).unwrap();
    assert_eq!(
        compile("handled_exits"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let handled_exits_object = dir.join("native-handled-exits.o");
    std::fs::rename(&object, &handled_exits_object).unwrap();
    let mut additional_objects = Vec::new();
    for entry in [
        "caught_product",
        "factorial_pair",
        "wrap_factorial",
        "caught_division",
        "checked_branch",
        "caught_factorial",
        "changed_result",
        "tried_result",
        "captured_fault",
        "affine_branch",
        "short_circuit_fault",
        "nested_arithmetic",
        "forwarded_arithmetic",
        "forwarded_return",
        "handled_ask",
        "nested_handler_labels",
        "resumed_sample",
        "shadowed_resume",
        "enclosing_resume",
        "enclosing_resume_state",
        "enclosing_abandon",
        "shared_handler_locals",
        "widened_native",
        "resumed_branch",
        "stateful_samples",
        "labeled_failure",
        "mixed_stack_call",
        "borrowed_fields",
        "handle_product",
        "nested_payloads",
        "product_payload",
        "bound_product_payload",
        "wide_flow",
        "wide_signed",
        "captured_calls",
        "typed_scope_shadow",
        "region_sequence_f32",
        "region_sequence_f64",
        "region_sequence_growth",
        "region_sequence_wide_relocation",
        "region_sequence_rollback",
        "region_sequence_mixed",
        "region_sequence_product",
        "region_sequence_record_limit",
        "region_sequence_early",
        "region_sequence_recursive",
        "region_sequence_indexed",
        "region_sequence_marks",
        "region_sequence_default",
        "region_sequence_large",
        "region_storage",
        "region_timeline_reuse",
        "ambient_region_calls",
        "constant_time_equal",
    ] {
        assert_eq!(
            compile(entry),
            0,
            "{:?}",
            read_stage2_sidecar_notes(&object)
        );
        let path = dir.join(format!("native-{entry}.o"));
        std::fs::rename(&object, &path).unwrap();
        additional_objects.push(path);
    }
    assert_eq!(
        compile("floating_call"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let float_object = dir.join("native-float.o");
    std::fs::rename(&object, &float_object).unwrap();
    assert_eq!(
        compile("procedure_value"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let procedure_object = dir.join("native-procedure.o");
    std::fs::rename(&object, &procedure_object).unwrap();
    assert_eq!(
        compile("tuple_value"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let tuple_object = dir.join("native-tuple.o");
    std::fs::rename(&object, &tuple_object).unwrap();
    assert_eq!(
        compile("record_value"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let record_object = dir.join("native-record.o");
    std::fs::rename(&object, &record_object).unwrap();
    assert_eq!(
        compile("constant_after_branch"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let constant_object = dir.join("native-constant.o");
    std::fs::rename(&object, &constant_object).unwrap();
    assert_eq!(
        compile("scalar_inout"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let inout_object = dir.join("native-inout.o");
    std::fs::rename(&object, &inout_object).unwrap();
    assert_eq!(
        compile("nested_value"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let nested_object = dir.join("native-nested.o");
    std::fs::rename(&object, &nested_object).unwrap();
    assert_eq!(
        compile("product_equality"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let equality_object = dir.join("native-equality.o");
    std::fs::rename(&object, &equality_object).unwrap();
    assert_eq!(
        compile("result_value"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let result_object = dir.join("native-result.o");
    std::fs::rename(&object, &result_object).unwrap();
    assert_eq!(
        compile("float_literals"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let literals_object = dir.join("native-literals.o");
    std::fs::rename(&object, &literals_object).unwrap();
    assert_eq!(
        compile("aggregate_calls"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let aggregate_call_object = dir.join("native-aggregate-call.o");
    std::fs::rename(&object, &aggregate_call_object).unwrap();
    assert_eq!(
        compile("float_remainders"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let bytes = std::fs::read(&object).unwrap();
    let file = object::File::parse(bytes.as_slice()).unwrap();
    for name in ["fmod", "fmodf"] {
        let symbol = file.symbol_by_name(name).unwrap();
        assert!(symbol.is_undefined() && symbol.is_global());
    }
    assert!(file.symbol_by_name("remainder_helper").unwrap().is_local());
    let mut call_symbols = Vec::new();
    for (_, relocation) in file.section_by_name(".text").unwrap().relocations() {
        assert_eq!(
            relocation.flags(),
            object::RelocationFlags::Elf {
                r_type: object::elf::R_X86_64_PLT32
            }
        );
        let object::RelocationTarget::Symbol(target) = relocation.target() else {
            panic!("native call must target a symbol");
        };
        call_symbols.push(file.symbol_by_index(target).unwrap().name().unwrap());
    }
    assert_eq!(call_symbols, ["fmod", "remainder_helper", "fmodf", "fmod"]);
    assert_ne!(compile("fmod"), 0);
    assert_eq!(std::fs::read(&object).unwrap(), bytes);
    assert_ne!(compile("decline"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_unproved_widened"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_recursive_failing_item"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_wide_parameter"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_wide_result"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_capture_escape"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_local_copy_escape"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_typed_scope_alias"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_scoped_without_provenance"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_region_capacity"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_ambient_capacity"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_explicit_handler_label"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_ne!(compile("decline_consttime_divide"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_eq!(std::fs::read(&object).unwrap(), bytes);
    let remainder_object = dir.join("native-remainder.o");
    std::fs::rename(&object, &remainder_object).unwrap();
    assert_eq!(
        compile("floating_math"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let math_object = dir.join("native-float-math.o");
    std::fs::rename(&object, &math_object).unwrap();
    assert_eq!(
        compile("float_conversions"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let conversions_object = dir.join("native-float-conversions.o");
    std::fs::rename(&object, &conversions_object).unwrap();
    assert_eq!(
        compile("integer_bits"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let bits_object = dir.join("native-integer-bits.o");
    std::fs::rename(&object, &bits_object).unwrap();
    assert_eq!(
        compile("nested_call_entry"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let nested_call_object = dir.join("native-nested-call.o");
    std::fs::rename(&object, &nested_call_object).unwrap();
    assert_eq!(
        compile("product_inputs"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let product_inputs_object = dir.join("native-product-inputs.o");
    std::fs::rename(&object, &product_inputs_object).unwrap();
    assert_eq!(
        compile("product_caller"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let product_caller_object = dir.join("native-product-caller.o");
    std::fs::rename(&object, &product_caller_object).unwrap();
    assert_eq!(
        compile("compound_values"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let compound_bytes = std::fs::read(&object).unwrap();
    assert_ne!(compile("overflowing_compound"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("unsupported x86-64 ELF entry"));
    assert_eq!(std::fs::read(&object).unwrap(), compound_bytes);
    let compound_object = dir.join("native-compound-writes.o");
    std::fs::rename(&object, &compound_object).unwrap();
    assert_eq!(
        compile("tuple_match_native"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let tuple_match_object = dir.join("native-tuple-match.o");
    std::fs::rename(&object, &tuple_match_object).unwrap();
    assert_eq!(
        compile("record_match_native"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let record_match_object = dir.join("native-record-match.o");
    std::fs::rename(&object, &record_match_object).unwrap();
    assert_eq!(
        compile("enum_pipeline"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let enum_object = dir.join("native-enum-match.o");
    std::fs::rename(&object, &enum_object).unwrap();
    assert_eq!(
        compile("forwarded_results"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let forwarded_object = dir.join("native-forwarded-results.o");
    std::fs::rename(&object, &forwarded_object).unwrap();
    assert_eq!(
        compile("generic_enum_pipeline"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let generic_enum_object = dir.join("native-generic-enum.o");
    std::fs::rename(&object, &generic_enum_object).unwrap();
    assert_eq!(
        compile("aggregate_join"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let aggregate_join_object = dir.join("native-aggregate-join.o");
    std::fs::rename(&object, &aggregate_join_object).unwrap();
    assert_eq!(
        compile("enum_routes"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let routes_object = dir.join("native-enum-routes.o");
    std::fs::rename(&object, &routes_object).unwrap();
    // Rewind checking runs before entry selection. Keep this invalid access
    // out of the package until all the valid scalar entries have compiled.
    std::fs::write(
        package.join("src/lib.ves"),
        "pub fn decline_region_stale(read: bool) -> i64 {\n\
             region r(256) {\n\
                 let m = r.checkpoint();\n\
                 let (b, _) = (r.box(2), 0);\n\
                 r.rewind(sink m);\n\
                 if read { r.get(b) } else { 0 }\n\
             }\n\
         }\n",
    )
    .unwrap();
    assert_ne!(compile("decline_region_stale"), 0);
    assert!(
        read_stage2_sidecar_notes(&object)
            .contains("E0796: region box 'b' is used after a rewind discarded its allocation")
    );
    assert!(
        !object.exists(),
        "rejected stale region access emitted an object"
    );
    let alternatives =
        std::fs::read_to_string(repo().join("tests/fixtures/ergonomics/or_patterns.ves")).unwrap();
    std::fs::write(
        package.join("src/lib.ves"),
        alternatives.replace("fn main()", "pub fn pattern_result()"),
    )
    .unwrap();
    assert_eq!(
        compile("pattern_result"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );
    let pattern_object = dir.join("native-or-patterns.o");
    std::fs::rename(&object, &pattern_object).unwrap();
    let pages =
        std::fs::read_to_string(repo().join("tests/fixtures/verified_codegen/syntax_pages.ves"))
            .unwrap();
    std::fs::write(
        package.join("src/lib.ves"),
        pages.replace("fn main()", "pub fn syntax_pages_result()"),
    )
    .unwrap();
    assert_eq!(
        compile("syntax_pages_result"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let pages_object = dir.join("native-syntax-pages.o");
    std::fs::rename(&object, &pages_object).unwrap();
    let region_fail =
        std::fs::read_to_string(repo().join("tests/fixtures/verified_codegen/region_fail.ves"))
            .unwrap();
    std::fs::write(
        package.join("src/lib.ves"),
        region_fail.replace("fn main()", "pub fn region_fail_result()"),
    )
    .unwrap();
    assert_eq!(
        compile("region_fail_result"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let region_fail_object = dir.join("native-region-fail-result.o");
    std::fs::rename(&object, &region_fail_object).unwrap();
    std::fs::write(
        package.join("src/lib.ves"),
        "copy struct WorkerData { step: u64, cap: u64 }\n\
         fn worker(in data: WorkerData, i: u64) {\n\
             let _ = wrapping_add(wrapping_mul(data.step, i), data.cap);\n\
         }\n\
         pub fn scoped_worker_schedule(n: u64) -> u64 {\n\
             let data = WorkerData { step: wrapping_add(n, 1), cap: n };\n\
             parallel_for(in data, n, worker);\n\
             data.step\n\
         }\n",
    )
    .unwrap();
    assert_eq!(
        compile("scoped_worker_schedule"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let worker_object = dir.join("native-scoped-worker-schedule.o");
    std::fs::rename(&object, &worker_object).unwrap();
    let worker_bytes = std::fs::read(&worker_object).unwrap();
    let worker_file = object::File::parse(worker_bytes.as_slice()).unwrap();
    assert!(worker_file.symbols().any(|symbol| {
        symbol
            .name()
            .is_ok_and(|name| name.starts_with("parallel_for$mono$"))
    }));
    std::fs::write(
        package.join("src/lib.ves"),
        "pub fn atomic_result(seed: u64, delta: u64) -> (u64, u64, u64) {\n\
             let left: Atomic[u64] = Atomic::new(seed);\n\
             let right: Atomic[u64] = Atomic::new(delta);\n\
             let old = left.fetch_add(delta, MemoryOrder::Relaxed);\n\
             let other = right.load(MemoryOrder::Acquire);\n\
             (old, left.load(MemoryOrder::SeqCst), other)\n\
         }\n",
    )
    .unwrap();
    assert_eq!(
        compile("atomic_result"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let atomic_object = dir.join("native-atomic-result.o");
    std::fs::rename(&object, &atomic_object).unwrap();
    let generics =
        std::fs::read_to_string(repo().join("tests/fixtures/verified_codegen/generics.ves"))
            .unwrap();
    std::fs::write(
        package.join("src/lib.ves"),
        generics.replace("fn main()", "pub fn generic_result()"),
    )
    .unwrap();
    assert_eq!(
        compile("generic_result"),
        0,
        "{:?}",
        read_stage2_sidecar_notes(&object)
    );

    let caller = dir.join("native-scalar-caller.c");
    let binary = dir.join("native-scalar-caller");
    std::fs::write(
        &caller,
        "#include <stdbool.h>\n\
         #include <stdint.h>\n\
         #include <math.h>\n\
         extern uint64_t generic_result(uint64_t *);\n\
         extern void syntax_pages_result(uint64_t *);\n\
         extern void region_fail_result(uint64_t *);\n\
         extern uint64_t scoped_worker_schedule(uint64_t);\n\
         extern void atomic_result(uint64_t *, uint64_t, uint64_t);\n\
         extern uint64_t pattern_result(void);\n\
         extern uint64_t mix(uint64_t, uint64_t);\n\
         extern uint64_t choose(uint64_t, uint64_t);\n\
         extern uint64_t calls(uint64_t, uint64_t);\n\
         extern uint64_t stack_args(uint64_t, uint64_t, uint64_t, uint64_t,\n\
                                    uint64_t, uint64_t, uint64_t, uint64_t);\n\
         extern int64_t select_signed(int64_t, uint64_t);\n\
         extern int64_t mutate(int64_t, int64_t);\n\
         extern uint64_t sum_odd(uint64_t, uint64_t);\n\
         extern uint64_t range_score(uint64_t, uint64_t, uint64_t);\n\
         extern bool bit_truth(uint64_t, uint64_t, uint64_t, uint64_t, uint64_t, uint64_t, bool);\n\
         extern int64_t mixed_narrow(uint8_t, int16_t, uint32_t, uint8_t, uint8_t, uint8_t, int8_t);\n\
         extern int64_t match_score(int64_t, int64_t, bool);\n\
         extern int16_t integer_ops(int16_t, uint64_t);\n\
         extern int64_t proven_arithmetic(int8_t);\n\
         extern int8_t factored_bounds(int64_t, int64_t);\n\
         extern int64_t guarded_division(int64_t);\n\
         extern int64_t apply_callback(int64_t (*)(int64_t), int64_t, bool);\n\
         static int64_t twice(int64_t x) { return x * 2; }\n\
         extern int64_t normal_handler(void);\n\
         extern int64_t handled_exits(int64_t);\n\
         extern int16_t caught_product(int16_t, int16_t);\n\
         extern void factorial_pair(int64_t *, int64_t);\n\
         extern void wrap_factorial(int64_t *, int64_t);\n\
         extern int64_t caught_division(int64_t, int64_t);\n\
         extern int64_t checked_branch(int64_t, int64_t, bool);\n\
         extern int64_t caught_factorial(int64_t);\n\
         extern double changed_result(int16_t);\n\
         extern double tried_result(bool);\n\
         extern double captured_fault(int16_t, double, int16_t, bool);\n\
         extern double captured_handler(int64_t, double, bool);\n\
         extern double floating_call(double, int64_t, float, float);\n\
         extern uint64_t procedure_value(uint64_t, uint64_t, bool);\n\
         extern int64_t tuple_value(int64_t, int64_t, bool);\n\
         extern int64_t record_value(int64_t, int64_t, bool);\n\
         extern int64_t constant_after_branch(bool);\n\
         extern uint64_t scalar_inout(int64_t *, uint64_t *, float *, double *, float, double, bool);\n\
         extern int64_t nested_value(int64_t, int64_t, bool);\n\
         extern bool product_equality(uint64_t, uint64_t, uint64_t, uint64_t, uint64_t);\n\
         extern uint64_t result_value(uint64_t *, int64_t, uint64_t, uint64_t, uint64_t,\n\
                                      uint64_t, uint64_t, bool, float, double);\n\
         extern uint64_t float_literals(uint64_t *, bool);\n\
         extern uint64_t aggregate_calls(int64_t, bool, float);\n\
         extern double float_remainders(double, double, float, float);\n\
         extern uint64_t floating_math(uint64_t *, double, float);\n\
         extern uint64_t float_conversions(uint64_t *, int16_t, uint64_t, float, double);\n\
         extern uint64_t integer_bits(uint64_t *, int8_t, int8_t, uint16_t, uint16_t, int64_t);\n\
         extern uint64_t nested_call_entry(uint64_t *, int64_t, float, bool);\n\
         extern uint64_t product_inputs(uint64_t *, uint64_t, uint64_t, uint64_t, uint64_t, const uint64_t *, const uint64_t *, double);\n\
         extern uint64_t product_caller(uint64_t *, int64_t, float, bool);\n\
         extern uint64_t compound_values(uint64_t *, double, double, float, bool);\n\
         extern uint64_t tuple_match_native(int8_t, uint16_t, bool);\n\
         extern uint64_t record_match_native(int8_t, uint16_t, bool);\n\
         extern uint64_t affine_branch(uint64_t, bool);\n\
         extern bool short_circuit_fault(void);\n\
         extern int64_t nested_arithmetic(int64_t, int64_t);\n\
         extern double forwarded_arithmetic(int64_t, int64_t, double);\n\
         extern void forwarded_return(uint64_t *, uint64_t, uint64_t);\n\
         extern int64_t handled_ask(int64_t, int64_t);\n\
         extern int64_t resumed_sample(int64_t);\n\
         extern int64_t shadowed_resume(bool);\n\
         extern int64_t enclosing_resume(int64_t);\n\
         extern int64_t enclosing_resume_state(int64_t, int64_t);\n\
         extern int64_t enclosing_abandon(int64_t);\n\
         extern int64_t shared_handler_locals(int64_t, int64_t);\n\
         extern int64_t widened_native(int64_t);\n\
         extern int64_t resumed_branch(int64_t);\n\
         extern int64_t stateful_samples(int64_t, int64_t);\n\
         extern uint64_t labeled_failure(uint64_t, bool);\n\
         extern uint64_t mixed_stack_call(void);\n\
         extern void borrowed_fields(int64_t *, int64_t *, bool);\n\
         extern int64_t handle_product(int64_t, int64_t);\n\
         extern void nested_payloads(int64_t *, int64_t);\n\
         extern int64_t product_payload(int16_t);\n\
         extern int64_t bound_product_payload(int16_t);\n\
         extern uint64_t wide_flow(uint64_t, uint64_t);\n\
         extern float region_sequence_f32(float, float);\n\
         extern double region_sequence_f64(double, double);\n\
         extern uint64_t region_sequence_growth(void);\n\
         extern uint64_t region_sequence_wide_relocation(void);\n\
         extern uint64_t region_sequence_rollback(void);\n\
         extern uint64_t region_sequence_mixed(void);\n\
         extern uint64_t region_sequence_product(void);\n\
         extern uint64_t region_sequence_record_limit(void);\n\
         extern uint64_t region_sequence_early(void);\n\
         extern uint64_t region_sequence_recursive(void);\n\
         extern uint64_t region_sequence_indexed(void);\n\
         extern uint64_t region_sequence_marks(void);\n\
         extern uint64_t region_sequence_default(void);\n\
         extern uint64_t region_sequence_large(void);\n\
         extern uint64_t region_storage(bool);\n\
         extern uint64_t region_timeline_reuse(void);\n\
         extern uint64_t ambient_region_calls(void);\n\
         extern uint64_t nested_handler_labels(void);\n\
         extern bool constant_time_equal(uint64_t, uint64_t);\n\
         extern bool wide_signed(int8_t, int64_t);\n\
         extern int64_t captured_calls(int64_t, int64_t, int64_t);\n\
         extern int64_t typed_scope_shadow(int64_t);\n\
         extern uint64_t enum_pipeline(uint64_t, int8_t, float, bool);\n\
         extern uint64_t forwarded_results(uint64_t *, int8_t, float);\n\
         extern uint64_t generic_enum_pipeline(bool, float, int8_t);\n\
         extern uint64_t aggregate_join(uint64_t *, bool, int16_t, int16_t, float);\n\
         extern uint64_t enum_routes(uint64_t *, uint64_t *, bool, int8_t);\n\
         int main(void) {\n\
             if (mix(10, 4) != 65 || mix(UINT64_MAX, UINT64_MAX) != UINT64_MAX - 16) return 1;\n\
             if (choose(0, 4) != 8 || choose(2, 4) != 8 || choose(4, 1) != 10\n\
                 || choose(UINT64_MAX, 2) != 9 || choose(2, UINT64_MAX) != 8) return 2;\n\
             if (calls(0, 1) != 15 || calls(6, 2) != 778\n\
                 || calls(UINT64_MAX, UINT64_MAX) != 5040) return 3;\n\
             if (stack_args(1, 2, 3, 4, 5, 6, 7, 8) != 148\n\
                 || stack_args(8, 7, 6, 5, 4, 3, 2, 1) != 62) return 4;\n\
             if (select_signed(-5, 3) != -12 || select_signed(5, UINT64_MAX) != -6\n\
                 || select_signed(INT64_MIN, 0) != INT64_MAX - 6) return 5;\n\
             if (mutate(7, -2) != 2 || mutate(7, 2) != 11 || mutate(7, 0) != -16) return 6;\n\
             if (sum_odd(11, 5) != 30 || sum_odd(32, 42) != 42\n\
                 || sum_odd(31, UINT64_MAX) != 224) return 7;\n\
             if (range_score(7, 4, 1) != 0 || range_score(1, 8, 4) != 6\n\
                 || range_score(UINT64_MAX - 1, UINT64_MAX, 0) != UINT64_MAX - 2) return 8;\n\
             if (!bit_truth(0, UINT64_MAX, 0, 0, 0, 0, false)\n\
                 || bit_truth(UINT64_MAX, 0, 0, 0, 0, 0, true)\n\
                 || !bit_truth(9, 3, 0, 0, 0, 0, true)) return 9;\n\
             if (mixed_narrow(250, -500, UINT32_MAX, 20, 9, 5, -20) != UINT32_MAX + INT64_C(208)\n\
                 || mixed_narrow(120, 300, 60, 20, 200, 5, -100) != 8484) return 10;\n\
             if (match_score(INT64_MIN, -3, false) != -3 || match_score(-9, 4, true) != 91\n\
                 || match_score(-8, 4, true) != 91 || match_score(0, 4, false) != 38\n\
                 || match_score(-7, 2, true) != 117 || match_score(-4, 2, true) != 117\n\
                 || match_score(-3, 2, false) != 16\n\
                 || match_score(INT64_MAX, 2, true) != 91 || match_score(10, 4, false) != 27) return 11;\n\
             if (integer_ops(INT16_MIN, 63) != 6552 || integer_ops(7, 0) != -16385) return 12;\n\
             if (proven_arithmetic(3) != -109 || proven_arithmetic(6) != 16\n\
                 || proven_arithmetic(-1) != -121) return 13;\n\
             if (factored_bounds(63, 0) != -120 || factored_bounds(-128, 3) != -4) return 14;\n\
             if (guarded_division(0) != 41 || guarded_division(-1) != -10\n\
                 || guarded_division(3) != 3 || guarded_division(INT64_MIN) != 0) return 14;\n\
             if (normal_handler() != 42) return 14;\n\
             if (caught_factorial(5) != 132 || caught_factorial(22) != -99) return 14;\n\
             if (changed_result(2) != 3.5 || changed_result(-9) != 5.25 || changed_result(200) != -19.25) return 14;\n\
             if (tried_result(true) != 7.5 || tried_result(false) != 6.5) return 14;\n\
             if (captured_fault(2, 3.25, 4, true) != 4.25 || captured_fault(2, 2.25, 1, true) != 4.25\n\
                 || captured_fault(200, -2.75, 4, true) != -5.5 || captured_fault(200, 4.5, 5, true) != 13.5) return 14;\n\
             if (checked_branch(4, 9, true) != -5 || checked_branch(4, 9, false) != 13\n\
                 || checked_branch(INT64_MAX, 1, false) != 17 || checked_branch(INT64_MIN, 1, true) != 17) return 14;\n\
             if (handled_exits(0) != 11 || handled_exits(-7) != -14 || handled_exits(9) != 18) return 14;\n\
             int64_t pair_cells[] = {77, 0, 0, 99};\n\
             factorial_pair(pair_cells + 1, 5);\n\
             if (pair_cells[1] != 120 || pair_cells[2] != 5) return 14;\n\
             factorial_pair(pair_cells + 1, 21);\n\
             if (pair_cells[0] != 77 || pair_cells[1] != -1 || pair_cells[2] != -2 || pair_cells[3] != 99) return 14;\n\
             wrap_factorial(pair_cells + 1, 5);\n\
             if (pair_cells[1] != 120 || pair_cells[2] != 5) return 14;\n\
             wrap_factorial(pair_cells + 1, 21);\n\
             if (pair_cells[0] != 77 || pair_cells[1] != -1 || pair_cells[2] != -2 || pair_cells[3] != 99) return 14;\n\
             if (caught_product(-91, 137) != -12467 || caught_product(INT16_MIN, -1) != 17\n\
                 || caught_product(300, 200) != 17 || caught_division(0, 0) != 3117\n\
                 || caught_division(3, 7) != 2911 || caught_division(0, -4) != 3078\n\
                 || caught_division(-3, 0) != -2683) return 14;\n\
             if (captured_handler(0, 2.25, false) != 2.25 || captured_handler(-3, 1.5, true) != 1.5\n\
                 || captured_handler(0, -2.25, true) != -4.5) return 14;\n\
             if (apply_callback(twice, 9, true) != 10 || apply_callback(twice, -9, true) != -11\n\
                 || apply_callback(twice, -9, false) != -18) return 14;\n\
             if (floating_call(2.0, -1, 3.0f, 4.0f) != 5.0\n\
                 || floating_call(2.0, 1, 3.0f, 4.0f) != 12.5) return 15;\n\
             if (procedure_value(1, 8, false) != 5 || procedure_value(10, 4, true) != 45\n\
                 || procedure_value(UINT64_MAX, 4, true) != 1) return 16;\n\
             if (tuple_value(3, 11, true) != 19 || tuple_value(3, 11, false) != 17\n\
                 || tuple_value(INT64_MAX, 0, true) != -5) return 17;\n\
             if (record_value(3, 11, true) != 19 || record_value(3, 11, false) != -1\n\
                 || record_value(INT64_MAX, 0, true) != 0) return 18;\n\
             if (constant_after_branch(true) != INT64_MAX - 2\n\
                 || constant_after_branch(false) != INT64_MAX) return 19;\n\
             int64_t byte = 1;\n\
             uint64_t active = 1;\n\
             struct { float value; uint32_t guard; } single = {1.0f, UINT32_C(0xdeadbeef)};\n\
             double dbl = 2.0;\n\
             uint64_t observed = scalar_inout(&byte, &active, &single.value, &dbl, 0.5f, 2.0, true);\n\
             if (byte != -2 || active != 0 || single.value != 1.5f || single.guard != UINT32_C(0xdeadbeef)\n\
                 || dbl != 4.0 || observed != UINT64_C(0x4020000000000000)) return 20;\n\
             active = 1;\n\
             observed = scalar_inout(&byte, &active, &single.value, &dbl, 0.5f, 2.0, false);\n\
             if (byte != -2 || active != 1 || single.value != 1.5f || dbl != 4.0\n\
                 || observed != UINT64_C(0x3ffffffb)) return 21;\n\
             if (nested_value(5, -3, true) != 10 || nested_value(5, -3, false) != -6\n\
                 || nested_value(INT64_MIN, 0, true) != 0) return 22;\n\
             const uint64_t nan = UINT64_C(0x7ff8000000000042);\n\
             if (!product_equality(0, UINT64_C(0x8000000000000000), 255, 511, 3)\n\
                 || product_equality(nan, nan, 1, 1, 3) || !product_equality(nan, nan, 1, 1, 2)\n\
                 || product_equality(0, 0, 1, 2, 3) || product_equality(0, 0, 1, 1, 1)) return 23;\n\
             uint64_t cells[] = {0, 0, UINT64_C(0x1234567800000000), 0, 9, 0, 123};\n\
             if (result_value(cells, -2, 4, 9, 6, 7, 8, true, -2.5f, 3.0) != 0\n\
                 || cells[0] != 19 || cells[1] != UINT64_MAX - 1\n\
                 || cells[2] != UINT64_C(0x12345678c0200000) || cells[3] != UINT64_C(0x4008000000000000)\n\
                 || cells[4] != 0 || cells[5] != UINT64_MAX - 4 || cells[6] != 123) return 24;\n\
             if (result_value(cells, -2, 4, 9, 6, 7, 8, false, 0.0f, -0.0) != 0\n\
                 || cells[0] != 84 || cells[1] != UINT64_MAX - 1\n\
                 || cells[2] != UINT64_C(0x1234567800000000) || cells[3] != UINT64_C(0x8000000000000000)\n\
                 || cells[4] != 0 || cells[5] != 5 || cells[6] != 123) return 25;\n\
             uint64_t literals[7] = {0};\n\
             if (float_literals(literals, true) != 0 || literals[0] != UINT64_C(0x3f800000)\n\
                 || literals[1] != UINT64_C(0x3f800002) || literals[2] != 1\n\
                 || literals[3] != UINT64_C(0x80000000) || literals[4] != UINT64_C(0x7f7fffff)\n\
                 || literals[5] != UINT64_C(0x7f800000) || literals[6] != UINT64_C(0x3fe00000)) return 26;\n\
             if (float_literals(literals, false) != 0 || literals[6] != UINT64_C(0x40000000)) return 27;\n\
             if (aggregate_calls(127, true, 1.5f) != UINT64_C(0x3fbfff86)\n\
                 || aggregate_calls(127, false, 1.5f) != 390 || aggregate_calls(-2, false, 0.0f) != 3) return 28;\n\
             if (float_remainders(7.5, 2.0, -4.5f, 3.0f) != 2.0\n\
                 || float_remainders(-7.5, 2.0, 4.5f, 3.0f) != 2.0\n\
                 || !isnan(float_remainders(7.5, 0.0, 4.5f, 3.0f))) return 29;\n\
             uint64_t math[14] = {0};\n\
             if (floating_math(math, -2.5, -0.5f) != 0\n\
                 || math[0] != UINT64_C(0xc008000000000000) || math[1] != UINT64_C(0xc000000000000000)\n\
                 || math[2] != math[1] || math[3] != math[0] || math[4] != UINT64_C(0xc004000000000000)\n\
                 || math[5] != 0 || math[6] != UINT64_C(0xb970000000000000)\n\
                 || math[7] != UINT64_C(0xbf800000) || math[8] != UINT64_C(0x80000000)\n\
                 || math[9] != math[8] || math[10] != math[7] || math[11] != UINT64_C(0xbf000000)\n\
                 || math[12] != 0 || math[13] != UINT64_C(0xa8800000)) return 30;\n\
             if (floating_math(math, 0.0, 0.0f) != 0 || math[4] != UINT64_C(0x8000000000000000)\n\
                 || math[5] != 0 || math[11] != UINT64_C(0x80000000) || math[12] != 0) return 31;\n\
             uint64_t conversions[8] = {0};\n\
             if (float_conversions(conversions, -257, UINT64_MAX, 65535.75f, -128.75) != 0\n\
                 || conversions[0] != UINT64_C(0xc3808000) || conversions[1] != UINT64_C(0xc070100000000000)\n\
                 || conversions[2] != UINT64_C(0x5f800000) || conversions[3] != UINT64_C(0x43f0000000000000)\n\
                 || (int64_t)conversions[4] != -128 || conversions[5] != UINT16_MAX\n\
                 || conversions[6] != UINT16_MAX || conversions[7] != 0) return 32;\n\
             if (float_conversions(conversions, 0, 0, NAN, INFINITY) != 0\n\
                 || conversions[4] != INT8_MAX || conversions[5] != 0\n\
                 || conversions[6] != 0 || conversions[7] != UINT64_MAX) return 33;\n\
             uint64_t bits[5] = {0};\n\
             if (integer_bits(bits, -80, -7, 0x8001, 17, -3) != 0\n\
                 || (int64_t)bits[0] != -40 || bits[1] != 257 || bits[2] != 0x3000\n\
                 || bits[3] != UINT64_C(0xc0000000) || bits[4] != 79) return 34;\n\
             uint64_t nested[10] = {0};\n\
             nested[3] = nested[9] = UINT64_MAX;\n\
             if (nested_call_entry(nested, 127, 1.25f, true) != 0\n\
                 || nested[0] != UINT64_C(0x3fa00000) || nested[1] != UINT64_C(0x3ffc000000000000)\n\
                 || nested[2] != 127 || nested[3] != 0 || nested[4] != 1 || nested[5] != 0\n\
                 || nested[6] != 127 || nested[7] != 0 || nested[8] != 127 || nested[9] != UINT64_MAX) return 35;\n\
             nested[3] = UINT64_MAX;\n\
             if (nested_call_entry(nested, -2, 0.25f, false) != 0\n\
                 || nested[0] != UINT64_C(0x3e800000) || nested[1] != UINT64_C(0x3fe8000000000000)\n\
                 || (int64_t)nested[2] != -2 || nested[3] != 0 || nested[4] != 0\n\
                 || nested[5] != 0 || nested[6] != UINT64_MAX || nested[7] != 0 || nested[8] != UINT64_MAX\n\
                 || nested[9] != UINT64_MAX) return 36;\n\
             uint64_t product[11] = {0};\n\
             product[10] = UINT64_MAX;\n\
             if (product_caller(product, 127, 1.25f, true) != 0\n\
                 || product[0] != UINT64_C(0x3fa00000) || product[1] != UINT64_C(0x3ffc000000000000)\n\
                 || product[2] != 127 || product[3] != 0 || product[4] != 1 || product[5] != 129\n\
                 || product[6] != UINT64_C(0x40100000) || product[7] != 256\n\
                 || product[8] != UINT64_C(0x4016000000000000) || product[9] != 100\n\
                 || product[10] != UINT64_MAX) return 37;\n\
             uint64_t row[12] = {UINT64_C(0x3fa00000), UINT64_C(0x3ffc000000000000), 127, 0, 1};\n\
             const uint64_t sample[2] = {129, UINT64_C(0x40100000)};\n\
             row[11] = UINT64_MAX;\n\
             uint64_t *out = &row[1];\n\
             if (product_inputs(out, 10, 20, 30, 40, row, sample, 1.5) != 0\n\
                 || row[0] != UINT64_C(0x3fa00000) || (uint32_t)out[0] != UINT32_C(0x3fa00000)\n\
                 || out[1] != UINT64_C(0x3ffc000000000000) || out[2] != 127 || out[3] != 0\n\
                 || out[4] != 1 || out[5] != 129 || out[6] != UINT64_C(0x40100000)\n\
                 || out[7] != 256 || out[8] != UINT64_C(0x4016000000000000) || out[9] != 100\n\
                 || out[10] != UINT64_MAX) return 38;\n\
             uint64_t compound[5] = {0};\n\
             compound[4] = UINT64_MAX;\n\
             if (compound_values(compound, 7.5, 2.0, 3.5f, true) != 0\n\
                 || compound[0] != UINT64_C(0x3ff8000000000000) || compound[1] != UINT64_C(0x3fa00000)\n\
                 || compound[2] != 2 || compound[3] != UINT64_MAX || compound[4] != UINT64_MAX) return 39;\n\
             if (compound_values(compound, 7.5, 2.0, 3.5f, false) != 0\n\
                 || compound[0] != UINT64_C(0x3ff8000000000000) || compound[1] != UINT64_C(0x40500000)\n\
                 || compound[2] != 2 || compound[3] != UINT64_MAX || compound[4] != UINT64_MAX) return 40;\n\
             if (tuple_match_native(-1, 0, true) != 100 || tuple_match_native(-2, 1, false) != 100\n\
                 || tuple_match_native(-8, 7, true) != 300 || tuple_match_native(-3, 7, true) != 1007\n\
                 || tuple_match_native(0, UINT16_MAX, true) != 65735 || tuple_match_native(1, 9, false) != 209\n\
                 || tuple_match_native(-1, 1, false) != 1 || tuple_match_native(127, 0, true) != 1000) return 41;\n\
             if (record_match_native(-1, 7, true) != 100 || record_match_native(-3, 7, true) != 100\n\
                 || record_match_native(0, 7, false) != 7 || record_match_native(-4, 7, true) != 1007\n\
                 || record_match_native(-1, 7, false) != 1007 || record_match_native(0, UINT16_MAX, true) != 66535) return 61;\n\
             if (enum_pipeline(0, -1, 0.0f, true) != 100\n\
                 || enum_pipeline(0, -4, 0.0f, true) != 101 || enum_pipeline(0, -3, 0.0f, true) != UINT64_MAX - 2\n\
                 || enum_pipeline(0, -128, 1.25f, true) != UINT64_MAX - 127\n\
                 || enum_pipeline(0, -1, 0.0f, false) != 200\n\
                 || enum_pipeline(1, 0, -0.0f, false) != UINT64_C(0x80000009)\n\
                 || enum_pipeline(2, 0, 0.0f, false) != 300) return 42;\n\
             uint64_t forwarded[6] = {0};\n\
             forwarded[5] = UINT64_MAX;\n\
             if (forwarded_results(forwarded, 127, -0.0f) != 0\n\
                 || (int64_t)forwarded[0] != -128 || forwarded[1] != UINT64_C(0x3f800000)\n\
                 || forwarded[2] != 127 || forwarded[3] != UINT64_C(0x80000000)\n\
                 || forwarded[4] != 1 || forwarded[5] != UINT64_MAX) return 43;\n\
             if (generic_enum_pipeline(true, 1.0f, -128) != UINT64_MAX - 127\n\
                 || generic_enum_pipeline(true, 1.0f, -1) != UINT64_MAX\n\
                 || generic_enum_pipeline(true, -0.0f, 0) != UINT64_C(0x80000000)\n\
                 || generic_enum_pipeline(false, -0.0f, -128) != UINT64_C(0x80000000)) return 44;\n\
             uint64_t joined[5] = {0};\n\
             joined[4] = UINT64_MAX;\n\
             if (aggregate_join(joined, true, -32768, 32767, -0.0f) != 0\n\
                 || joined[0] != 32767 || (int64_t)joined[2] != -32768\n\
                 || joined[1] != UINT64_C(0x80000000) || joined[3] != 17 || joined[4] != UINT64_MAX) return 45;\n\
             if (aggregate_join(joined, false, -32768, 32767, 1.0f) != 0\n\
                 || (int64_t)joined[0] != -32768 || joined[2] != 32767\n\
                 || joined[1] != UINT64_C(0x3f800000) || joined[3] != 17 || joined[4] != UINT64_MAX) return 46;\n\
             if (aggregate_join(joined, false, -32768, 32767, -0.0f) != 0\n\
                 || (int64_t)joined[0] != -32768 || joined[2] != 0\n\
                 || joined[1] != UINT64_C(0x80000000) || joined[3] != 9 || joined[4] != UINT64_MAX) return 47;\n\
             uint64_t specialized[10] = {0};\n\
             specialized[9] = UINT64_MAX;\n\
             const uint64_t expected[] = {4, 1, 9, 20, 10, 2, 1, 3, 4, UINT64_MAX};\n\
             if (generic_result(specialized) != 0) return 50;\n\
             uint64_t pages[4] = {0};\n\
             syntax_pages_result(pages);\n\
             if (pages[0] != 30 || pages[1] != 990 || pages[2] != 0 || pages[3] != 1) return 97;\n\
             uint64_t region_failures[4] = {0};\n\
             region_fail_result(region_failures);\n\
             if ((int64_t)region_failures[0] != -1 || region_failures[1] != 8\n\
                 || (int64_t)region_failures[2] != -1 || region_failures[3] != 8) return 98;\n\
             if (scoped_worker_schedule(0) != 1 || scoped_worker_schedule(129) != 130) return 99;\n\
             uint64_t atomic[3] = {0};\n\
             atomic_result(atomic, 50, 7);\n\
             if (atomic[0] != 50 || atomic[1] != 57 || atomic[2] != 7) return 100;\n\
             atomic_result(atomic, UINT64_MAX - 2, 9);\n\
             if (atomic[0] != UINT64_MAX - 2 || atomic[1] != 6 || atomic[2] != 9) return 100;\n\
             if (pattern_result() != UINT64_C(15486243038747119066)) return 62;\n\
             if (affine_branch(42, true) != 42 || affine_branch(42, false) != 1 || short_circuit_fault()) return 63;\n\
             if (handled_ask(3, 7) != 29 || handled_ask(0, -3) != -5 || handled_ask(-1, 99) != 1) return 64;\n\
             if (resumed_sample(-7) != -4 || resumed_sample(10) != 30) return 65;\n\
             if (shadowed_resume(true) != 105 || shadowed_resume(false) != 109) return 65;\n\
             if (enclosing_resume(11) != 228 || enclosing_resume(-105) != -4) return 65;\n\
             if (enclosing_resume_state(3, 7) != 130 || enclosing_resume_state(-4, -9) != 61) return 65;\n\
             if (enclosing_abandon(7) != 7 || enclosing_abandon(-11) != -11) return 65;\n\
             if (shared_handler_locals(1, 1) != 40403 || shared_handler_locals(-6, 9) != 40497) return 65;\n\
             if (widened_native(10) != 914 || widened_native(-10) != -1106) return 65;\n\
             const uint32_t f32_samples[] = { 0, 0x80000000, 0x7fc00001, 0x7f800000, 1, 0x40490fdb };\n\
             const uint64_t f64_samples[] = { 0, 0x8000000000000000, 0x7ff8000000000001, 0x7ff0000000000000, 1, 0x400921fb54442d18 };\n\
             for (unsigned i = 0; i < sizeof(f32_samples) / sizeof(f32_samples[0]); ++i) {\n\
                 union { float value; uint32_t bits; } x = { .bits = f32_samples[i] };\n\
                 x.value = region_sequence_f32(1.0f, x.value);\n\
                 if (x.bits != f32_samples[i]) return 65;\n\
             }\n\
             for (unsigned i = 0; i < sizeof(f64_samples) / sizeof(f64_samples[0]); ++i) {\n\
                 union { double value; uint64_t bits; } x = { .bits = f64_samples[i] };\n\
                 x.value = region_sequence_f64(1.0, x.value);\n\
                 if (x.bits != f64_samples[i]) return 65;\n\
             }\n\
             if (region_sequence_growth() != 32) return 65;\n\
             if (region_sequence_wide_relocation() != 64) return 65;\n\
             if (region_sequence_rollback() != 7) return 65;\n\
             if (region_sequence_mixed() != 31) return 65;\n\
             if (region_sequence_product() != 96) return 65;\n\
             if (region_sequence_record_limit() != 1048576) return 65;\n\
             if (region_sequence_early() != 4) return 65;\n\
             if (region_sequence_recursive() != 48) return 102;\n\
             if (region_sequence_indexed() != 151) return 101;\n\
             if (region_sequence_marks() != 16) return 65;\n\
             if (region_sequence_default() != 8210) return 65;\n\
             if (region_sequence_large() != 4194304) return 65;\n\
             if (region_storage(false) != 32 || region_storage(true) != 48) return 65;\n\
             if (region_timeline_reuse() != 39) return 65;\n\
             if (ambient_region_calls() != 95) return 65;\n\
             if (nested_handler_labels() != 33) return 65;\n\
             if (!constant_time_equal(0, 0) || !constant_time_equal(UINT64_MAX, UINT64_MAX)\n\
                 || constant_time_equal(1, 0) || constant_time_equal(0, UINT64_MAX)) return 65;\n\
             if (resumed_branch(-7) != -10 || resumed_branch(10) != 32) return 67;\n\
             if (stateful_samples(10, 2) != 36 || stateful_samples(-2, 3) != 3 || stateful_samples(INT64_MAX, 0) != -99 || stateful_samples(INT64_MAX / 2, 0) != -99) return 68;\n\
             int64_t borrowed_row[2] = {7, 11}, observed_row[3];\n\
             borrowed_fields(observed_row, borrowed_row, true);\n\
             if (observed_row[0] != 7 || observed_row[1] != 16 || observed_row[2] != 11 || borrowed_row[0] != 16 || borrowed_row[1] != 11) return 69;\n\
             borrowed_fields(observed_row, borrowed_row, false);\n\
             if (observed_row[0] != 16 || borrowed_row[0] != 11 || borrowed_row[1] != 17) return 70;\n\
             if (handle_product(2, 3) != 14 || handle_product(0, 5) != -2 || handle_product(INT64_MAX, 2) != -5) return 71;\n\
             int64_t nested_cells[] = {77, 0, 0, 0, 0, 0, 0, 99};\n\
             nested_payloads(nested_cells + 1, 7);\n\
             if (nested_cells[1] != 1 || nested_cells[2] != 1 || nested_cells[3] != 7 || nested_cells[4] != 19\n\
                 || nested_cells[5] != 27 || nested_cells[6] != -1) return 72;\n\
             nested_payloads(nested_cells + 1, 3);\n\
             if (product_payload(45) != 42 || product_payload(-39) != -42) return 72;\n\
             if (bound_product_payload(45) != 42 || bound_product_payload(-39) != -42) return 72;\n\
             if (nested_cells[0] != 77 || nested_cells[3] != 3 || nested_cells[4] != -3 || nested_cells[5] != 23\n\
                 || nested_cells[7] != 99) return 72;\n\
             if (labeled_failure(42, false) != 42 || labeled_failure(42, true) != 49) return 72;\n\
             if (mixed_stack_call() != 65) return 73;\n\
             if (wide_flow(0, 0) != 37 || wide_flow(0, 1) != 17\n\
                 || wide_flow(UINT64_MAX, 2) != 23 || wide_flow(17, 4) != 44\n\
                 || !wide_signed(INT8_MIN, INT64_MIN) || wide_signed(INT8_MAX, INT64_MIN)) return 74;\n\
             if (captured_calls(10, 20, 12) != 42\n\
                 || captured_calls(INT64_MAX, 1, -1) != INT64_MAX\n\
                 || captured_calls(0, INT64_MAX, 1) != -1\n\
                 || captured_calls(INT64_MIN, 0, -1) != -1) return 75;\n\
             if (typed_scope_shadow(7) != 117 || typed_scope_shadow(-100) != -97) return 76;\n\
             if (nested_arithmetic(12, 3) != 15 || nested_arithmetic(1, 0) != -2 || nested_arithmetic(INT64_MIN, -1) != -1 || nested_arithmetic(INT64_MAX, 1) != -1) return 66;\n\
             if (forwarded_arithmetic(12, 3, 7.25) != 18.5\n\
             || forwarded_arithmetic(1, 0, 7.25) != -15.5\n\
             || forwarded_arithmetic(INT64_MIN, -1, 7.25) != 7.25) return 66;\n\
             uint64_t outcome[] = {77, 0, 0, 88};\n\
             forwarded_return(outcome + 1, 10, 321);\n\
             if (outcome[1] != 14 || outcome[2] != 321) return 66;\n\
             forwarded_return(outcome + 1, UINT64_MAX, 321);\n\
             if (outcome[1] != 8 || outcome[2] != 321) return 66;\n\
             forwarded_return(outcome + 1, UINT64_MAX - 2, 321);\n\
             if (outcome[0] != 77 || outcome[1] != 99 || outcome[2] != 0 || outcome[3] != 88) return 66;\n\
             for (unsigned i = 0; i < sizeof(expected)/sizeof(expected[0]); ++i)\n\
                 if (specialized[i] != expected[i]) return 50;\n\
             uint64_t seen = UINT64_MAX;\n\
             uint64_t routes[4];\n\
             if (enum_routes(routes, &seen, true, -1) != 0 || seen != 0\n\
                 || routes[0] != UINT64_MAX || routes[1] != UINT64_MAX\n\
                 || routes[2] != 23 || routes[3] != UINT64_MAX) return 48;\n\
             if (enum_routes(routes, &seen, false, -1) != 0 || seen != 1\n\
                 || routes[0] != UINT64_MAX || routes[1] != 17 || routes[2] != 29 || routes[3] != 39) return 49;\n\
             return enum_routes(routes, &seen, true, -128) != 0 || seen != 2\n\
                 || routes[0] != UINT64_MAX - 127 || routes[1] != UINT64_MAX - 127\n\
                 || routes[2] != UINT64_MAX - 127 || routes[3] != UINT64_MAX - 127;\n\
         }\n",
    )
    .unwrap();
    let link = std::process::Command::new("cc")
        .args([
            &caller,
            &leaf,
            &branch,
            &calls,
            &stack,
            &signed,
            &mutable,
            &loop_object,
            &range_object,
            &bool_object,
            &narrow_object,
            &match_object,
            &integer_object,
            &arithmetic_object,
            &bounds_object,
            &guarded_object,
            &callback_object,
            &handler_object,
            &captured_handler_object,
            &handled_exits_object,
            &float_object,
            &procedure_object,
            &tuple_object,
            &record_object,
            &constant_object,
            &inout_object,
            &nested_object,
            &equality_object,
            &result_object,
            &literals_object,
            &aggregate_call_object,
            &remainder_object,
            &math_object,
            &conversions_object,
            &bits_object,
            &nested_call_object,
            &product_inputs_object,
            &product_caller_object,
            &compound_object,
            &tuple_match_object,
            &record_match_object,
            &enum_object,
            &forwarded_object,
            &generic_enum_object,
            &aggregate_join_object,
            &routes_object,
            &pattern_object,
            &pages_object,
            &region_fail_object,
            &worker_object,
            &atomic_object,
            &object,
        ])
        .args(&additional_objects)
        .arg("-lm")
        .arg("-o")
        .arg(&binary)
        .output()
        .expect("link native object");
    assert!(
        link.status.success(),
        "{}",
        String::from_utf8_lossy(&link.stderr)
    );
    assert!(
        std::process::Command::new(binary)
            .status()
            .unwrap()
            .success()
    );
    std::fs::write(
        package.join("src/lib.ves"),
        "linear struct Ticket { id: i64 }\n\
         fn consume(sink ticket: Ticket) -> i64 { let Ticket { id } = ticket; id }\n\
         pub fn early(flag: bool) -> i64 {\n\
             let ticket = Ticket { id: 1 };\n\
             if flag { return 0; }\n\
             consume(sink ticket)\n\
         }\n",
    )
    .unwrap();
    assert_ne!(compile("early"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("E0302"));
    for (declaration, argument) in [
        ("struct Packet { value: u64 }", "Packet"),
        ("struct Packet[T] { value: T }", "Packet[u64]"),
    ] {
        let body = "fn main() -> u64 {\n\
             let p = Packet { value: 42 };\n\
             let a = take(sink p);\n\
             wrapping_add(a, take(sink p))\n\
         }\n";
        std::fs::write(
            package.join("src/lib.ves"),
            format!("{declaration}\nfn take(sink p: {argument}) -> u64 {{ p.value }}\n{body}"),
        )
        .unwrap();
        assert_ne!(compile("main"), 0);
        assert!(read_stage2_sidecar_notes(&object).contains("E0303"));
    }
    let fixtures = [
        ("contextual_names.ves", 17, None),
        ("contextual_eff.ves", 120, None),
        ("regions/nested_functions.ves", 32, None),
        (
            "lockstep/accept_resume_then_overflow.ves",
            (-7_i8) as u8,
            None,
        ),
        ("native_handlers/resume_then_compute.ves", 42, None),
        ("native_handlers/runtime_closures.ves", 116, None),
        ("native_handlers/effect_instances.ves", 114, None),
        ("freestanding/checked_sum.ves", 25, None),
        ("lean_extract/generic_contracts.ves", 42, None),
        ("lean_extract/recursive_values.ves", 42, None),
        ("seq/out_of_bounds.ves", 136, None),
        ("seq/growth.ves", 16_250_u16 as u8, None),
        (
            "seq/linear_elements.ves",
            40,
            Some((
                concat!(
                    "    tickets.push(Ticket { id: 1 });\n",
                    "    tickets.push(Ticket { id: 2 });\n",
                    "    tickets.push(Ticket { id: 3 });\n",
                ),
                "",
            )),
        ),
        ("seq/lean_model.ves", 1000_u16 as u8, None),
        // A valid final index checks all preceding operations without an abort.
        (
            "seq/lean_model.ves",
            139,
            Some(("let late = s.get(8);", "let late = s.get(4);")),
        ),
    ];
    let regions = [
        ("regions/slots.ves", 42),
        ("regions/cycle.ves", 42),
        ("regions/storage.ves", 42),
        ("regions/unique.ves", 42),
        ("regions/partial.ves", 42),
        ("regions/first.ves", 42),
        ("regions/nested.ves", 42),
        ("regions/captured.ves", 42),
        ("regions/generic_copy.ves", 42),
        ("regions/explicit.ves", 42),
        ("regions/growth.ves", 42),
        ("regions/consumed.ves", 42),
        ("regions/nested_take.ves", 42),
        ("regions/reuse.ves", 42),
        ("regions/wide.ves", 42),
        ("regions/churn.ves", 42),
        ("regions/weighted.ves", 42),
        ("regions/repeated.ves", 42),
        ("regions/balanced.ves", 42),
        ("regions/loop_bound.ves", REGION_FAULT_STATUS),
        ("regions/identity.ves", 42),
        ("regions/stale_key.ves", REGION_FAULT_STATUS),
        ("regions/stale_capture.ves", REGION_FAULT_STATUS),
        ("regions/stale_growth.ves", REGION_FAULT_STATUS),
        ("vesper/regions/closure_region_annotation.ves", 5),
        ("vesper/regions/lexical_evidence.ves", 42),
    ];
    for (path, expected, edit) in fixtures
        .into_iter()
        .map(|(name, value, edit)| {
            (
                repo().join("tests/fixtures").join(name),
                i32::from(value),
                edit,
            )
        })
        .chain(
            regions
                .into_iter()
                .map(|(name, value)| (repo().join("tests").join(name), value, None)),
        )
        .chain([
            (
                repo().join("tests/regions/wide.ves"),
                REGION_FAULT_STATUS,
                Some(("r.lookup(high, fresh)", "r.lookup(high, old)")),
            ),
            (
                repo().join("tests/regions/repeated.ves"),
                REGION_FAULT_STATUS,
                Some(("region r(120)", "region r(119)")),
            ),
            (
                repo().join("tests/regions/loop_bound.ves"),
                REGION_FAULT_STATUS,
                Some(("store[r: Region](7u64)", "r.box(7u64)")),
            ),
            (
                repo().join("tests/regions/loop_bound.ves"),
                32,
                Some(("region r(16)", "region r(32)")),
            ),
        ])
    {
        let fixture = path.display().to_string();
        let dest = package.join("src/lib.ves");
        if let Some((from, to)) = edit {
            let source = std::fs::read_to_string(path).unwrap();
            assert!(source.contains(from), "{fixture} missing {from}");
            std::fs::write(dest, source.replace(from, to)).unwrap();
        } else {
            std::fs::copy(path, dest).unwrap();
        }
        assert_eq!(
            compile("main"),
            0,
            "{fixture}: {}",
            read_stage2_sidecar_notes(&object)
        );
        let executable = dir.join("resumption");
        let link = std::process::Command::new("cc")
            .arg(&object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            link.status.success(),
            "{}",
            String::from_utf8_lossy(&link.stderr)
        );
        assert_eq!(
            std::process::Command::new(executable)
                .status()
                .unwrap()
                .code(),
            Some(expected),
            "{fixture}"
        );
    }
    std::fs::copy(
        repo().join("tests/fixtures/regions/fault_stale.ves"),
        package.join("src/lib.ves"),
    )
    .unwrap();
    assert_ne!(compile("main"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("E0796"));
    for fixture in ["fault_bound.ves", "fault_sequence.ves"] {
        let expected = "vesper: native region fault: region bound exhausted\n";
        std::fs::copy(
            repo().join("tests/fixtures/regions").join(fixture),
            package.join("src/lib.ves"),
        )
        .unwrap();
        assert_eq!(compile("main"), 0, "{}", read_stage2_sidecar_notes(&object));
        let executable = dir.join("native-region-fault");
        let link = std::process::Command::new("cc")
            .arg(&object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            link.status.success(),
            "{}",
            String::from_utf8_lossy(&link.stderr)
        );
        let fault = std::process::Command::new(executable).output().unwrap();
        assert_eq!(fault.status.code(), Some(REGION_FAULT_STATUS), "{fixture}");
        assert_eq!(fault.stderr, expected.as_bytes(), "{fixture}");
        assert!(fault.stdout.is_empty(), "{fixture}");
    }
    std::fs::write(
        package.join("src/lib.ves"),
        "copy struct Page[T: mod copy] { slots: (T, T) }\n\
         fn read(page: Page[RegionBox[r, u64]]) -> u64 eff [r: Region] {\n\
             let (slot, _) = page.slots;\n\
             r.get(slot)\n\
         }\n\
         fn main() -> u64 {\n\
             region r(32) {\n\
                 region q(32) {\n\
                     let page = Page { slots: (q.box(8u64), q.box(9u64)) };\n\
                     read(page)\n\
                 }\n\
             }\n\
         }\n",
    )
    .unwrap();
    assert_ne!(compile("main"), 0, "accepted boxes from the wrong region");
    // The third lexical frame is the first argument to dispatch, and
    // the third argument to weighted. Charge it for the allocation.
    let weighted = std::fs::read_to_string(repo().join("tests/regions/weighted.ves")).unwrap();
    let limited = weighted.replace("region third {", "region third(1) {");
    assert_ne!(limited, weighted);
    std::fs::write(package.join("src/lib.ves"), limited).unwrap();
    assert_ne!(compile("main"), 0, "overcommitted a forwarded region");
    // Replaying a loop requires both a sufficient peak bound and the
    // original allocation stack on the back edge. A commit keeps xs.
    let balanced = std::fs::read_to_string(repo().join("tests/regions/balanced.ves")).unwrap();
    let short = balanced.replace("region r(64)", "region r(55)");
    assert_ne!(short, balanced);
    std::fs::write(package.join("src/lib.ves"), short).unwrap();
    assert_ne!(
        compile("main"),
        0,
        "overcommitted the loop's temporary slice"
    );
    let roomy = balanced.replace("region r(64)", "region r(512)");
    let retained = roomy.replace("r.rewind(sink mark)", "r.commit(sink mark)");
    assert_ne!(retained, roomy);
    std::fs::write(package.join("src/lib.ves"), retained).unwrap();
    assert_ne!(
        compile("main"),
        0,
        "reused the committed slice on the back edge"
    );
    // A repeated charge needs the whole bound. The default bound cannot
    // fit in the stack frame, including when the callee does the charging.
    for charge in ["r.box(7u64)", "store[r: Region](7u64)"] {
        std::fs::write(
            package.join("src/lib.ves"),
            format!(
                "fn store[r: Region](n: u64) -> RegionBox[r, u64] {{ r.box(n) }}\n\
                 fn main() -> u64 {{ region r {{ \
                     for i in 0..4 {{ let _ = {charge}; }} r.used() \
                 }} }}\n"
            ),
        )
        .unwrap();
        assert_ne!(
            compile("main"),
            0,
            "reserved a single slot for repeated {charge}"
        );
    }
    std::fs::write(
        package.join("src/lib.ves"),
        "copy enum LocalError { Stop }\n\
         copy enum OtherError { Stop }\n\
         fn main() -> i64 {\n\
             handle Fail[LocalError] in {\n\
                 region r(16) {\n\
                     let value = r.box(5);\n\
                     if r.get(value) == 5 { Fail::raise(OtherError::Stop) } else { r.get(value) }\n\
                 }\n\
             } with { return v => v, raise(_, _) => 99, }\n\
         }\n",
    )
    .unwrap();
    assert_ne!(compile("main"), 0, "routed a different region failure type");
    for body in [
        "let body = worker; parallel_for(in data, n, body);",
        "let body = |in x: u64, i: u64| { let _ = wrapping_add(x, i); }; parallel_for(in data, n, body);",
        "parallel_for(in data, n, wrong_index);",
    ] {
        std::fs::write(
            package.join("src/lib.ves"),
            format!(
                "fn worker(in x: u64, i: u64) {{ let _ = wrapping_add(x, i); }}\n\
                 fn wrong_index(in x: u64, i: i64) {{ let _ = (x, i); }}\n\
                 pub fn worker_test(n: u64) {{ let data = n; {body} }}\n"
            ),
        )
        .unwrap();
        assert_ne!(
            compile("worker_test"),
            0,
            "accepted invalid worker body: {body}"
        );
    }
    std::fs::write(
        package.join("src/lib.ves"),
        "fn parallel_for(data: u64, n: u64) -> u64 { wrapping_add(data, n) }\n\
         pub fn worker_shadow(n: u64) -> u64 { parallel_for(2, n) }\n",
    )
    .unwrap();
    assert_eq!(
        compile("worker_shadow"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    for order in ["MemoryOrder::Release", "order"] {
        std::fs::write(
            package.join("src/lib.ves"),
            format!(
                "pub fn atomic_order(seed: u64, order: MemoryOrder) -> u64 {{\n\
                     let cell: Atomic[u64] = Atomic::new(seed);\n\
                     cell.load({order})\n\
                 }}\n"
            ),
        )
        .unwrap();
        assert_ne!(compile("atomic_order"), 0, "accepted load order {order}");
    }
    std::fs::write(
        package.join("src/lib.ves"),
        "fn seed(value: u64) -> Atomic[u64] { Atomic::new(value) }\n\
         pub fn atomic_escape(sink cells: (Atomic[u64],)) -> (Atomic[u64],) { cells }\n",
    )
    .unwrap();
    assert_ne!(
        compile("atomic_escape"),
        0,
        "exported a private atomic cell"
    );
    std::fs::write(
        package.join("src/lib.ves"),
        "fn deep[T: mod copy](x: T, n: i64) -> i64 {\n\
             if n == 0 { 0 } else { deep((x, x), wrapping_sub(n, 1)) }\n\
         }\n\
         fn main() -> i64 { deep(1, 3) }\n",
    )
    .unwrap();
    assert_ne!(compile("main"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("E0615"));
    std::fs::write(
        package.join("src/lib.ves"),
        "pub fn partial(value: Option[Option[i64]]) -> i64 {\n\
             match value { Some(Some(n)) => n, None => 0 }\n\
         }\n",
    )
    .unwrap();
    assert_ne!(compile("partial"), 0);
    std::fs::write(
        package.join("src/lib.ves"),
        "fn loan(in s: ChunkSeq[u64]) -> u64 { s.len() }\n\
         pub fn escape_loan() -> copy fn(in ChunkSeq[u64]) -> u64 { loan }\n",
    )
    .unwrap();
    assert_ne!(compile("escape_loan"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("stage=native_backend"));

    let resume_program = std::fs::read_to_string(
        repo().join("tests/fixtures/capability_effects/more/accept/resume_public.ves"),
    )
    .unwrap();
    let (resume_definition, _) = resume_program.split_once("\nfn main()").unwrap();
    let source = package.join("src/lib.ves");
    std::fs::write(
        &source,
        format!("{resume_definition}\npub fn resume_probe(x: u64) -> u64 {{ padded(x) }}\n"),
    )
    .unwrap();
    assert_eq!(
        compile("resume_probe"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let caller = dir.join("native-public-resume.c");
    let executable = dir.join("native-public-resume");
    std::fs::write(
        &caller,
        "#include <stdint.h>\n\
         extern uint64_t resume_probe(uint64_t);\n\
         int main(void) {\n\
             return resume_probe(3) != 19 || resume_probe(95) != 100 || resume_probe(UINT64_MAX) != 15;\n\
         }\n",
    )
    .unwrap();
    let output = std::process::Command::new("cc")
        .arg(caller)
        .arg(&object)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        std::process::Command::new(executable)
            .status()
            .unwrap()
            .success()
    );

    let public_object = std::fs::read(&object).unwrap();
    std::fs::write(
        &source,
        format!(
            "{resume_definition}\ncopy struct Secret[T] {{ value: T }}\n\
             fn carry(s: Secret[u64]) -> Secret[u64] eff [ConstTime] {{\n\
                 let Secret {{ value }} = s; Secret {{ value: padded(value) }}\n\
             }}\n\
             pub fn resume_secret_probe(value: Secret[u64]) -> Secret[u64] {{ carry(value) }}\n"
        ),
    )
    .unwrap();
    assert_ne!(compile("resume_secret_probe"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("stage=native_backend"));
    assert_eq!(std::fs::read(&object).unwrap(), public_object);

    let fail_program = std::fs::read_to_string(
        repo().join("tests/fixtures/lean_extract/multi_fail_contracts.ves"),
    )
    .unwrap();
    let (fail_definitions, _) = fail_program.split_once("\nfn main()").unwrap();
    std::fs::write(
        &source,
        format!(
            "{fail_definitions}\n\
             fn follow(n: u64, which: u64) -> u64 eff [left: Fail[u64], right: Fail[u64], last: Fail[bool]] {{\n\
                 wrapping_add(descend(n, which), 10000)\n\
             }}\n\
             pub fn multi_fail(n: u64, which: u64) -> u64 {{\n\
                 handle last: Fail[bool] in {{\n\
                     handle right: Fail[u64] in {{\n\
                         handle left: Fail[u64] in {{ follow(n, which) }} with {{\n\
                             return value => wrapping_add(value, 3000),\n\
                             raise(error, _) => wrapping_add(error, 100),\n\
                         }}\n\
                     }} with {{\n\
                         return value => wrapping_add(value, 2000),\n\
                         raise(error, _) => wrapping_add(error, 200),\n\
                     }}\n\
                 }} with {{\n\
                     return value => wrapping_add(value, 1000),\n\
                     raise(error, _) => if error {{ 300 }} else {{ 301 }},\n\
                 }}\n\
             }}\n"
        ),
    )
    .unwrap();
    assert_eq!(
        compile("multi_fail"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let caller = dir.join("native-labeled-fail.c");
    let executable = dir.join("native-labeled-fail");
    std::fs::write(
        &caller,
        "#include <stdint.h>\n\
         extern uint64_t multi_fail(uint64_t, uint64_t);\n\
         int main(void) {\n\
             for (uint64_t depth = 0; depth < 32; ++depth) {\n\
                 if (multi_fail(depth, 0) != 3111) return 1;\n\
                 if (multi_fail(depth, 1) != 1222) return 2;\n\
                 if (multi_fail(depth, 2) != 300) return 3;\n\
                 if (multi_fail(depth, 3) != 16042) return 4;\n\
             }\n\
             return 0;\n\
         }\n",
    )
    .unwrap();
    let output = std::process::Command::new("cc")
        .arg(caller)
        .arg(&object)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status = std::process::Command::new(executable).status().unwrap();
    assert!(status.success(), "labeled Fail case failed: {status}");

    let forwarding_program = std::fs::read_to_string(
        repo().join("tests/fixtures/native_handlers/nested_forwarding.ves"),
    )
    .unwrap()
    .replacen("fn main()", "pub fn forwarding_probe()", 1);
    // The first post-resume addition succeeds, and the second overflows.
    const SECOND_RESUME_OVERFLOW_ADDEND: i64 = 4_611_686_018_427_387_900;
    let overflow_program = forwarding_program.replacen(
        "resume(3) + 1",
        &format!("resume(3) + {SECOND_RESUME_OVERFLOW_ADDEND}"),
        1,
    );
    let caller = dir.join("native-nested-forwarding.c");
    let executable = dir.join("native-nested-forwarding");
    for (program, expected) in [(forwarding_program, 6062), (overflow_program, -1)] {
        std::fs::write(&source, program).unwrap();
        assert_eq!(
            compile("forwarding_probe"),
            0,
            "{}",
            read_stage2_sidecar_notes(&object)
        );
        std::fs::write(
            &caller,
            format!(
                "#include <stdint.h>\n\
                 extern int64_t forwarding_probe(void);\n\
                 int main(void) {{ return forwarding_probe() != {expected}; }}\n"
            ),
        )
        .unwrap();
        let output = std::process::Command::new("cc")
            .arg(&caller)
            .arg(&object)
            .arg("-o")
            .arg(&executable)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "{}",
            String::from_utf8_lossy(&output.stderr)
        );
        let status = std::process::Command::new(&executable).status().unwrap();
        assert!(
            status.success(),
            "nested forwarding expected {expected}, got {status}"
        );
    }
    std::fs::write(
        &source,
        "effect Ask { fn ask() -> i64; }\n\
         effect Look { fn look() -> i64; }\n\
         fn unwind(inout counter: i64, seen: i64, delta: i64) -> i64 {\n\
             let value = handle Ask in {\n\
                 let selected = Ask::ask();\n\
                 handle Look in {\n\
                     let change = Look::look();\n\
                     counter = wrapping_add(counter, change);\n\
                     if selected > 0 { return counter; }\n\
                     0\n\
                 } with {\n\
                     return value => wrapping_add(value, 100),\n\
                     look(resume) => resume(delta),\n\
                 }\n\
             } with {\n\
                 return value => wrapping_add(value, 200),\n\
                 ask(resume) => resume(seen),\n\
             };\n\
             wrapping_add(value, 1)\n\
         }\n\
         pub fn lexical_control(inout counter: i64, seen: i64, delta: i64, argument: i64) -> i64 {\n\
             let callback = |x: i64| -> i64 {\n\
                 if x < 0 { return 0; }\n\
                 wrapping_mul(x, 2)\n\
             };\n\
             let adjusted = unwind(inout counter, seen, delta);\n\
             wrapping_add(adjusted, wrapping_add(11, callback(argument)))\n\
         }\n",
    )
    .unwrap();
    assert_eq!(
        compile("lexical_control"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let caller = dir.join("native-lexical-control.c");
    let executable = dir.join("native-lexical-control");
    std::fs::write(
        &caller,
        "#include <stdint.h>\n\
         extern int64_t lexical_control(int64_t *, int64_t, int64_t, int64_t);\n\
         int main(void) {\n\
             int64_t counter = 10;\n\
             if (lexical_control(&counter, 1, 3, -7) != 24 || counter != 13) return 1;\n\
             if (lexical_control(&counter, -1, -9, 4) != 320 || counter != 4) return 2;\n\
             return 0;\n\
         }\n",
    )
    .unwrap();
    let output = std::process::Command::new("cc")
        .arg(caller)
        .arg(&object)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status = std::process::Command::new(executable).status().unwrap();
    assert!(status.success(), "lexical return case failed: {status}");

    let disjoint = std::fs::read_to_string(repo().join("tests/fixtures/seq/disjoint_slices.ves"))
        .unwrap()
        .replacen("fn main()", "pub fn disjoint_probe()", 1);
    let large_index = disjoint
        .replace(
            "scale(inout low, 0, 10);",
            &format!("scale(inout low, {}, 10);", u64::MAX),
        )
        .replace(
            "scale(inout high, 0, 100);",
            &format!("scale(inout high, {}, 100);", u64::MAX),
        );
    std::fs::write(&source, large_index).unwrap();
    assert_eq!(
        compile("disjoint_probe"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let caller = dir.join("native-disjoint-slices.c");
    let executable = dir.join("native-disjoint-slices");
    std::fs::write(
        &caller,
        "#include <stdint.h>\n\
         extern uint64_t disjoint_probe(void);\n\
         int main(void) { return disjoint_probe() != 111; }\n",
    )
    .unwrap();
    let output = std::process::Command::new("cc")
        .arg(caller)
        .arg(&object)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status = std::process::Command::new(executable).status().unwrap();
    assert!(status.success(), "invalid slice index modified its owner");

    let accepted = std::fs::read(&object).unwrap();
    // Stage 2 rejects the second argument before native code generation.
    let shared_slice = "s[3..n]";
    let mixed_overlap = disjoint
        .replace("inout high: Slice[u64]", "in high: Slice[u64]")
        .replace("scale(inout high, 0, 100);", "let _high_len = high.len();")
        .replace(
            "split(inout s[0..mid], inout s[mid..n]);",
            &format!("split(inout s[0..mid], in {shared_slice});"),
        );
    let start = mixed_overlap.find(shared_slice).unwrap();
    let end = start + shared_slice.len();
    std::fs::write(&source, mixed_overlap).unwrap();
    let _ = std::fs::remove_file(sidecar_path(&object, ".err.txt"));
    assert_ne!(compile("disjoint_probe"), 0);
    let error = read_stage2_sidecar_notes(&object);
    assert!(
        error.contains(LINEARITY_STAGE)
            && error.contains(LOAN_CONFLICT)
            && error.contains(&format!("in fn run, bytes {start}..{end}")),
        "{error}"
    );
    assert_eq!(std::fs::read(&object).unwrap(), accepted);

    let linear = std::fs::read_to_string(repo().join("tests/fixtures/seq/linear_elements.ves"))
        .unwrap()
        .replacen("fn main()", "pub fn linear_probe()", 1);
    std::fs::write(&source, &linear).unwrap();
    assert_eq!(
        compile("linear_probe"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let caller = dir.join("native-linear-sequences.c");
    let executable = dir.join("native-linear-sequences");
    std::fs::write(
        &caller,
        "#include <stdint.h>\n\
         extern uint64_t linear_probe(void);\n\
         int main(void) { return linear_probe() != 361; }\n",
    )
    .unwrap();
    let output = std::process::Command::new("cc")
        .arg(caller)
        .arg(&object)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(
        std::process::Command::new(executable)
            .status()
            .unwrap()
            .success()
    );

    let accepted = std::fs::read(&object).unwrap();
    let forwarded = linear.replace("=> match r.try_get(0)", "=> match peek(in r)");
    std::fs::write(
        source,
        format!("{forwarded}\nfn peek(in r: ChunkSeq[u64]) -> Option[u64] {{ r.try_get(0) }}\n"),
    )
    .unwrap();
    let _ = std::fs::remove_file(sidecar_path(&object, ".err.txt"));
    assert_ne!(compile("linear_probe"), 0);
    assert!(read_stage2_sidecar_notes(&object).contains("stage=native_backend"));
    assert_eq!(std::fs::read(&object).unwrap(), accepted);

    let scaled =
        std::fs::read_to_string(repo().join("tests/fixtures/loops/scaled_bounds.ves")).unwrap();
    let (builders, _) = scaled.split_once("\nfn run()").unwrap();
    std::fs::write(
        package.join("src/lib.ves"),
        format!(
            "{builders}\n\
             pub fn scaled_probe(at: u64, count: u64) -> u64 {{\n\
                 handle Fail[RuntimeError] in {{\n\
                     let data = bytes(16);\n\
                     let view = data.as_slice();\n\
                     let a = rd(in view, at);\n\
                     let b = rd(in view, wrapping_add(at, 1));\n\
                     let mut output = bytes(8);\n\
                     wrapping_add(wrapping_add(a, b), pack(inout output, count))\n\
                 }} with {{ return value => value, raise(_, _) => 7777 }}\n\
             }}\n"
        ),
    )
    .unwrap();
    assert_eq!(
        compile("scaled_probe"),
        0,
        "{}",
        read_stage2_sidecar_notes(&object)
    );
    let caller = dir.join("native-scaled-bounds.c");
    let executable = dir.join("native-scaled-bounds");
    std::fs::write(
        &caller,
        "#include <stdint.h>\n\
         extern uint64_t scaled_probe(uint64_t, uint64_t);\n\
         static uint64_t read_reference(uint64_t at) {\n\
             if (at > 8) return 77;\n\
             uint64_t value = 0;\n\
             for (uint64_t i = 0; i < 8; ++i) {\n\
                 value |= (uint64_t)(uint8_t)((at + i) * 37 + 11) << (i * 8);\n\
             }\n\
             return value;\n\
         }\n\
         int main(void) {\n\
             for (uint64_t at = 0; at <= 16; ++at) {\n\
                 if (scaled_probe(at, 1) != read_reference(at) + read_reference(at + 1) + 1) return 1;\n\
             }\n\
             if (scaled_probe(UINT64_MAX, 0) != 77 + read_reference(0)) return 2;\n\
             if (scaled_probe(8, 2) != 7777) return 3;\n\
             return 0;\n\
         }\n",
    )
    .unwrap();
    let output = std::process::Command::new("cc")
        .arg(caller)
        .arg(&object)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let status = std::process::Command::new(executable).status().unwrap();
    assert!(status.success(), "scaled bounds case failed: {status}");
    native
}
