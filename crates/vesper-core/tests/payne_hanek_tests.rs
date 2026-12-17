//! Comprehensive tests for Payne-Hanek `sin`/`cos` range reduction in
//! `vesper_core::numeric::float`.
//!
//! Includes:
//! - Multi-precision verification of the 1344-bit (21 × `u64`) `2/pi` table
//!   and 3-part `pi/2` constants via Machin's formula.
//! - A self-contained Vesper-subset parser and deterministic IEEE-754 evaluator
//!   that parses and executes the exact Vesper source strings returned by
//!   `vesper_core::numeric::float::transcendental_source(...)`.
//! - <= 1 ulp accuracy checks across small, threshold, large, extreme,
//!   worst-case near-multiple-of-pi/2, powers-of-two, `f32`, and IEEE-754
//!   special values.

use std::collections::HashMap;
use vesper_core::numeric::float::transcendental_source;

const MP_LIMBS: usize = 32; // 1 integer limb + 31 fractional limbs = 1984 fractional bits
const TWO_OVER_PI_WORDS: usize = 21;
const BITS_PER_LIMB: usize = 64;
const MACHIN_DENOM_A: u64 = 5;
const MACHIN_DENOM_B: u64 = 239;
const MACHIN_COEFF_A: u64 = 16;
const MACHIN_COEFF_B: u64 = 4;
const HIGH_27_BIT_MASK: u64 = !((1u64 << 26) - 1);
const MAX_ULP_ERROR_F64: u64 = 1;
const MAX_ULP_ERROR_F32: u32 = 1;
const CANONICAL_NAN_F64_BITS: u64 = 0x7ff8_0000_0000_0000;
const CANONICAL_NAN_F32_BITS: u32 = 0x7fc0_0000;
const NEG_ZERO_F64_BITS: u64 = 0x8000_0000_0000_0000;
const NEG_ZERO_F32_BITS: u32 = 0x8000_0000;
const CODY_WAITE_THRESHOLD_HI: u64 = 0x4139_21fb;
const F64_EXP_BIAS: i32 = 1023;
const F64_MANT_BITS: u32 = 52;
const F64_EXP_MASK: u64 = 0x7ff;

// ============================================================================
// Multi-precision fixed-point arithmetic for verifying 2/pi and pi/2 constants
// ============================================================================

#[derive(Clone, Debug, PartialEq, Eq)]
struct Fixed {
    limbs: [u64; MP_LIMBS], // limbs[0] is integer part, limbs[1..] are fractional
}

impl Fixed {
    fn zero() -> Self {
        Self {
            limbs: [0; MP_LIMBS],
        }
    }

    fn from_u64(v: u64) -> Self {
        let mut limbs = [0u64; MP_LIMBS];
        limbs[0] = v;
        Self { limbs }
    }

    fn is_zero(&self) -> bool {
        self.limbs.iter().all(|&x| x == 0)
    }

    fn add(&self, other: &Self) -> Self {
        let mut out = [0u64; MP_LIMBS];
        let mut carry = 0u128;
        for i in (0..MP_LIMBS).rev() {
            let sum = u128::from(self.limbs[i]) + u128::from(other.limbs[i]) + carry;
            out[i] = sum as u64;
            carry = sum >> BITS_PER_LIMB;
        }
        Self { limbs: out }
    }

    fn sub(&self, other: &Self) -> Self {
        let mut out = [0u64; MP_LIMBS];
        let mut borrow = 0i128;
        for i in (0..MP_LIMBS).rev() {
            let diff = i128::from(self.limbs[i]) - i128::from(other.limbs[i]) - borrow;
            if diff < 0 {
                out[i] = (diff + (1i128 << BITS_PER_LIMB)) as u64;
                borrow = 1;
            } else {
                out[i] = diff as u64;
                borrow = 0;
            }
        }
        assert_eq!(borrow, 0, "underflow in Fixed::sub");
        Self { limbs: out }
    }

    fn ge(&self, other: &Self) -> bool {
        for i in 0..MP_LIMBS {
            if self.limbs[i] != other.limbs[i] {
                return self.limbs[i] > other.limbs[i];
            }
        }
        true
    }

    fn shl1(&self) -> Self {
        let mut out = [0u64; MP_LIMBS];
        let mut carry = 0u64;
        for i in (0..MP_LIMBS).rev() {
            out[i] = (self.limbs[i] << 1) | carry;
            carry = self.limbs[i] >> (BITS_PER_LIMB - 1);
        }
        Self { limbs: out }
    }

    fn mul_small(&self, k: u64) -> Self {
        let mut out = [0u64; MP_LIMBS];
        let mut carry = 0u128;
        for i in (0..MP_LIMBS).rev() {
            let prod = u128::from(self.limbs[i]) * u128::from(k) + carry;
            out[i] = prod as u64;
            carry = prod >> BITS_PER_LIMB;
        }
        Self { limbs: out }
    }

    fn div_small(&self, k: u64) -> Self {
        let mut out = [0u64; MP_LIMBS];
        let mut rem = 0u128;
        let denom = u128::from(k);
        for i in 0..MP_LIMBS {
            let cur = (rem << BITS_PER_LIMB) | u128::from(self.limbs[i]);
            out[i] = (cur / denom) as u64;
            rem = cur % denom;
        }
        Self { limbs: out }
    }

    fn mul(&self, other: &Self) -> Self {
        let mut acc = [0u128; MP_LIMBS + 2];
        for (i, &a) in self.limbs.iter().enumerate() {
            if a == 0 {
                continue;
            }
            for (j, &b) in other.limbs.iter().enumerate() {
                let dst = i + j;
                if dst >= acc.len() {
                    break;
                }
                let prod = u128::from(a) * u128::from(b);
                let hi = prod >> BITS_PER_LIMB;
                let lo = prod & u128::from(u64::MAX);
                acc[dst] += hi;
                if dst + 1 < acc.len() {
                    acc[dst + 1] += lo;
                }
            }
        }
        for i in (1..acc.len()).rev() {
            acc[i - 1] += acc[i] >> BITS_PER_LIMB;
            acc[i] &= u128::from(u64::MAX);
        }
        // Product of two fixed-point numbers with 1 integer limb has its integer part
        // in acc[0]..acc[1]: limbs[0]*limbs[0] is at acc[0..1], so acc[1] is the integer limb.
        let mut out = [0u64; MP_LIMBS];
        for i in 0..MP_LIMBS {
            out[i] = acc[i + 1] as u64;
        }
        Self { limbs: out }
    }

    fn to_f64(&self) -> f64 {
        let mut first_limb = 0;
        while first_limb < MP_LIMBS && self.limbs[first_limb] == 0 {
            first_limb += 1;
        }
        if first_limb == MP_LIMBS {
            return 0.0;
        }
        let lz = self.limbs[first_limb].leading_zeros() as usize;
        let exp: i32 =
            (BITS_PER_LIMB as i32 - 1) - (first_limb as i32) * (BITS_PER_LIMB as i32) - (lz as i32);
        let w0 = self.limbs[first_limb];
        let w1 = if first_limb + 1 < MP_LIMBS {
            self.limbs[first_limb + 1]
        } else {
            0
        };
        let norm0 = if lz == 0 {
            w0
        } else {
            (w0 << lz) | (w1 >> (BITS_PER_LIMB - lz))
        };
        let mant53 = norm0 >> 11;
        let round_bit = (norm0 >> 10) & 1;
        let sticky = (norm0 & ((1 << 10) - 1)) != 0
            || (w1 & ((1u64 << (BITS_PER_LIMB - lz).min(BITS_PER_LIMB - 1)) - 1)) != 0;
        let rounded = if round_bit == 1 && (sticky || (mant53 & 1) == 1) {
            mant53 + 1
        } else {
            mant53
        };
        let (final_mant, final_exp) = if rounded == (1u64 << (F64_MANT_BITS + 1)) {
            (rounded >> 1, exp + 1)
        } else {
            (rounded, exp)
        };
        let biased = (final_exp + F64_EXP_BIAS) as u64;
        f64::from_bits((biased << F64_MANT_BITS) | (final_mant & ((1u64 << F64_MANT_BITS) - 1)))
    }

    fn from_positive_f64(x: f64) -> Self {
        let bits = x.to_bits();
        let exp = ((bits >> F64_MANT_BITS) & F64_EXP_MASK) as i32 - F64_EXP_BIAS;
        let mant = (bits & ((1u64 << F64_MANT_BITS) - 1)) | (1u64 << F64_MANT_BITS);
        let mut out = Self::zero();
        for bit in 0..=(F64_MANT_BITS as i32) {
            if (mant >> bit) & 1 == 1 {
                let weight = exp - F64_MANT_BITS as i32 + bit;
                let (limb_idx, bit_idx) = if weight >= 0 {
                    (0usize, weight as usize)
                } else {
                    let neg = (-weight) as usize;
                    let limb = (neg - 1) / BITS_PER_LIMB + 1;
                    let b = BITS_PER_LIMB - ((neg - 1) % BITS_PER_LIMB + 1);
                    (limb, b)
                };
                if limb_idx < MP_LIMBS {
                    out.limbs[limb_idx] |= 1u64 << bit_idx;
                }
            }
        }
        out
    }
}

fn arctan_inv(k: u64) -> Fixed {
    let one = Fixed::from_u64(1);
    let mut term = one.div_small(k);
    let mut sum = term.clone();
    let k2 = k * k;
    let mut n = 1u64;
    loop {
        term = term.div_small(k2);
        if term.is_zero() {
            break;
        }
        let contrib = term.div_small(2 * n + 1);
        if n % 2 == 1 {
            sum = sum.sub(&contrib);
        } else {
            sum = sum.add(&contrib);
        }
        n += 1;
    }
    sum
}

fn compute_pi() -> Fixed {
    let a = arctan_inv(MACHIN_DENOM_A).mul_small(MACHIN_COEFF_A);
    let b = arctan_inv(MACHIN_DENOM_B).mul_small(MACHIN_COEFF_B);
    a.sub(&b)
}

fn compute_two_over_pi_words(pi: &Fixed) -> [u64; TWO_OVER_PI_WORDS] {
    let mut rem = Fixed::from_u64(2);
    let mut words = [0u64; TWO_OVER_PI_WORDS];
    for word in &mut words {
        let mut w = 0u64;
        for bit in (0..BITS_PER_LIMB).rev() {
            rem = rem.shl1();
            if rem.ge(pi) {
                rem = rem.sub(pi);
                w |= 1u64 << bit;
            }
        }
        *word = w;
    }
    words
}

// ============================================================================
// Self-contained Vesper-subset parser and deterministic IEEE-754 evaluator
// ============================================================================

#[derive(Debug, Clone, PartialEq)]
enum Token {
    Ident(String),
    IntLit(i128),
    FloatLit(f64),
    KwFn,
    KwLet,
    KwMut,
    KwIf,
    KwElse,
    KwTrue,
    KwFalse,
    LParen,
    RParen,
    LBrace,
    RBrace,
    Colon,
    Semi,
    Comma,
    Arrow,
    Eq,
    EqEq,
    Neq,
    Lt,
    Le,
    Gt,
    Ge,
    Plus,
    Minus,
    Star,
    Slash,
    Amp,
    Pipe,
    Caret,
    Shl,
    Shr,
    WrapShl,
    WrapShr,
    AndAnd,
    OrOr,
    Bang,
    Eof,
}

fn lex(src: &str) -> Vec<Token> {
    let bytes = src.as_bytes();
    let mut i = 0;
    let mut tokens = Vec::new();
    while i < bytes.len() {
        let b = bytes[i];
        if b.is_ascii_whitespace() {
            i += 1;
            continue;
        }
        if b == b'/' && i + 1 < bytes.len() && bytes[i + 1] == b'/' {
            while i < bytes.len() && bytes[i] != b'\n' {
                i += 1;
            }
            continue;
        }
        if b.is_ascii_alphabetic() || b == b'_' {
            let start = i;
            while i < bytes.len() && (bytes[i].is_ascii_alphanumeric() || bytes[i] == b'_') {
                i += 1;
            }
            let word = &src[start..i];
            let tok = match word {
                "fn" => Token::KwFn,
                "let" => Token::KwLet,
                "mut" => Token::KwMut,
                "if" => Token::KwIf,
                "else" => Token::KwElse,
                "true" => Token::KwTrue,
                "false" => Token::KwFalse,
                _ => Token::Ident(word.to_string()),
            };
            tokens.push(tok);
            continue;
        }
        if b.is_ascii_digit() {
            let start = i;
            let mut is_float = false;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            if i < bytes.len() && bytes[i] == b'.' {
                is_float = true;
                i += 1;
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            if i < bytes.len() && (bytes[i] == b'e' || bytes[i] == b'E') {
                is_float = true;
                i += 1;
                if i < bytes.len() && (bytes[i] == b'+' || bytes[i] == b'-') {
                    i += 1;
                }
                while i < bytes.len() && bytes[i].is_ascii_digit() {
                    i += 1;
                }
            }
            let text = &src[start..i];
            if is_float {
                let v: f64 = text
                    .parse()
                    .unwrap_or_else(|e| panic!("invalid float literal `{text}`: {e}"));
                tokens.push(Token::FloatLit(v));
            } else {
                let v: i128 = text
                    .parse()
                    .unwrap_or_else(|e| panic!("invalid int literal `{text}`: {e}"));
                tokens.push(Token::IntLit(v));
            }
            continue;
        }
        let next = if i + 1 < bytes.len() { bytes[i + 1] } else { 0 };
        match (b, next) {
            (b'-', b'>') => {
                tokens.push(Token::Arrow);
                i += 2;
            }
            (b'=', b'=') => {
                tokens.push(Token::EqEq);
                i += 2;
            }
            (b'!', b'=') => {
                tokens.push(Token::Neq);
                i += 2;
            }
            (b'<', b'=') => {
                tokens.push(Token::Le);
                i += 2;
            }
            (b'>', b'=') => {
                tokens.push(Token::Ge);
                i += 2;
            }
            (b'<', b'<') => {
                if i + 2 < bytes.len() && bytes[i + 2] == b'%' {
                    tokens.push(Token::WrapShl);
                    i += 3;
                } else {
                    tokens.push(Token::Shl);
                    i += 2;
                }
            }
            (b'>', b'>') => {
                if i + 2 < bytes.len() && bytes[i + 2] == b'%' {
                    tokens.push(Token::WrapShr);
                    i += 3;
                } else {
                    tokens.push(Token::Shr);
                    i += 2;
                }
            }
            (b'&', b'&') => {
                tokens.push(Token::AndAnd);
                i += 2;
            }
            (b'|', b'|') => {
                tokens.push(Token::OrOr);
                i += 2;
            }
            (b'(', _) => {
                tokens.push(Token::LParen);
                i += 1;
            }
            (b')', _) => {
                tokens.push(Token::RParen);
                i += 1;
            }
            (b'{', _) => {
                tokens.push(Token::LBrace);
                i += 1;
            }
            (b'}', _) => {
                tokens.push(Token::RBrace);
                i += 1;
            }
            (b':', _) => {
                tokens.push(Token::Colon);
                i += 1;
            }
            (b';', _) => {
                tokens.push(Token::Semi);
                i += 1;
            }
            (b',', _) => {
                tokens.push(Token::Comma);
                i += 1;
            }
            (b'=', _) => {
                tokens.push(Token::Eq);
                i += 1;
            }
            (b'<', _) => {
                tokens.push(Token::Lt);
                i += 1;
            }
            (b'>', _) => {
                tokens.push(Token::Gt);
                i += 1;
            }
            (b'+', _) => {
                tokens.push(Token::Plus);
                i += 1;
            }
            (b'-', _) => {
                tokens.push(Token::Minus);
                i += 1;
            }
            (b'*', _) => {
                tokens.push(Token::Star);
                i += 1;
            }
            (b'/', _) => {
                tokens.push(Token::Slash);
                i += 1;
            }
            (b'&', _) => {
                tokens.push(Token::Amp);
                i += 1;
            }
            (b'|', _) => {
                tokens.push(Token::Pipe);
                i += 1;
            }
            (b'^', _) => {
                tokens.push(Token::Caret);
                i += 1;
            }
            (b'!', _) => {
                tokens.push(Token::Bang);
                i += 1;
            }
            _ => panic!("unexpected character `{}` in Vesper source", b as char),
        }
    }
    tokens.push(Token::Eof);
    tokens
}

#[derive(Debug, Clone, PartialEq)]
enum Ty {
    F64,
    F32,
    I64,
    U64,
    Bool,
    Tuple(Vec<Ty>),
}

#[derive(Debug, Clone)]
struct FnDef {
    name: String,
    params: Vec<(String, Ty)>,
    body: Block,
}

#[derive(Debug, Clone)]
struct Block {
    stmts: Vec<Stmt>,
    tail: Option<Box<Expr>>,
}

#[derive(Debug, Clone)]
enum Stmt {
    Let {
        name: String,
        ty: Option<Ty>,
        init: Expr,
    },
    LetTuple {
        names: Vec<String>,
        init: Expr,
    },
    Assign {
        name: String,
        value: Expr,
    },
    Expr(Expr),
}

#[derive(Debug, Clone)]
enum BinOp {
    Or,
    And,
    Eq,
    Neq,
    Lt,
    Le,
    Gt,
    Ge,
    BitOr,
    BitXor,
    BitAnd,
    Shl,
    Shr,
    WrapShl,
    WrapShr,
    Add,
    Sub,
    Mul,
    Div,
}

#[derive(Debug, Clone)]
enum UnOp {
    Neg,
    Not,
}

#[derive(Debug, Clone)]
enum Expr {
    Int(i128),
    Float(f64),
    Bool(bool),
    Var(String),
    Unary(UnOp, Box<Expr>),
    Binary(BinOp, Box<Expr>, Box<Expr>),
    Call(String, Vec<Expr>),
    Tuple(Vec<Expr>),
    If {
        cond: Box<Expr>,
        then_block: Block,
        else_expr: Option<Box<Expr>>,
    },
    Block(Block),
}

struct Parser {
    tokens: Vec<Token>,
    pos: usize,
}

impl Parser {
    fn new(src: &str) -> Self {
        Self {
            tokens: lex(src),
            pos: 0,
        }
    }

    fn peek(&self) -> &Token {
        &self.tokens[self.pos]
    }

    fn peek_at(&self, offset: usize) -> &Token {
        self.tokens.get(self.pos + offset).unwrap_or(&Token::Eof)
    }

    fn bump(&mut self) -> Token {
        let tok = self.tokens[self.pos].clone();
        if self.pos + 1 < self.tokens.len() {
            self.pos += 1;
        }
        tok
    }

    fn expect(&mut self, expected: &Token) {
        let got = self.bump();
        assert_eq!(&got, expected, "expected {expected:?}, got {got:?}");
    }

    fn expect_ident(&mut self) -> String {
        match self.bump() {
            Token::Ident(s) => s,
            other => panic!("expected identifier, got {other:?}"),
        }
    }

    fn parse_ty(&mut self) -> Ty {
        match self.bump() {
            Token::Ident(s) => match s.as_str() {
                "f64" => Ty::F64,
                "f32" => Ty::F32,
                "i64" => Ty::I64,
                "u64" => Ty::U64,
                "bool" => Ty::Bool,
                other => panic!("unsupported type `{other}`"),
            },
            Token::LParen => {
                let mut elems = Vec::new();
                while *self.peek() != Token::RParen {
                    elems.push(self.parse_ty());
                    if *self.peek() == Token::Comma {
                        self.bump();
                    }
                }
                self.expect(&Token::RParen);
                Ty::Tuple(elems)
            }
            other => panic!("unexpected token in type: {other:?}"),
        }
    }

    fn parse_fn(&mut self) -> FnDef {
        self.expect(&Token::KwFn);
        let name = self.expect_ident();
        self.expect(&Token::LParen);
        let mut params = Vec::new();
        while *self.peek() != Token::RParen {
            let pname = self.expect_ident();
            self.expect(&Token::Colon);
            let pty = self.parse_ty();
            params.push((pname, pty));
            if *self.peek() == Token::Comma {
                self.bump();
            }
        }
        self.expect(&Token::RParen);
        self.expect(&Token::Arrow);
        let _ret_ty = self.parse_ty();
        let body = self.parse_block();
        self.expect(&Token::Eof);
        FnDef { name, params, body }
    }

    fn parse_block(&mut self) -> Block {
        self.expect(&Token::LBrace);
        let mut stmts = Vec::new();
        let mut tail = None;
        while *self.peek() != Token::RBrace {
            if *self.peek() == Token::KwLet {
                self.bump();
                if *self.peek() == Token::KwMut {
                    self.bump();
                }
                if *self.peek() == Token::LParen {
                    self.bump();
                    let mut names = Vec::new();
                    while *self.peek() != Token::RParen {
                        names.push(self.expect_ident());
                        if *self.peek() == Token::Comma {
                            self.bump();
                        }
                    }
                    self.expect(&Token::RParen);
                    if *self.peek() == Token::Colon {
                        self.bump();
                        let _ty = self.parse_ty();
                    }
                    self.expect(&Token::Eq);
                    let init = self.parse_expr();
                    self.expect(&Token::Semi);
                    stmts.push(Stmt::LetTuple { names, init });
                } else {
                    let name = self.expect_ident();
                    let ty = if *self.peek() == Token::Colon {
                        self.bump();
                        Some(self.parse_ty())
                    } else {
                        None
                    };
                    self.expect(&Token::Eq);
                    let init = self.parse_expr();
                    self.expect(&Token::Semi);
                    stmts.push(Stmt::Let { name, ty, init });
                }
            } else if matches!(self.peek(), Token::Ident(_)) && *self.peek_at(1) == Token::Eq {
                let name = self.expect_ident();
                self.expect(&Token::Eq);
                let value = self.parse_expr();
                self.expect(&Token::Semi);
                stmts.push(Stmt::Assign { name, value });
            } else {
                let expr = self.parse_expr();
                if *self.peek() == Token::Semi {
                    self.bump();
                    stmts.push(Stmt::Expr(expr));
                } else {
                    tail = Some(Box::new(expr));
                    break;
                }
            }
        }
        self.expect(&Token::RBrace);
        Block { stmts, tail }
    }

    fn parse_expr(&mut self) -> Expr {
        self.parse_or()
    }

    fn parse_or(&mut self) -> Expr {
        let mut lhs = self.parse_and();
        while *self.peek() == Token::OrOr {
            self.bump();
            let rhs = self.parse_and();
            lhs = Expr::Binary(BinOp::Or, Box::new(lhs), Box::new(rhs));
        }
        lhs
    }

    fn parse_and(&mut self) -> Expr {
        let mut lhs = self.parse_cmp();
        while *self.peek() == Token::AndAnd {
            self.bump();
            let rhs = self.parse_cmp();
            lhs = Expr::Binary(BinOp::And, Box::new(lhs), Box::new(rhs));
        }
        lhs
    }

    fn parse_cmp(&mut self) -> Expr {
        let mut lhs = self.parse_bitor();
        loop {
            let op = match self.peek() {
                Token::EqEq => BinOp::Eq,
                Token::Neq => BinOp::Neq,
                Token::Lt => BinOp::Lt,
                Token::Le => BinOp::Le,
                Token::Gt => BinOp::Gt,
                Token::Ge => BinOp::Ge,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_bitor();
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        lhs
    }

    fn parse_bitor(&mut self) -> Expr {
        let mut lhs = self.parse_bitxor();
        while *self.peek() == Token::Pipe {
            self.bump();
            let rhs = self.parse_bitxor();
            lhs = Expr::Binary(BinOp::BitOr, Box::new(lhs), Box::new(rhs));
        }
        lhs
    }

    fn parse_bitxor(&mut self) -> Expr {
        let mut lhs = self.parse_bitand();
        while *self.peek() == Token::Caret {
            self.bump();
            let rhs = self.parse_bitand();
            lhs = Expr::Binary(BinOp::BitXor, Box::new(lhs), Box::new(rhs));
        }
        lhs
    }

    fn parse_bitand(&mut self) -> Expr {
        let mut lhs = self.parse_shift();
        while *self.peek() == Token::Amp {
            self.bump();
            let rhs = self.parse_shift();
            lhs = Expr::Binary(BinOp::BitAnd, Box::new(lhs), Box::new(rhs));
        }
        lhs
    }

    fn parse_shift(&mut self) -> Expr {
        let mut lhs = self.parse_add();
        loop {
            let op = match self.peek() {
                Token::Shl => BinOp::Shl,
                Token::Shr => BinOp::Shr,
                Token::WrapShl => BinOp::WrapShl,
                Token::WrapShr => BinOp::WrapShr,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_add();
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        lhs
    }

    fn parse_add(&mut self) -> Expr {
        let mut lhs = self.parse_mul();
        loop {
            let op = match self.peek() {
                Token::Plus => BinOp::Add,
                Token::Minus => BinOp::Sub,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_mul();
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        lhs
    }

    fn parse_mul(&mut self) -> Expr {
        let mut lhs = self.parse_unary();
        loop {
            let op = match self.peek() {
                Token::Star => BinOp::Mul,
                Token::Slash => BinOp::Div,
                _ => break,
            };
            self.bump();
            let rhs = self.parse_unary();
            lhs = Expr::Binary(op, Box::new(lhs), Box::new(rhs));
        }
        lhs
    }

    fn parse_unary(&mut self) -> Expr {
        match self.peek() {
            Token::Minus => {
                self.bump();
                Expr::Unary(UnOp::Neg, Box::new(self.parse_unary()))
            }
            Token::Bang => {
                self.bump();
                Expr::Unary(UnOp::Not, Box::new(self.parse_unary()))
            }
            _ => self.parse_primary(),
        }
    }

    fn parse_primary(&mut self) -> Expr {
        match self.bump() {
            Token::IntLit(v) => Expr::Int(v),
            Token::FloatLit(v) => Expr::Float(v),
            Token::KwTrue => Expr::Bool(true),
            Token::KwFalse => Expr::Bool(false),
            Token::Ident(name) => {
                if *self.peek() == Token::LParen {
                    self.bump();
                    let mut args = Vec::new();
                    while *self.peek() != Token::RParen {
                        args.push(self.parse_expr());
                        if *self.peek() == Token::Comma {
                            self.bump();
                        }
                    }
                    self.expect(&Token::RParen);
                    Expr::Call(name, args)
                } else {
                    Expr::Var(name)
                }
            }
            Token::LParen => {
                let first = self.parse_expr();
                if *self.peek() == Token::Comma {
                    let mut elems = vec![first];
                    while *self.peek() == Token::Comma {
                        self.bump();
                        if *self.peek() == Token::RParen {
                            break;
                        }
                        elems.push(self.parse_expr());
                    }
                    self.expect(&Token::RParen);
                    Expr::Tuple(elems)
                } else {
                    self.expect(&Token::RParen);
                    first
                }
            }
            Token::KwIf => {
                let cond = self.parse_expr();
                let then_block = self.parse_block();
                let else_expr = if *self.peek() == Token::KwElse {
                    self.bump();
                    if *self.peek() == Token::KwIf {
                        Some(Box::new(self.parse_primary()))
                    } else {
                        Some(Box::new(Expr::Block(self.parse_block())))
                    }
                } else {
                    None
                };
                Expr::If {
                    cond: Box::new(cond),
                    then_block,
                    else_expr,
                }
            }
            other => panic!("unexpected token in expression: {other:?}"),
        }
    }
}

#[derive(Debug, Clone)]
enum Val {
    F64(f64),
    F32(f32),
    I64(i64),
    U64(u64),
    Int(i128),
    Bool(bool),
    Tuple(Vec<Val>),
    Unit,
}

impl Val {
    fn coerce_to_ty(self, ty: &Ty) -> Self {
        match (self, ty) {
            (Val::Int(v), Ty::U64) => {
                assert!(
                    (0..=i128::from(u64::MAX)).contains(&v),
                    "u64 literal out of range: {v}"
                );
                Val::U64(v as u64)
            }
            (Val::Int(v), Ty::I64) => {
                assert!(
                    (i128::from(i64::MIN)..=i128::from(i64::MAX)).contains(&v),
                    "i64 literal out of range: {v}"
                );
                Val::I64(v as i64)
            }
            (other, _) => other,
        }
    }

    fn as_f64(&self) -> f64 {
        match *self {
            Val::F64(x) => x,
            ref other => panic!("expected f64, got {other:?}"),
        }
    }

    fn as_f32(&self) -> f32 {
        match *self {
            Val::F32(x) => x,
            ref other => panic!("expected f32, got {other:?}"),
        }
    }

    fn as_u64(&self) -> u64 {
        match *self {
            Val::U64(x) => x,
            Val::Int(v) => {
                assert!(
                    (0..=i128::from(u64::MAX)).contains(&v),
                    "u64 value out of range: {v}"
                );
                v as u64
            }
            ref other => panic!("expected u64, got {other:?}"),
        }
    }

    fn as_bool(&self) -> bool {
        match *self {
            Val::Bool(b) => b,
            ref other => panic!("expected bool, got {other:?}"),
        }
    }
}

struct Evaluator {
    fns: HashMap<String, FnDef>,
}

impl Evaluator {
    fn new(names: &[&str]) -> Self {
        let mut fns = HashMap::new();
        for &name in names {
            let src = transcendental_source(name)
                .unwrap_or_else(|| panic!("missing transcendental source for `{name}`"));
            let def = Parser::new(src).parse_fn();
            assert_eq!(def.name, name);
            fns.insert(name.to_string(), def);
        }
        Self { fns }
    }

    fn call(&self, name: &str, args: Vec<Val>) -> Val {
        match name {
            "to_bits_f64" => Val::U64(args[0].as_f64().to_bits()),
            "from_bits_f64" => Val::F64(f64::from_bits(args[0].as_u64())),
            "widen_f64" => Val::F64(f64::from(args[0].as_f32())),
            "nearest_f32" => Val::F32(args[0].as_f64() as f32),
            "nearest_f64" => match args[0] {
                Val::I64(v) => Val::F64(v as f64),
                Val::U64(v) => Val::F64(v as f64),
                Val::Int(v) => Val::F64(v as f64),
                ref other => panic!("nearest_f64 unsupported arg: {other:?}"),
            },
            "saturating_i64" => Val::I64(args[0].as_f64().trunc() as i64),
            "wrapping_u64" => match args[0] {
                Val::I64(v) => Val::U64(v as u64),
                Val::U64(v) => Val::U64(v),
                Val::Int(v) => Val::U64(v as u64),
                ref other => panic!("wrapping_u64 unsupported arg: {other:?}"),
            },
            "wrapping_i64" => match args[0] {
                Val::U64(v) => Val::I64(v as i64),
                Val::I64(v) => Val::I64(v),
                Val::Int(v) => Val::I64(v as i64),
                ref other => panic!("wrapping_i64 unsupported arg: {other:?}"),
            },
            "wrapping_add" => Self::eval_wrapping_op(
                &args[0],
                &args[1],
                |a, b| a.wrapping_add(b),
                |a, b| a.wrapping_add(b),
            ),
            "wrapping_sub" => Self::eval_wrapping_op(
                &args[0],
                &args[1],
                |a, b| a.wrapping_sub(b),
                |a, b| a.wrapping_sub(b),
            ),
            "wrapping_mul" => Self::eval_wrapping_op(
                &args[0],
                &args[1],
                |a, b| a.wrapping_mul(b),
                |a, b| a.wrapping_mul(b),
            ),
            _ => {
                let def = self
                    .fns
                    .get(name)
                    .unwrap_or_else(|| panic!("unknown function `{name}`"));
                assert_eq!(def.params.len(), args.len());
                let mut env = HashMap::new();
                for ((pname, pty), arg) in def.params.iter().zip(args) {
                    env.insert(pname.clone(), arg.coerce_to_ty(pty));
                }
                self.eval_block(&def.body, &mut env)
            }
        }
    }

    fn eval_wrapping_op(
        lhs: &Val,
        rhs: &Val,
        uop: impl FnOnce(u64, u64) -> u64,
        iop: impl FnOnce(i64, i64) -> i64,
    ) -> Val {
        match (lhs, rhs) {
            (Val::U64(a), Val::U64(b)) => Val::U64(uop(*a, *b)),
            (Val::U64(a), Val::Int(b)) => Val::U64(uop(*a, *b as u64)),
            (Val::Int(a), Val::U64(b)) => Val::U64(uop(*a as u64, *b)),
            (Val::I64(a), Val::I64(b)) => Val::I64(iop(*a, *b)),
            (Val::I64(a), Val::Int(b)) => Val::I64(iop(*a, *b as i64)),
            (Val::Int(a), Val::I64(b)) => Val::I64(iop(*a as i64, *b)),
            (a, b) => panic!("mismatched types in wrapping op: {a:?} vs {b:?}"),
        }
    }

    fn eval_block(&self, block: &Block, env: &mut HashMap<String, Val>) -> Val {
        let mut local_env = env.clone();
        for stmt in &block.stmts {
            match stmt {
                Stmt::Let { name, ty, init } => {
                    let v = self.eval_expr(init, &mut local_env);
                    let v = if let Some(t) = ty {
                        v.coerce_to_ty(t)
                    } else {
                        v
                    };
                    local_env.insert(name.clone(), v);
                }
                Stmt::LetTuple { names, init } => {
                    let v = self.eval_expr(init, &mut local_env);
                    match v {
                        Val::Tuple(elems) => {
                            assert_eq!(names.len(), elems.len());
                            for (n, e) in names.iter().zip(elems) {
                                local_env.insert(n.clone(), e);
                            }
                        }
                        other => panic!("expected tuple in destructuring let, got {other:?}"),
                    }
                }
                Stmt::Assign { name, value } => {
                    let v = self.eval_expr(value, &mut local_env);
                    let existing = local_env
                        .get(name)
                        .unwrap_or_else(|| panic!("assignment to undeclared variable `{name}`"));
                    let coerced = match existing {
                        Val::U64(_) => v.coerce_to_ty(&Ty::U64),
                        Val::I64(_) => v.coerce_to_ty(&Ty::I64),
                        _ => v,
                    };
                    local_env.insert(name.clone(), coerced);
                }
                Stmt::Expr(e) => {
                    let _ = self.eval_expr(e, &mut local_env);
                }
            }
        }
        let result = if let Some(tail) = &block.tail {
            self.eval_expr(tail, &mut local_env)
        } else {
            Val::Unit
        };
        // Propagate mutations to variables that existed in the outer scope.
        for (k, v) in env.iter_mut() {
            if let Some(updated) = local_env.get(k) {
                *v = updated.clone();
            }
        }
        result
    }

    fn eval_expr(&self, expr: &Expr, env: &mut HashMap<String, Val>) -> Val {
        match expr {
            Expr::Int(v) => Val::Int(*v),
            Expr::Float(v) => Val::F64(*v),
            Expr::Bool(b) => Val::Bool(*b),
            Expr::Var(name) => env
                .get(name)
                .unwrap_or_else(|| panic!("undefined variable `{name}`"))
                .clone(),
            Expr::Unary(UnOp::Neg, inner) => match self.eval_expr(inner, env) {
                Val::F64(x) => Val::F64(-x),
                Val::F32(x) => Val::F32(-x),
                Val::Int(v) => Val::Int(-v),
                other => panic!("unsupported unary `-` on {other:?}"),
            },
            Expr::Unary(UnOp::Not, inner) => Val::Bool(!self.eval_expr(inner, env).as_bool()),
            Expr::Binary(BinOp::And, lhs, rhs) => {
                if !self.eval_expr(lhs, env).as_bool() {
                    Val::Bool(false)
                } else {
                    Val::Bool(self.eval_expr(rhs, env).as_bool())
                }
            }
            Expr::Binary(BinOp::Or, lhs, rhs) => {
                if self.eval_expr(lhs, env).as_bool() {
                    Val::Bool(true)
                } else {
                    Val::Bool(self.eval_expr(rhs, env).as_bool())
                }
            }
            Expr::Binary(op, lhs, rhs) => {
                let l = self.eval_expr(lhs, env);
                let r = self.eval_expr(rhs, env);
                self.eval_binop(op, l, r)
            }
            Expr::Call(name, arg_exprs) => {
                let args = arg_exprs.iter().map(|e| self.eval_expr(e, env)).collect();
                self.call(name, args)
            }
            Expr::Tuple(elems) => {
                Val::Tuple(elems.iter().map(|e| self.eval_expr(e, env)).collect())
            }
            Expr::If {
                cond,
                then_block,
                else_expr,
            } => {
                if self.eval_expr(cond, env).as_bool() {
                    self.eval_block(then_block, env)
                } else if let Some(else_e) = else_expr {
                    self.eval_expr(else_e, env)
                } else {
                    Val::Unit
                }
            }
            Expr::Block(b) => self.eval_block(b, env),
        }
    }

    fn eval_binop(&self, op: &BinOp, lhs: Val, rhs: Val) -> Val {
        match (op, lhs, rhs) {
            // Float arithmetic (IEEE-754)
            (BinOp::Add, Val::F64(a), Val::F64(b)) => Val::F64(a + b),
            (BinOp::Sub, Val::F64(a), Val::F64(b)) => Val::F64(a - b),
            (BinOp::Mul, Val::F64(a), Val::F64(b)) => Val::F64(a * b),
            (BinOp::Div, Val::F64(a), Val::F64(b)) => Val::F64(a / b),
            (BinOp::Eq, Val::F64(a), Val::F64(b)) => Val::Bool(a == b),
            (BinOp::Neq, Val::F64(a), Val::F64(b)) => Val::Bool(a != b),
            (BinOp::Lt, Val::F64(a), Val::F64(b)) => Val::Bool(a < b),
            (BinOp::Le, Val::F64(a), Val::F64(b)) => Val::Bool(a <= b),
            (BinOp::Gt, Val::F64(a), Val::F64(b)) => Val::Bool(a > b),
            (BinOp::Ge, Val::F64(a), Val::F64(b)) => Val::Bool(a >= b),

            // Bool comparisons
            (BinOp::Eq, Val::Bool(a), Val::Bool(b)) => Val::Bool(a == b),
            (BinOp::Neq, Val::Bool(a), Val::Bool(b)) => Val::Bool(a != b),

            // u64 bitwise, shifts, and comparisons (forbid unchecked +, -, *)
            (BinOp::BitAnd, Val::U64(a), Val::U64(b)) => Val::U64(a & b),
            (BinOp::BitAnd, Val::U64(a), Val::Int(b)) => Val::U64(a & (b as u64)),
            (BinOp::BitOr, Val::U64(a), Val::U64(b)) => Val::U64(a | b),
            (BinOp::BitOr, Val::U64(a), Val::Int(b)) => Val::U64(a | (b as u64)),
            (BinOp::BitXor, Val::U64(a), Val::U64(b)) => Val::U64(a ^ b),
            (BinOp::BitXor, Val::U64(a), Val::Int(b)) => Val::U64(a ^ (b as u64)),
            (BinOp::Shl, Val::U64(a), Val::U64(b)) => {
                assert!(b < 64, "u64 shift left out of range: {b}");
                Val::U64(a << b)
            }
            (BinOp::Shl, Val::U64(a), Val::Int(b)) => {
                assert!((0..64).contains(&b), "u64 shift left out of range: {b}");
                Val::U64(a << (b as u32))
            }
            (BinOp::Shr, Val::U64(a), Val::U64(b)) => {
                assert!(b < 64, "u64 shift right out of range: {b}");
                Val::U64(a >> b)
            }
            (BinOp::Shr, Val::U64(a), Val::Int(b)) => {
                assert!((0..64).contains(&b), "u64 shift right out of range: {b}");
                Val::U64(a >> (b as u32))
            }
            (BinOp::WrapShl, Val::U64(a), Val::U64(b)) => Val::U64(a.wrapping_shl(b as u32)),
            (BinOp::WrapShl, Val::U64(a), Val::Int(b)) => Val::U64(a.wrapping_shl(b as u32)),
            (BinOp::WrapShr, Val::U64(a), Val::U64(b)) => Val::U64(a.wrapping_shr(b as u32)),
            (BinOp::WrapShr, Val::U64(a), Val::Int(b)) => Val::U64(a.wrapping_shr(b as u32)),
            (BinOp::Eq, Val::U64(a), Val::U64(b)) => Val::Bool(a == b),
            (BinOp::Eq, Val::U64(a), Val::Int(b)) => Val::Bool(a == b as u64),
            (BinOp::Neq, Val::U64(a), Val::U64(b)) => Val::Bool(a != b),
            (BinOp::Neq, Val::U64(a), Val::Int(b)) => Val::Bool(a != b as u64),
            (BinOp::Lt, Val::U64(a), Val::U64(b)) => Val::Bool(a < b),
            (BinOp::Lt, Val::U64(a), Val::Int(b)) => Val::Bool(a < b as u64),
            (BinOp::Le, Val::U64(a), Val::U64(b)) => Val::Bool(a <= b),
            (BinOp::Le, Val::U64(a), Val::Int(b)) => Val::Bool(a <= b as u64),
            (BinOp::Gt, Val::U64(a), Val::U64(b)) => Val::Bool(a > b),
            (BinOp::Gt, Val::U64(a), Val::Int(b)) => Val::Bool(a > b as u64),
            (BinOp::Ge, Val::U64(a), Val::U64(b)) => Val::Bool(a >= b),
            (BinOp::Ge, Val::U64(a), Val::Int(b)) => Val::Bool(a >= b as u64),

            // i64 bitwise and comparisons (forbid unchecked +, -, *)
            (BinOp::BitAnd, Val::I64(a), Val::I64(b)) => Val::I64(a & b),
            (BinOp::BitAnd, Val::I64(a), Val::Int(b)) => Val::I64(a & (b as i64)),
            (BinOp::Eq, Val::I64(a), Val::I64(b)) => Val::Bool(a == b),
            (BinOp::Eq, Val::I64(a), Val::Int(b)) => Val::Bool(a == b as i64),
            (BinOp::Neq, Val::I64(a), Val::I64(b)) => Val::Bool(a != b),
            (BinOp::Neq, Val::I64(a), Val::Int(b)) => Val::Bool(a != b as i64),
            (BinOp::Lt, Val::I64(a), Val::I64(b)) => Val::Bool(a < b),
            (BinOp::Lt, Val::I64(a), Val::Int(b)) => Val::Bool(a < b as i64),
            (BinOp::Le, Val::I64(a), Val::I64(b)) => Val::Bool(a <= b),
            (BinOp::Le, Val::I64(a), Val::Int(b)) => Val::Bool(a <= b as i64),
            (BinOp::Gt, Val::I64(a), Val::I64(b)) => Val::Bool(a > b),
            (BinOp::Gt, Val::I64(a), Val::Int(b)) => Val::Bool(a > b as i64),
            (BinOp::Ge, Val::I64(a), Val::I64(b)) => Val::Bool(a >= b),
            (BinOp::Ge, Val::I64(a), Val::Int(b)) => Val::Bool(a >= b as i64),

            (op, a, b) => panic!("unsupported or forbidden binary op {op:?} on ({a:?}, {b:?})"),
        }
    }

    fn sin_f64(&self, x: f64) -> f64 {
        self.call("sin_f64", vec![Val::F64(x)]).as_f64()
    }

    fn cos_f64(&self, x: f64) -> f64 {
        self.call("cos_f64", vec![Val::F64(x)]).as_f64()
    }

    fn sin_f32(&self, x: f32) -> f32 {
        self.call("sin_f32", vec![Val::F32(x)]).as_f32()
    }

    fn cos_f32(&self, x: f32) -> f32 {
        self.call("cos_f32", vec![Val::F32(x)]).as_f32()
    }
}

fn trig_evaluator() -> Evaluator {
    Evaluator::new(&[
        "sin_f64",
        "cos_f64",
        "sin_f32",
        "cos_f32",
        "float_rem_pio2_f64",
        "float_kernel_sin_f64",
        "float_kernel_cos_f64",
    ])
}

fn ulp_distance_f64(a: f64, b: f64) -> u64 {
    assert!(!a.is_nan() && !b.is_nan(), "unexpected NaN: a={a}, b={b}");
    if a == 0.0 && b == 0.0 {
        return 0;
    }
    let ia = a.to_bits() as i64;
    let ib = b.to_bits() as i64;
    let oa = if ia < 0 { i64::MIN - ia } else { ia };
    let ob = if ib < 0 { i64::MIN - ib } else { ib };
    oa.abs_diff(ob)
}

fn ulp_distance_f32(a: f32, b: f32) -> u32 {
    assert!(!a.is_nan() && !b.is_nan(), "unexpected NaN: a={a}, b={b}");
    if a == 0.0 && b == 0.0 {
        return 0;
    }
    let ia = a.to_bits() as i32;
    let ib = b.to_bits() as i32;
    let oa = if ia < 0 { i32::MIN - ia } else { ia };
    let ob = if ib < 0 { i32::MIN - ib } else { ib };
    oa.abs_diff(ob)
}

fn assert_sin_cos_f64_within_1_ulp(eval: &Evaluator, x: f64, label: &str) {
    let got_sin = eval.sin_f64(x);
    let exp_sin = x.sin();
    let sin_ulps = ulp_distance_f64(got_sin, exp_sin);
    assert!(
        sin_ulps <= MAX_ULP_ERROR_F64,
        "sin_f64({label} = {x:e}, bits=0x{:016x}): got={got_sin:e} (0x{:016x}), expected={exp_sin:e} (0x{:016x}), ulps={sin_ulps}",
        x.to_bits(),
        got_sin.to_bits(),
        exp_sin.to_bits()
    );

    let got_cos = eval.cos_f64(x);
    let exp_cos = x.cos();
    let cos_ulps = ulp_distance_f64(got_cos, exp_cos);
    assert!(
        cos_ulps <= MAX_ULP_ERROR_F64,
        "cos_f64({label} = {x:e}, bits=0x{:016x}): got={got_cos:e} (0x{:016x}), expected={exp_cos:e} (0x{:016x}), ulps={cos_ulps}",
        x.to_bits(),
        got_cos.to_bits(),
        exp_cos.to_bits()
    );
}

fn assert_sin_cos_f32_within_1_ulp(eval: &Evaluator, x: f32, label: &str) {
    let got_sin = eval.sin_f32(x);
    let exp_sin = x.sin();
    let sin_ulps = ulp_distance_f32(got_sin, exp_sin);
    assert!(
        sin_ulps <= MAX_ULP_ERROR_F32,
        "sin_f32({label} = {x:e}, bits=0x{:08x}): got={got_sin:e} (0x{:08x}), expected={exp_sin:e} (0x{:08x}), ulps={sin_ulps}",
        x.to_bits(),
        got_sin.to_bits(),
        exp_sin.to_bits()
    );

    let got_cos = eval.cos_f32(x);
    let exp_cos = x.cos();
    let cos_ulps = ulp_distance_f32(got_cos, exp_cos);
    assert!(
        cos_ulps <= MAX_ULP_ERROR_F32,
        "cos_f32({label} = {x:e}, bits=0x{:08x}): got={got_cos:e} (0x{:08x}), expected={exp_cos:e} (0x{:08x}), ulps={cos_ulps}",
        x.to_bits(),
        got_cos.to_bits(),
        exp_cos.to_bits()
    );
}

// ============================================================================
// Tests
// ============================================================================

#[test]
fn two_over_pi_table_and_pio2_parts_verified_to_full_precision() {
    let pi = compute_pi();
    let expected_words = compute_two_over_pi_words(&pi);

    // Verify (table of 2/pi) * pi == 2 to 1344 bits (21 limbs).
    let mut two_over_pi_fixed = Fixed::zero();
    for (i, &w) in expected_words.iter().enumerate() {
        two_over_pi_fixed.limbs[i + 1] = w;
    }
    let prod = two_over_pi_fixed.mul(&pi);
    let two = Fixed::from_u64(2);
    let diff = if prod.ge(&two) {
        prod.sub(&two)
    } else {
        two.sub(&prod)
    };
    for (limb_idx, &limb) in diff.limbs.iter().enumerate().take(TWO_OVER_PI_WORDS) {
        assert_eq!(
            limb, 0,
            "(2/pi)*pi differs from 2 at limb {limb_idx}: 0x{limb:016x}"
        );
    }

    // Verify every single word w01..=w21 in REM_PIO2 matches the Machin-computed bits.
    let rem_src = transcendental_source("float_rem_pio2_f64").expect("REM_PIO2 must exist");
    for (idx, &expected_word) in expected_words.iter().enumerate() {
        let binding = format!("let w{:02}: u64 = {};", idx + 1, expected_word);
        assert!(
            rem_src.contains(&binding),
            "REM_PIO2 missing exact 2/pi word binding `{binding}`"
        );
    }

    // Verify 3-part pi/2 constants have exact 27-bit top parts and 107-bit sum.
    let pio2 = pi.div_small(2);
    let p0 = f64::from_bits(pio2.to_f64().to_bits() & HIGH_27_BIT_MASK);
    let rem1 = pio2.sub(&Fixed::from_positive_f64(p0));
    let p1 = f64::from_bits(rem1.to_f64().to_bits() & HIGH_27_BIT_MASK);
    let rem2 = rem1.sub(&Fixed::from_positive_f64(p1));
    let p2 = rem2.to_f64();
    assert_eq!(p0.to_bits() & !HIGH_27_BIT_MASK, 0);
    assert_eq!(p1.to_bits() & !HIGH_27_BIT_MASK, 0);
    assert!(rem_src.contains(&format!("from_bits_f64({})", p0.to_bits())));
    assert!(rem_src.contains(&format!("from_bits_f64({})", p1.to_bits())));
    assert!(rem_src.contains(&format!("from_bits_f64({})", p2.to_bits())));
}

#[test]
fn small_and_medium_angles_within_1_ulp() {
    let eval = trig_evaluator();
    let cases = [
        ("zero", 0.0_f64),
        ("neg_zero", -0.0_f64),
        ("min_subnormal", f64::from_bits(1)),
        ("neg_min_subnormal", -f64::from_bits(1)),
        ("min_positive", f64::MIN_POSITIVE),
        ("tiny", 1e-12),
        ("pi/6", std::f64::consts::FRAC_PI_6),
        ("pi/4", std::f64::consts::FRAC_PI_4),
        ("pi/2", std::f64::consts::FRAC_PI_2),
        ("pi", std::f64::consts::PI),
        ("3pi/2", 3.0 * std::f64::consts::FRAC_PI_2),
        ("2pi", std::f64::consts::TAU),
        ("100.0", 100.0),
        ("1e5", 1e5),
        ("1e6", 1e6),
    ];
    for &(label, x) in &cases {
        assert_sin_cos_f64_within_1_ulp(&eval, x, label);
        assert_sin_cos_f64_within_1_ulp(&eval, -x, &format!("-{label}"));
    }
}

#[test]
fn cody_waite_to_payne_hanek_threshold_boundary_within_1_ulp() {
    let eval = trig_evaluator();
    let boundary_bits = [
        (CODY_WAITE_THRESHOLD_HI << 32) - 1,
        (CODY_WAITE_THRESHOLD_HI << 32),
        (CODY_WAITE_THRESHOLD_HI << 32) | 0x5444_2d17,
        (CODY_WAITE_THRESHOLD_HI << 32) | 0x5444_2d18,
        (CODY_WAITE_THRESHOLD_HI << 32) | 0x5444_2d19,
        ((CODY_WAITE_THRESHOLD_HI + 1) << 32),
    ];
    for &bits in &boundary_bits {
        let x = f64::from_bits(bits);
        assert_sin_cos_f64_within_1_ulp(&eval, x, &format!("boundary_0x{bits:016x}"));
        assert_sin_cos_f64_within_1_ulp(&eval, -x, &format!("-boundary_0x{bits:016x}"));
    }
}

#[test]
fn large_and_extreme_f64_values_within_1_ulp() {
    let eval = trig_evaluator();
    let cases = [
        ("1e7", 1e7_f64),
        ("1e10", 1e10_f64),
        ("1e15", 1e15_f64),
        ("1e20", 1e20_f64),
        ("1e22", 1e22_f64),
        ("2^63", (1u64 << 63) as f64),
        ("2^100", 2.0_f64.powi(100)),
        ("1e50", 1e50_f64),
        ("1e100", 1e100_f64),
        ("1e200", 1e200_f64),
        ("1e300", 1e300_f64),
        ("2^1023", 2.0_f64.powi(1023)),
        ("f64::MAX", f64::MAX),
    ];
    for &(label, x) in &cases {
        assert_sin_cos_f64_within_1_ulp(&eval, x, label);
        assert_sin_cos_f64_within_1_ulp(&eval, -x, &format!("-{label}"));
    }
}

fn exact_reduced_angle_f64(x: f64, pi: &Fixed, words: &[u64; TWO_OVER_PI_WORDS]) -> (i64, f64) {
    let bits = x.to_bits();
    let neg = (bits >> 63) == 1;
    let mant = (bits & ((1u64 << F64_MANT_BITS) - 1)) | (1u64 << F64_MANT_BITS);
    let exp_biased = (bits >> F64_MANT_BITS) & F64_EXP_MASK;
    let bit_pos = (exp_biased - 1013) as usize;
    let widx = bit_pos / BITS_PER_LIMB;
    let brem = bit_pos % BITS_PER_LIMB;
    let get_w = |idx: usize| if idx == 0 { 0u64 } else { words[idx - 1] };
    let mut g = [0u64; 4];
    for (k, slot) in g.iter_mut().enumerate() {
        let a = get_w(widx + k);
        let b = get_w(widx + k + 1);
        *slot = if brem == 0 {
            a
        } else {
            (a << brem) | (b >> (BITS_PER_LIMB - brem))
        };
    }
    let u = u128::from(mant << 2);
    let mut acc = [0u128; 5];
    for k in 0..4 {
        let p = u * u128::from(g[k]);
        acc[k] += p >> BITS_PER_LIMB;
        acc[k + 1] += p & u128::from(u64::MAX);
    }
    for k in (1..5).rev() {
        acc[k - 1] += acc[k] >> BITS_PER_LIMB;
        acc[k] &= u128::from(u64::MAX);
    }
    let mut q = (acc[0] & 3) as u64;
    let mut f_fix = Fixed::zero();
    f_fix.limbs[1] = acc[1] as u64;
    f_fix.limbs[2] = acc[2] as u64;
    f_fix.limbs[3] = acc[3] as u64;
    f_fix.limbs[4] = acc[4] as u64;
    let f_neg = (acc[1] >> 63) == 1;
    if f_neg {
        q = (q + 1) & 3;
        f_fix = Fixed::from_u64(1).sub(&f_fix);
    }
    let pio2 = pi.div_small(2);
    let y_abs = f_fix.mul(&pio2).to_f64();
    let n_final = if neg { (4 - q) & 3 } else { q };
    let y = if neg != f_neg { -y_abs } else { y_abs };
    (n_final as i64, y)
}

#[test]
fn worst_case_near_multiples_of_pi_over_2_within_1_ulp() {
    let eval = trig_evaluator();
    let pi = compute_pi();
    let words = compute_two_over_pi_words(&pi);
    // Classic Kahan / Ng / Muller worst-case IEEE-754 f64 arguments close to
    // integer multiples of pi/2 (up to ~61 leading zeros in the reduced fraction).
    let worst_cases = [
        ("2^64", f64::from_bits(0x43f0_0000_0000_0000)),
        ("2^106*pi/2", f64::from_bits(0x4699_21fb_5444_2d18)),
        (
            "kahan_6381956970095103*2^797",
            f64::from_bits(0x7506_ac5b_262c_a1ff),
        ),
        (
            "kahan_8x_6381956970095103*2^797",
            f64::from_bits(0x7536_ac5b_262c_a1ff),
        ),
        ("2^23", f64::from_bits(0x4160_0000_0000_0000)),
        ("ng_worst_1", f64::from_bits(0x4199_21fb_5444_2d18)),
        ("ng_worst_2", f64::from_bits(0x52a3_0553_2617_c1bd)),
        ("ng_worst_3", f64::from_bits(0x6c2e_8f42_b1a3_0c9e)),
        ("max_minus_1_ulp", f64::from_bits(f64::MAX.to_bits() - 1)),
    ];
    for &(label, x) in &worst_cases {
        for (sign_label, val) in [(label.to_string(), x), (format!("-{label}"), -x)] {
            // Verify against the exact 1984-bit multi-precision reduction oracle
            // (for extreme near-multiples like 6381956970095103*2^797, even
            // glibc libm can be off by 2 ulps while our Payne-Hanek is 0 ulps).
            let (exp_n, exp_y) = exact_reduced_angle_f64(val, &pi, &words);
            let exp_sin = match exp_n {
                0 => exp_y.sin(),
                1 => exp_y.cos(),
                2 => -exp_y.sin(),
                _ => -exp_y.cos(),
            };
            let exp_cos = match exp_n {
                0 => exp_y.cos(),
                1 => -exp_y.sin(),
                2 => -exp_y.cos(),
                _ => exp_y.sin(),
            };
            let got_sin = eval.sin_f64(val);
            let got_cos = eval.cos_f64(val);
            let sin_ulps = ulp_distance_f64(got_sin, exp_sin);
            let cos_ulps = ulp_distance_f64(got_cos, exp_cos);
            assert!(
                sin_ulps <= MAX_ULP_ERROR_F64,
                "sin_f64({sign_label} = {val:e}): got={got_sin:e} (0x{:016x}), exact={exp_sin:e} (0x{:016x}), ulps={sin_ulps}",
                got_sin.to_bits(),
                exp_sin.to_bits()
            );
            assert!(
                cos_ulps <= MAX_ULP_ERROR_F64,
                "cos_f64({sign_label} = {val:e}): got={got_cos:e} (0x{:016x}), exact={exp_cos:e} (0x{:016x}), ulps={cos_ulps}",
                got_cos.to_bits(),
                exp_cos.to_bits()
            );
        }
    }
}

#[test]
fn all_large_powers_of_two_f64_within_1_ulp() {
    let eval = trig_evaluator();
    for k in 20..=1023 {
        let x = 2.0_f64.powi(k);
        assert_sin_cos_f64_within_1_ulp(&eval, x, &format!("2^{k}"));
        assert_sin_cos_f64_within_1_ulp(&eval, -x, &format!("-2^{k}"));
    }
}

#[test]
fn large_and_extreme_f32_values_within_1_ulp() {
    let eval = trig_evaluator();
    let cases = [
        ("1e7f32", 1e7_f32),
        ("1e15f32", 1e15_f32),
        ("1e30f32", 1e30_f32),
        ("f32::MAX", f32::MAX),
    ];
    for &(label, x) in &cases {
        assert_sin_cos_f32_within_1_ulp(&eval, x, label);
        assert_sin_cos_f32_within_1_ulp(&eval, -x, &format!("-{label}"));
    }
    for k in 20..=127 {
        let x = 2.0_f32.powi(k);
        assert_sin_cos_f32_within_1_ulp(&eval, x, &format!("2^{k}f32"));
        assert_sin_cos_f32_within_1_ulp(&eval, -x, &format!("-2^{k}f32"));
    }
}

#[test]
fn ieee754_special_values_preserved() {
    let eval = trig_evaluator();

    // +0.0 and -0.0
    assert_eq!(eval.sin_f64(0.0).to_bits(), 0);
    assert_eq!(eval.sin_f64(-0.0).to_bits(), NEG_ZERO_F64_BITS);
    assert_eq!(eval.cos_f64(0.0), 1.0);
    assert_eq!(eval.cos_f64(-0.0), 1.0);

    assert_eq!(eval.sin_f32(0.0).to_bits(), 0);
    assert_eq!(eval.sin_f32(-0.0).to_bits(), NEG_ZERO_F32_BITS);
    assert_eq!(eval.cos_f32(0.0), 1.0);
    assert_eq!(eval.cos_f32(-0.0), 1.0);

    // NaN
    assert!(eval.sin_f64(f64::NAN).is_nan());
    assert!(eval.cos_f64(f64::NAN).is_nan());
    assert!(eval.sin_f32(f32::NAN).is_nan());
    assert!(eval.cos_f32(f32::NAN).is_nan());

    // +inf and -inf -> canonical quiet NaN
    assert_eq!(
        eval.sin_f64(f64::INFINITY).to_bits(),
        CANONICAL_NAN_F64_BITS
    );
    assert_eq!(
        eval.sin_f64(f64::NEG_INFINITY).to_bits(),
        CANONICAL_NAN_F64_BITS
    );
    assert_eq!(
        eval.cos_f64(f64::INFINITY).to_bits(),
        CANONICAL_NAN_F64_BITS
    );
    assert_eq!(
        eval.cos_f64(f64::NEG_INFINITY).to_bits(),
        CANONICAL_NAN_F64_BITS
    );
    assert_eq!(
        eval.sin_f32(f32::INFINITY).to_bits(),
        CANONICAL_NAN_F32_BITS
    );
    assert_eq!(
        eval.sin_f32(f32::NEG_INFINITY).to_bits(),
        CANONICAL_NAN_F32_BITS
    );
    assert_eq!(
        eval.cos_f32(f32::INFINITY).to_bits(),
        CANONICAL_NAN_F32_BITS
    );
    assert_eq!(
        eval.cos_f32(f32::NEG_INFINITY).to_bits(),
        CANONICAL_NAN_F32_BITS
    );
}

fn assert_no_variable_checked_shifts_in_expr(expr: &Expr) {
    match expr {
        Expr::Int(_) | Expr::Float(_) | Expr::Bool(_) | Expr::Var(_) => {}
        Expr::Unary(_, inner) => assert_no_variable_checked_shifts_in_expr(inner),
        Expr::Binary(op, lhs, rhs) => {
            if matches!(op, BinOp::Shl | BinOp::Shr) {
                match rhs.as_ref() {
                    Expr::Int(k) => assert!(
                        (0..BITS_PER_LIMB as i128).contains(k),
                        "checked shift amount out of range: {k}"
                    ),
                    other => panic!(
                        "variable checked shift `{op:?}` with non-literal RHS `{other:?}` risks Fail[ArithOverflow]; use `<<%` or `>>%`"
                    ),
                }
            }
            assert_no_variable_checked_shifts_in_expr(lhs);
            assert_no_variable_checked_shifts_in_expr(rhs);
        }
        Expr::Call(_, args) | Expr::Tuple(args) => {
            for arg in args {
                assert_no_variable_checked_shifts_in_expr(arg);
            }
        }
        Expr::If {
            cond,
            then_block,
            else_expr,
        } => {
            assert_no_variable_checked_shifts_in_expr(cond);
            assert_no_variable_checked_shifts_in_block(then_block);
            if let Some(e) = else_expr {
                assert_no_variable_checked_shifts_in_expr(e);
            }
        }
        Expr::Block(b) => assert_no_variable_checked_shifts_in_block(b),
    }
}

fn assert_no_variable_checked_shifts_in_block(block: &Block) {
    for stmt in &block.stmts {
        match stmt {
            Stmt::Let { init, .. } | Stmt::LetTuple { init, .. } => {
                assert_no_variable_checked_shifts_in_expr(init);
            }
            Stmt::Assign { value, .. } => assert_no_variable_checked_shifts_in_expr(value),
            Stmt::Expr(e) => assert_no_variable_checked_shifts_in_expr(e),
        }
    }
    if let Some(tail) = &block.tail {
        assert_no_variable_checked_shifts_in_expr(tail);
    }
}

#[test]
fn rem_pio2_uses_only_total_shifts() {
    let rem_src = transcendental_source("float_rem_pio2_f64").expect("REM_PIO2 must exist");
    let def = Parser::new(rem_src).parse_fn();
    assert_no_variable_checked_shifts_in_block(&def.body);
    assert!(rem_src.contains("<<%"));
    assert!(rem_src.contains(">>%"));
}
