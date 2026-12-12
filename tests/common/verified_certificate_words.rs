//! Wire format consumed by the verified-codegen package. Both the self-host
//! differential and the independent Lean comparison send these exact words.
use vesper::verified_codegen::{self as verified, Lir, certificate::Certificate};

fn arith(op: verified::ArithOp) -> u64 {
    op as u64
}

fn kind(k: verified::Kind) -> u64 {
    k as u64
}

/// One row as the package reads it: `tag | op << 8 | kind << 16`, then the
/// variant's other fields in declaration order.
pub(super) fn encode_row(row: &Lir, out: &mut Vec<u64>) {
    let head = |tag: u64, op: u64, k: u64| tag | op << 8 | k << 16;
    let w = |x: u32| u64::from(x);
    let words: [u64; 4] = match *row {
        Lir::Const { dst, word } => [head(0, 0, 0), w(dst), word, 0],
        Lir::Move { dst, src } => [head(1, 0, 0), w(dst), w(src), 0],
        Lir::Arith {
            op,
            kind: k,
            dst,
            a,
            b,
        } => [head(2, arith(op), kind(k)), w(dst), w(a), w(b)],
        Lir::Wrapping {
            op,
            kind: k,
            dst,
            a,
            b,
        } => [head(3, op as u64, kind(k)), w(dst), w(a), w(b)],
        Lir::Neg { kind: k, dst, a } => [head(4, 0, kind(k)), w(dst), w(a), 0],
        Lir::Not { dst, a } => [head(5, 0, 0), w(dst), w(a), 0],
        Lir::Compare {
            cond,
            kind: k,
            dst,
            a,
            b,
        } => [head(6, cond as u64, kind(k)), w(dst), w(a), w(b)],
        Lir::FArith { op, dst, a, b } => [head(7, op as u64, 0), w(dst), w(a), w(b)],
        Lir::FNeg { dst, a } => [head(8, 0, 0), w(dst), w(a), 0],
        Lir::FCompare { cond, dst, a, b } => [head(9, cond as u64, 0), w(dst), w(a), w(b)],
        Lir::StoreOut { index, src } => [head(10, 0, 0), w(index), w(src), 0],
        Lir::LoadOut { dst, index } => [head(11, 0, 0), w(dst), w(index), 0],
        Lir::ReadOut { dst, index, mode } => [head(25, mode as u64, 0), w(dst), w(index), 0],
        Lir::LoadIn { dst, index } => [head(12, 0, 0), w(dst), w(index), 0],
        Lir::StoreIn { index, src } => [head(13, 0, 0), w(index), w(src), 0],
        Lir::LoadPtr {
            dst,
            ptr,
            offset,
            mode,
        } => [head(14, mode as u64, 0), w(dst), w(ptr), w(offset)],
        Lir::StorePtr { ptr, offset, src } => [head(15, 0, 0), w(ptr), w(offset), w(src)],
        Lir::Call { callee } => [head(16, 0, 0), w(callee), 0, 0],
        Lir::Label(l) => [head(17, 0, 0), w(l), 0, 0],
        Lir::Jump(l) => [head(18, 0, 0), w(l), 0, 0],
        Lir::BranchZero { cond, target } => [head(19, 0, 0), w(cond), w(target), 0],
        Lir::Enter { words } => [head(20, 0, 0), w(words), 0, 0],
        Lir::Return => [head(21, 0, 0), 0, 0, 0],
        Lir::Trap(k) => [head(22, k as u64, 0), 0, 0, 0],
        Lir::Bitwise {
            op,
            kind: k,
            dst,
            a,
            b,
        } => [head(24, op as u64, kind(k)), w(dst), w(a), w(b)],
        Lir::Scope { ovf, div0 } => [head(23, 0, 0), w(ovf), w(div0), 0],
    };
    out.extend(words);
}

pub(super) fn loc_key(l: verified::Loc) -> u64 {
    match l {
        verified::Loc::Slot(i) => u64::from(i),
        verified::Loc::Out(i) => 1 << 32 | u64::from(i),
        verified::Loc::In(i) => 2 << 32 | u64::from(i),
    }
}

fn fact_word(l: verified::Loc, k: verified::Kind) -> u64 {
    loc_key(l) << 3 | k as u64
}

fn put_name(name: &str, words: &mut Vec<u64>) {
    words.push(name.len() as u64);
    for chunk in name.as_bytes().chunks(8) {
        let mut b = [0u8; 8];
        b[..chunk.len()].copy_from_slice(chunk);
        words.push(u64::from_le_bytes(b));
    }
}

pub(super) fn program_words(program: &[(String, Vec<Lir>)], words: &mut Vec<u64>) {
    words.push(program.len() as u64);
    for (name, rows) in program {
        put_name(name, words);
        words.push(rows.len() as u64);
        for r in rows {
            encode_row(r, words);
        }
    }
}

pub(super) fn cert_words(cert: &Certificate, words: &mut Vec<u64>) {
    let facts = |a: &[(verified::Loc, verified::Kind)], words: &mut Vec<u64>| {
        words.push(a.len() as u64);
        words.extend(a.iter().map(|(l, k)| fact_word(*l, *k)));
    };
    words.push(cert.functions.len() as u64);
    for f in &cert.functions {
        words.push(f.annotations.len() as u64);
        for a in &f.annotations {
            facts(a, words);
        }
        facts(&f.post, words);
        words.push(f.signed_constants.len() as u64);
        words.extend(f.signed_constants.iter().map(|pc| *pc as u64));
    }
    if !cert.variants.is_empty() {
        variant_words(&cert.variants, words);
    }
}

pub(super) const WORD_MODULUS: i128 = 1 << u64::BITS;

pub(super) fn variant_words(
    states: &[verified::certificate::GuardedFunctionCertificate],
    words: &mut Vec<u64>,
) {
    const GUARD: u64 = 0;
    const VALUE: u64 = 1;
    const TEST: u64 = 2;
    let encode = |form, tag, other, integer: i128, kind| {
        let (word, negative) = if integer < 0 {
            (u64::try_from(integer + WORD_MODULUS).unwrap(), 1)
        } else {
            (u64::try_from(integer).unwrap(), 0)
        };
        [form, loc_key(tag), other, word, negative, kind]
    };
    for function in states {
        words.push(function.states.len() as u64);
        for state in &function.states {
            words.push((state.guards.len() + state.values.len() + state.tests.len()) as u64);
            for guard in &state.guards {
                words.extend(encode(
                    GUARD,
                    guard.tag,
                    loc_key(guard.payload),
                    guard.discriminant,
                    guard.kind as u64,
                ));
            }
            for &(loc, value) in &state.values {
                words.extend(encode(VALUE, loc, 0, value, 0));
            }
            for test in &state.tests {
                words.extend(encode(
                    TEST,
                    test.tag,
                    loc_key(verified::Loc::Slot(test.condition)),
                    test.discriminant,
                    0,
                ));
            }
        }
        words.push(function.post.len() as u64);
        for guard in &function.post {
            words.extend(encode(
                GUARD,
                guard.tag,
                loc_key(guard.payload),
                guard.discriminant,
                guard.kind as u64,
            ));
        }
    }
}

pub(super) fn bytes_of(words: &[u64]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}
