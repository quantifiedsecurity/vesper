//! Place IR as words, both directions (self-hosting SH3 lane 1, #1240).
//!
//! Every SH3 IR lane reads an `ir::Program` in Vesper and lanes 9-13 write
//! one back. This module is the Rust half of `@vesper/place-ir`
//! (packages/vesper-place-ir):
//!
//! - [`program_input`]: the world and a program, as the `in Str` input of
//!   a `@vesper/place-ir` entry: `@vesper/check-data`'s names, types and
//!   world (`Enc` of tests/common/check_words.rs), then the program
//!   section. `None` when a type literal does not fit 64 bits.
//! - [`decode_program`]: the words `put_program` of the package writes
//!   (names, types, the program section) back into a `Program`, which is
//!   `Debug`-equal to the input of an identity pass.
//! - [`dump`]: the canonical text dump, line for line the package's
//!   `dump_program`, for readable diffs.
//!
//! Both directions go through [`Tables`], the same flat tables the Vesper
//! side keeps: functions, blocks and instructions as rows over one operand
//! pool of tagged words, a path table and a payload pool.
//!
//! **Payloads.** The operation enums of `Op::Seq`, `Op::Vector`,
//! `Op::Tiled` and `Op::Fip` and the expressions of `Op::Closure` and
//! `Op::Handle` stay Rust values in a [`Pool`]: the words carry the pool
//! index, the Vesper tables carry the index and (for the operation enums)
//! the `Debug` text as a name, so a pass can tell `Get` from `Push`. A
//! Vesper pass can copy, move and drop pool references but not make new
//! payloads, except the structured pool kinds of [`made_payload`]
//! (bounds hoisting's `SeqOp::Hoisted` and `SeqOp::BoundsGuard`, and
//! lowering's `SeqOp`, `VectorOp`, `TiledOp` and `FipOp`), which it
//! appends after the input's entries.
//!
//! The program section (every name a name index, every type a type index
//! of the stream's own tables; `opt` is 0 for none, else index + 1):
//!
//! ```text
//! pool:   n, n x (kind, label name)          kind: 0 seq 1 vector 2 tiled 3 fip 4 expr
//!                                            (5 hoisted, 6 guard: label a number;
//!                                             7..=10 made seq/vector/tiled/fip: label name)
//! paths:  n, n x (k, k names)                path 0 is the empty path
//! fns:    n, n x function
//! function: name, header, blocks, trailer
//! header: np, np x (name, pass, nproj, nproj paths, type, span start, end),
//!         result type, effects (a Row type), nb, nb x (name, mode),
//!         nc, nc capture names, nv, nv x (value, type), nl, nl x (name, type)
//! blocks: n, n x (block header, ni, ni x instruction, terminator)
//! block header: entry token, ni, ni x (block, token), outgoing token,
//!         np, np param values
//! instruction: dest, type, span start, end, has token, token in, out,
//!         fallible, opcode, operands (see `OP_NAMES` and `Tables::op`)
//! terminator: 0 return v | 1 jump b, n, args | 2 branch c, yes, no |
//!         3 match v, n, n x (pattern, block) | 4 unreachable
//! trailer: the `fip` side tables (call slots, join slots, box drops)
//! ```
#![allow(dead_code)]

use super::check_words::{Enc, Words, mode_word, pass_word};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use vesper::ast::{Effects, Expr, Literal, Mode, Param, Pass, Pattern, PatternKind, Type};
use vesper::check::{Place, World};
use vesper::fip::{CallSlot, FipDrop, FipJoinSlot, FipOp};
use vesper::ir::{Argument, Block, FunctionIr, Instruction, Op, Program, Terminator};
use vesper::seq::SeqOp;
use vesper::tiled::TiledOp;
use vesper::vector::VectorOp;

// ------------------------------------------------------------------ tags

/// What an operand word is; the dump formats a word by its tag, and the
/// Vesper reader maps name and type indices to symbols and type ids.
pub const T_RAW: u8 = 0;
pub const T_NAME: u8 = 1;
pub const T_OPT_NAME: u8 = 2;
pub const T_TYPE: u8 = 3;
pub const T_PATH: u8 = 4;
pub const T_POOL: u8 = 5;
pub const T_VALUE: u8 = 6;
pub const T_BLOCK: u8 = 7;

/// Opcodes, in `Op` order; the names the dump prints.
pub const OP_NAMES: [&str; 22] = [
    "const", "unit", "read", "bind", "write", "unary", "binary", "tuple", "data", "project",
    "index", "call", "indirect", "try", "closure", "handle", "vector", "tiled", "seq", "fip",
    "loop", "exit",
];

pub const POOL_KINDS: [&str; 5] = ["seq", "vector", "tiled", "fip", "expr"];

// ------------------------------------------------------------------ pool

/// The Rust values the words refer to by index.
#[derive(Debug, Clone)]
pub enum Payload {
    Seq(SeqOp),
    Vector(VectorOp),
    Tiled(TiledOp),
    Fip(FipOp),
    Expr(Expr),
}

impl Payload {
    fn kind(&self) -> u64 {
        match self {
            Payload::Seq(_) => 0,
            Payload::Vector(_) => 1,
            Payload::Tiled(_) => 2,
            Payload::Fip(_) => 3,
            Payload::Expr(_) => 4,
        }
    }

    /// The label the Vesper side sees: the operation's `Debug` text, or
    /// nothing for an expression.
    fn label(&self) -> String {
        match self {
            Payload::Seq(x) => format!("{x:?}"),
            Payload::Vector(x) => format!("{x:?}"),
            Payload::Tiled(x) => format!("{x:?}"),
            Payload::Fip(x) => format!("{x:?}"),
            Payload::Expr(_) => String::new(),
        }
    }
}

/// The payload pool of one encoding. Operations are shared by `Debug`
/// text; every expression gets its own entry.
#[derive(Debug, Clone, Default)]
pub struct Pool {
    pub items: Vec<Payload>,
    ops: BTreeMap<(u64, String), u64>,
}

impl Pool {
    fn add(&mut self, p: Payload) -> u64 {
        if matches!(p, Payload::Expr(_)) {
            self.items.push(p);
            return self.items.len() as u64 - 1;
        }
        let key = (p.kind(), p.label());
        if let Some(i) = self.ops.get(&key) {
            return *i;
        }
        let i = self.items.len() as u64;
        self.items.push(p);
        self.ops.insert(key, i);
        i
    }
}

// ------------------------------------------------------------------ tables

/// Operand words reserved per instruction ([`Tables::of`]): about the
/// corpus average (13.9) with headers and terminators, so the tables
/// rarely grow.
const OPS_PER_INST: usize = 14;

#[derive(Debug, Clone, Copy, Default)]
pub struct FnRow {
    pub name: u64,
    /// Header words: ops[ha..ha + hn].
    pub ha: usize,
    pub hn: usize,
    /// Blocks: blocks[b0..b0 + bc].
    pub b0: usize,
    pub bc: usize,
    /// Trailer words (the fip side tables): ops[ta..ta + tn].
    pub ta: usize,
    pub tn: usize,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct BlockRow {
    pub ha: usize,
    pub hn: usize,
    pub i0: usize,
    pub ic: usize,
    pub term: u64,
    pub ta: usize,
    pub tn: usize,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct InstRow {
    pub dest: u64,
    pub ty: u64,
    pub s0: u64,
    pub s1: u64,
    pub has_token: u64,
    pub tin: u64,
    pub tout: u64,
    pub fallible: u64,
    pub op: u64,
    pub a: usize,
    pub n: usize,
}

/// A program as the flat tables both sides keep. Name words index
/// `enc.name_list`, type words index the encoder's types (`types` keeps
/// the ones the tables refer to), path words index `paths`.
#[derive(Default)]
pub struct Tables {
    pub enc: Enc,
    pub types: BTreeMap<u64, Type>,
    /// Which type indices `types` holds already, so a repeat costs no
    /// map lookup.
    typed: Vec<bool>,
    pub pool: Pool,
    pub paths: Vec<Vec<u64>>,
    path_ids: BTreeMap<Vec<String>, u64>,
    pub fns: Vec<FnRow>,
    pub blocks: Vec<BlockRow>,
    pub insts: Vec<InstRow>,
    pub ops: Vec<u64>,
    pub tags: Vec<u8>,
}

impl Tables {
    fn new() -> Self {
        let mut t = Self::default();
        t.paths.push(vec![]);
        t.path_ids.insert(vec![], 0);
        t
    }

    fn put(&mut self, x: u64, tag: u8) {
        self.ops.push(x);
        self.tags.push(tag);
    }

    fn raw(&mut self, x: u64) {
        self.put(x, T_RAW);
    }

    fn val(&mut self, v: u32) {
        self.put(v as u64, T_VALUE);
    }

    fn blk(&mut self, b: usize) {
        self.put(b as u64, T_BLOCK);
    }

    fn name(&mut self, s: &str) {
        let i = self.enc.name(s);
        self.put(i, T_NAME);
    }

    fn opt_name(&mut self, s: &Option<String>) {
        let i = self.enc.opt_name(s);
        self.put(i, T_OPT_NAME);
    }

    fn ty(&mut self, t: &Type) {
        let i = self.enc.ty(t);
        self.keep_type(i, t);
        self.put(i, T_TYPE);
    }

    /// Records `t` as the type of index `i` the first time `i` is seen.
    fn keep_type(&mut self, i: u64, t: &Type) {
        let k = i as usize;
        if k >= self.typed.len() {
            self.typed.resize(k + 1, false);
        }
        if !self.typed[k] {
            self.typed[k] = true;
            self.types.insert(i, t.clone());
        }
    }

    fn path(&mut self, p: &[String]) {
        let i = if let Some(i) = self.path_ids.get(p) {
            *i
        } else {
            let names = p.iter().map(|s| self.enc.name(s)).collect();
            let i = self.paths.len() as u64;
            self.paths.push(names);
            self.path_ids.insert(p.to_vec(), i);
            i
        };
        self.put(i, T_PATH);
    }

    fn pool(&mut self, p: Payload) {
        let i = self.pool.add(p);
        self.put(i, T_POOL);
    }

    fn place(&mut self, p: &Place) {
        self.name(&p.root);
        self.path(&p.path);
    }

    fn literal(&mut self, l: &Literal) {
        match l {
            Literal::Int(n) => {
                self.raw(0);
                self.raw(*n as u64);
                self.raw((*n >> 64) as u64);
            }
            Literal::Float(x) => {
                self.raw(1);
                self.raw(x.to_bits());
                self.raw(0);
            }
            Literal::Bool(b) => {
                self.raw(2);
                self.raw(*b as u64);
                self.raw(0);
            }
            Literal::String(s) => {
                self.raw(3);
                self.name(s);
                self.raw(0);
            }
            Literal::ByteString(bytes) => {
                self.raw(5);
                self.name(&vesper::ast::byte_string_symbol(bytes));
                self.raw(0);
            }
            // A literal past `i128::MAX`: two raw words, like an Int.
            Literal::WideInt(n) => {
                self.raw(4);
                self.raw(*n as u64);
                self.raw((*n >> 64) as u64);
            }
        }
    }

    /// A pattern in prefix order: kind, span, then its parts.
    fn pattern(&mut self, p: &Pattern) {
        let span = |t: &mut Self| {
            t.raw(p.span.start as u64);
            t.raw(p.span.end as u64);
        };
        match &p.kind {
            PatternKind::Wild => {
                self.raw(0);
                span(self);
            }
            PatternKind::Bind(n) => {
                self.raw(1);
                span(self);
                self.name(n);
            }
            PatternKind::Literal(l) => {
                self.raw(2);
                span(self);
                self.literal(l);
            }
            PatternKind::Range { first, last } => {
                self.raw(5);
                span(self);
                self.pattern(first);
                self.pattern(last);
            }
            PatternKind::Tuple(ps) => {
                self.raw(3);
                span(self);
                self.raw(ps.len() as u64);
                for c in ps {
                    self.pattern(c);
                }
            }
            PatternKind::Constructor {
                name,
                fields,
                named,
            } => {
                self.raw(4);
                span(self);
                self.name(name);
                self.raw(*named as u64);
                self.raw(fields.len() as u64);
                for (f, c) in fields {
                    self.name(f);
                    self.pattern(c);
                }
            }
        }
    }

    /// Arguments: n, then (pass, value, place root as an optional name,
    /// place path) each; fixed width, so a pass can index them.
    fn args(&mut self, args: &[Argument]) {
        self.raw(args.len() as u64);
        for a in args {
            self.raw(pass_word(a.pass));
            self.val(a.value);
            match &a.place {
                Some(p) => {
                    self.opt_name(&Some(p.root.clone()));
                    self.path(&p.path);
                }
                None => {
                    self.put(0, T_OPT_NAME);
                    self.put(0, T_PATH);
                }
            }
        }
    }

    fn values(&mut self, vs: &[u32]) {
        self.raw(vs.len() as u64);
        for v in vs {
            self.val(*v);
        }
    }

    fn aliases(&mut self, a: &BTreeMap<String, String>) {
        self.raw(a.len() as u64);
        for (k, v) in a {
            self.name(k);
            self.name(v);
        }
    }

    fn moves(&mut self, m: &[Place]) {
        self.raw(m.len() as u64);
        for p in m {
            self.place(p);
        }
    }

    /// The opcode and operands of `op`.
    pub fn op(&mut self, op: &Op) {
        match op {
            Op::Constant(l) => {
                self.raw(0);
                self.literal(l);
            }
            Op::Unit => self.raw(1),
            Op::Read {
                root,
                path,
                pass,
                projections,
            } => {
                self.raw(2);
                self.name(root);
                self.path(path);
                self.raw(pass_word(*pass));
                self.raw(projections.len() as u64);
                for p in projections {
                    self.path(p);
                }
            }
            Op::Bind { pattern, value } => {
                self.raw(3);
                self.val(*value);
                self.pattern(pattern);
            }
            Op::Write { place, op, value } => {
                self.raw(4);
                self.name(place);
                self.name(op);
                self.val(*value);
            }
            Op::Unary(o, v) => {
                self.raw(5);
                self.name(o);
                self.val(*v);
            }
            Op::Binary(o, a, b) => {
                self.raw(6);
                self.name(o);
                self.val(*a);
                self.val(*b);
            }
            Op::Tuple(vs) => {
                self.raw(7);
                self.values(vs);
            }
            Op::Data(n, fs) => {
                self.raw(8);
                self.name(n);
                self.raw(fs.len() as u64);
                for (f, v) in fs {
                    self.name(f);
                    self.val(*v);
                }
            }
            Op::Project(v, f) => {
                self.raw(9);
                self.val(*v);
                self.name(f);
            }
            Op::Index(a, b) => {
                self.raw(10);
                self.val(*a);
                self.val(*b);
            }
            Op::Call {
                callee,
                args,
                types,
                capability,
            } => {
                self.raw(11);
                self.name(callee);
                self.args(args);
                self.raw(types.len() as u64);
                for t in types {
                    self.ty(t);
                }
                self.opt_name(capability);
            }
            Op::Indirect { callee, args } => {
                self.raw(12);
                self.val(*callee);
                self.args(args);
            }
            Op::Try(v) => {
                self.raw(13);
                self.val(*v);
            }
            Op::Closure {
                expr,
                aliases,
                moves,
            } => {
                self.raw(14);
                self.pool(Payload::Expr(expr.clone()));
                self.aliases(aliases);
                self.moves(moves);
            }
            Op::Handle {
                state_value,
                expr,
                aliases,
                moves,
            } => {
                self.raw(15);
                self.raw(state_value.is_some() as u64);
                self.put(state_value.unwrap_or(0) as u64, T_VALUE);
                self.pool(Payload::Expr(expr.clone()));
                self.aliases(aliases);
                self.moves(moves);
            }
            Op::Vector { op, args } => {
                self.raw(16);
                self.pool(Payload::Vector(op.clone()));
                self.values(args);
            }
            Op::Tiled {
                op,
                args,
                capability,
            } => {
                self.raw(17);
                self.pool(Payload::Tiled(op.clone()));
                self.args(args);
                self.opt_name(capability);
            }
            Op::Seq { op, args } => {
                self.raw(18);
                self.pool(Payload::Seq(*op));
                self.args(args);
            }
            Op::Fip { op, args } => {
                self.raw(19);
                self.pool(Payload::Fip(op.clone()));
                self.args(args);
            }
            Op::Loop => self.raw(20),
            Op::Exit { value, owner } => {
                self.raw(21);
                self.val(*value);
                self.name(owner);
            }
        }
    }

    fn terminator(&mut self, t: &Terminator) -> u64 {
        match t {
            Terminator::Return(v) => {
                self.val(*v);
                0
            }
            Terminator::Jump { block, args } => {
                self.blk(*block);
                self.values(args);
                1
            }
            Terminator::Branch { condition, yes, no } => {
                self.val(*condition);
                self.blk(*yes);
                self.blk(*no);
                2
            }
            Terminator::Match { value, arms } => {
                self.val(*value);
                self.raw(arms.len() as u64);
                for (p, b) in arms {
                    self.pattern(p);
                    self.blk(*b);
                }
                3
            }
            Terminator::Unreachable => 4,
        }
    }

    fn header(&mut self, f: &FunctionIr) {
        self.raw(f.params.len() as u64);
        for p in &f.params {
            self.name(&p.name);
            self.raw(pass_word(p.pass));
            self.raw(p.projections.len() as u64);
            for q in &p.projections {
                self.path(q);
            }
            self.ty(&p.ty);
            self.raw(p.span.start as u64);
            self.raw(p.span.end as u64);
        }
        self.ty(&f.result);
        self.ty(&Type::Row(f.effects.clone()));
        self.raw(f.bounds.len() as u64);
        for (n, m) in &f.bounds {
            self.name(n);
            self.raw(mode_word(*m));
        }
        self.raw(f.external_captures.len() as u64);
        for n in &f.external_captures {
            self.name(n);
        }
        self.raw(f.values.len() as u64);
        for (v, t) in &f.values {
            self.val(*v);
            self.ty(t);
        }
        self.raw(f.locals.len() as u64);
        for (n, t) in &f.locals {
            self.name(n);
            self.ty(t);
        }
    }

    fn drop(&mut self, d: &FipDrop) {
        match d {
            FipDrop::Value(v, t) => {
                self.raw(0);
                self.val(*v);
                self.ty(t);
            }
            FipDrop::Place(p, t) => {
                self.raw(1);
                self.place(p);
                self.ty(t);
            }
            FipDrop::OtherFields { value, ty, keep } => {
                self.raw(2);
                self.val(*value);
                self.ty(ty);
                self.name(keep);
            }
        }
    }

    fn inst_drops(&mut self, m: &BTreeMap<usize, Vec<(usize, FipDrop)>>) {
        self.raw(m.len() as u64);
        for (b, ds) in m {
            self.blk(*b);
            self.raw(ds.len() as u64);
            for (i, d) in ds {
                self.raw(*i as u64);
                self.drop(d);
            }
        }
    }

    fn trailer(&mut self, f: &FunctionIr) {
        self.raw(f.fip_call_slots.len() as u64);
        for (v, s) in &f.fip_call_slots {
            self.val(*v);
            match s {
                CallSlot::CallerSlot => {
                    self.raw(0);
                    self.val(0);
                    self.raw(0);
                    self.raw(0);
                }
                CallSlot::ReuseSlot {
                    bind_dest,
                    slot_index,
                    size,
                } => {
                    self.raw(1);
                    self.val(*bind_dest);
                    self.raw(*slot_index as u64);
                    self.raw(*size as u64);
                }
            }
        }
        self.raw(f.fip_join_slots.len() as u64);
        for (b, slots) in &f.fip_join_slots {
            self.blk(*b);
            self.raw(slots.len() as u64);
            for s in slots {
                self.val(s.dest_slot.0);
                self.raw(s.dest_slot.1 as u64);
                self.raw(s.incoming.len() as u64);
                for (pb, v, k) in &s.incoming {
                    self.blk(*pb);
                    self.val(*v);
                    self.raw(*k as u64);
                }
            }
        }
        self.inst_drops(&f.box_drops_before_inst);
        self.inst_drops(&f.box_drops_after_inst);
        self.raw(f.box_drops_before_term.len() as u64);
        for (b, ds) in &f.box_drops_before_term {
            self.blk(*b);
            self.raw(ds.len() as u64);
            for d in ds {
                self.drop(d);
            }
        }
    }

    fn block(&mut self, b: &Block) {
        let ha = self.ops.len();
        self.raw(b.entry_token as u64);
        self.raw(b.incoming_tokens.len() as u64);
        for (s, t) in &b.incoming_tokens {
            self.blk(*s);
            self.raw(*t as u64);
        }
        self.raw(b.outgoing_token as u64);
        self.values(&b.params);
        let hn = self.ops.len() - ha;
        let i0 = self.insts.len();
        for i in &b.instructions {
            self.instruction(i);
        }
        let ta = self.ops.len();
        let term = self.terminator(&b.terminator);
        self.blocks.push(BlockRow {
            ha,
            hn,
            i0,
            ic: b.instructions.len(),
            term,
            ta,
            tn: self.ops.len() - ta,
        });
    }

    fn instruction(&mut self, i: &Instruction) {
        let ty = self.enc.ty(&i.ty);
        self.keep_type(ty, &i.ty);
        let (tin, tout) = i.token.unwrap_or((0, 0));
        let a = self.ops.len();
        self.op(&i.op);
        let op = self.ops[a];
        self.insts.push(InstRow {
            dest: i.dest as u64,
            ty,
            s0: i.span.start as u64,
            s1: i.span.end as u64,
            has_token: i.token.is_some() as u64,
            tin: tin as u64,
            tout: tout as u64,
            fallible: i.fallible as u64,
            op,
            // The opcode word is not an operand.
            a: a + 1,
            n: self.ops.len() - a - 1,
        });
    }

    fn function(&mut self, f: &FunctionIr) {
        let name = self.enc.name(&f.name);
        let ha = self.ops.len();
        self.header(f);
        let hn = self.ops.len() - ha;
        let b0 = self.blocks.len();
        for b in &f.blocks {
            self.block(b);
        }
        let ta = self.ops.len();
        self.trailer(f);
        self.fns.push(FnRow {
            name,
            ha,
            hn,
            b0,
            bc: f.blocks.len(),
            ta,
            tn: self.ops.len() - ta,
        });
    }

    /// The tables of `program`.
    pub fn of(program: &Program) -> Self {
        let mut t = Self::new();
        // Sized up front: growing the tables was a tenth of the encoding.
        let blocks: usize = program.functions.values().map(|f| f.blocks.len()).sum();
        let insts: usize = program
            .functions
            .values()
            .flat_map(|f| &f.blocks)
            .map(|b| b.instructions.len())
            .sum();
        t.fns.reserve(program.functions.len());
        t.blocks.reserve(blocks);
        t.insts.reserve(insts);
        t.ops.reserve(OPS_PER_INST * insts);
        t.tags.reserve(OPS_PER_INST * insts);
        for f in program.functions.values() {
            t.function(f);
        }
        t
    }

    /// The program section's words (see the module comment).
    pub fn section(&self) -> Vec<u64> {
        let mut out = vec![self.pool.items.len() as u64];
        for p in &self.pool.items {
            out.push(p.kind());
            // Every label was interned by `label_names`.
            out.push(self.enc.names[&p.label()]);
        }
        out.push(self.paths.len() as u64);
        for p in &self.paths {
            out.push(p.len() as u64);
            out.extend(p);
        }
        out.push(self.fns.len() as u64);
        for f in &self.fns {
            out.push(f.name);
            out.extend(&self.ops[f.ha..f.ha + f.hn]);
            out.push(f.bc as u64);
            for b in &self.blocks[f.b0..f.b0 + f.bc] {
                out.extend(&self.ops[b.ha..b.ha + b.hn]);
                out.push(b.ic as u64);
                for i in &self.insts[b.i0..b.i0 + b.ic] {
                    out.extend([
                        i.dest,
                        i.ty,
                        i.s0,
                        i.s1,
                        i.has_token,
                        i.tin,
                        i.tout,
                        i.fallible,
                        i.op,
                    ]);
                    out.extend(&self.ops[i.a..i.a + i.n]);
                }
                out.push(b.term);
                out.extend(&self.ops[b.ta..b.ta + b.tn]);
            }
            out.extend(&self.ops[f.ta..f.ta + f.tn]);
        }
        out
    }

    pub fn label_names(&mut self) {
        let labels: Vec<String> = self.pool.items.iter().map(Payload::label).collect();
        for l in labels {
            self.enc.name(&l);
        }
    }
}

// ------------------------------------------------------------------ input

/// Whether every integer literal type fits the decoder's sign and 64-bit
/// magnitude (128-bit literals are not in the check-data format yet).
pub fn literal_fits(t: &Type) -> bool {
    literal_fits_with(t, false)
}

/// [`literal_fits`], and with `wide` also a literal past 64 bits, which the
/// encoder writes as a wide literal type word (`@vesper/run` reads it).
pub fn literal_fits_with(t: &Type, wide: bool) -> bool {
    fn row(e: &Effects, wide: bool) -> bool {
        e.instances
            .iter()
            .all(|i| i.args.iter().all(|t| literal_fits_with(t, wide)))
    }
    match t {
        Type::IntLiteral(n) => wide || n.unsigned_abs() <= u64::MAX as u128,
        Type::Named(_, a) | Type::Tuple(a) => a.iter().all(|t| literal_fits_with(t, wide)),
        Type::Function {
            params,
            result,
            effects,
            ..
        } => {
            params.iter().all(|(_, t)| literal_fits_with(t, wide))
                && literal_fits_with(result, wide)
                && row(effects, wide)
        }
        Type::Row(e) => row(e, wide),
        Type::Infer => true,
        Type::PartITerm(_) => false,
    }
}

pub fn function_fits(f: &FunctionIr) -> bool {
    function_fits_with(f, false)
}

pub fn function_fits_with(f: &FunctionIr, wide: bool) -> bool {
    let fits = |t: &Type| literal_fits_with(t, wide);
    let drop_fits = |d: &FipDrop| match d {
        FipDrop::Value(_, t) | FipDrop::Place(_, t) | FipDrop::OtherFields { ty: t, .. } => fits(t),
    };
    f.params.iter().all(|p| fits(&p.ty))
        && fits(&f.result)
        && fits(&Type::Row(f.effects.clone()))
        && f.values.values().all(fits)
        && f.locals.values().all(fits)
        && f.blocks.iter().all(|b| {
            b.instructions.iter().all(|i| {
                fits(&i.ty)
                    && match &i.op {
                        Op::Call { types, .. } => types.iter().all(fits),
                        _ => true,
                    }
            })
        })
        && f.box_drops_before_inst
            .values()
            .chain(f.box_drops_after_inst.values())
            .all(|ds| ds.iter().all(|(_, d)| drop_fits(d)))
        && f.box_drops_before_term
            .values()
            .all(|ds| ds.iter().all(drop_fits))
}

/// Whether [`program_input`] can encode the world and the program.
pub fn encodable(w: &World, p: &Program) -> bool {
    encodable_with(w, p, false)
}

/// [`encodable`], and with `wide` also literal types past 64 bits.
pub fn encodable_with(w: &World, p: &Program, wide: bool) -> bool {
    encodable_untyped_with(w, p, wide) && w.types.values().all(|t| literal_fits_with(t, wide))
}

/// Whether the IR and the world without its expression types can be encoded.
pub fn encodable_untyped(w: &World, p: &Program) -> bool {
    encodable_untyped_with(w, p, false)
}

fn encodable_untyped_with(w: &World, p: &Program, wide: bool) -> bool {
    w.adts.values().all(|a| {
        a.variants
            .iter()
            .all(|v| v.fields.iter().all(|f| literal_fits_with(&f.ty, wide)))
    }) && p.functions.values().all(|f| function_fits_with(f, wide))
}

/// The input of a `@vesper/place-ir` entry: check-data's names, types and
/// world, then the program section; and the payload pool the result
/// refers to. `None` when a literal cannot be encoded.
pub fn program_input(w: &World, program: &Program) -> Option<(Vec<u8>, Pool)> {
    if !encodable(w, program) {
        return None;
    }
    let mut t = Tables::of(program);
    t.label_names();
    let section = t.section();
    let world = t.enc.world(w);
    Some((t.enc.finish(&world, &section), t.pool))
}

/// [`program_input`] with the pool rows Stage 2 makes instead of the
/// walk's: a [`SeqOp::Hoisted`] as kind 5 with its access code (the
/// [`made_payload`] numbering) and every other sequence operation as
/// kind 7 (`POOL_MAKE_SEQ`, its `Debug` text), as @vesper/place-ir-lower
/// and @vesper/bounds-hoist leave them.
pub fn program_input_made(w: &World, program: &Program) -> Option<(Vec<u8>, Pool)> {
    use vesper::seq::Access;
    if !encodable(w, program) {
        return None;
    }
    let mut t = Tables::of(program);
    t.label_names();
    let mut section = t.section();
    for (k, p) in t.pool.items.iter().enumerate() {
        let Payload::Seq(op) = p else {
            continue;
        };
        let at = 1 + 2 * k;
        if let SeqOp::Hoisted(access) = op {
            section[at] = HOISTED_KIND;
            section[at + 1] = match access {
                Access::Get => 0,
                Access::Set => 1,
                Access::TryGet => 2,
                Access::TrySet => 3,
                Access::Wide(wide) => HOISTED_WIDE_BASE + u64::from(wide.code()),
            };
        } else {
            section[at] = POOL_MAKE_SEQ;
        }
    }
    let world = t.enc.world(w);
    Some((t.enc.finish(&world, &section), t.pool))
}

/// [`program_input`] with an empty world section, for a pass that takes
/// no world (bounds hoisting) and for the identity round trip.
pub fn program_only_input(program: &Program) -> Option<(Vec<u8>, Pool)> {
    if !program.functions.values().all(function_fits) {
        return None;
    }
    let mut t = Tables::of(program);
    t.label_names();
    let section = t.section();
    // box_active, then empty ADT, effect, expression-type and span tables.
    let world = [0, 0, 0, 0, 0, 0];
    Some((t.enc.finish(&world, &section), t.pool))
}

fn collect_pattern_floats(pat: &Pattern, seen: &mut BTreeSet<u64>, bits_out: &mut Vec<u64>) {
    match &pat.kind {
        PatternKind::Literal(Literal::Float(x)) => {
            let bits = x.to_bits();
            if seen.insert(bits) {
                bits_out.push(bits);
            }
        }
        PatternKind::Tuple(items) => {
            for item in items {
                collect_pattern_floats(item, seen, bits_out);
            }
        }
        PatternKind::Constructor { fields, .. } => {
            for (_, sub) in fields {
                collect_pattern_floats(sub, seen, bits_out);
            }
        }
        _ => {}
    }
}

/// [`program_only_input`] followed by the `JsonExtras` sidecar (`place_ir_json`
/// and `place_ir_json_bytes` in `packages/vesper-place-ir/src/json.ves`):
/// pre-serialized JSON for `Payload::Expr` entries and canonical `serde_json`
/// float representations for distinct `Literal::Float` bit patterns.
///
/// The serializers are passed in (`expr_json` for an expression, `float_json`
/// for an `f64`) so this module keeps no `serde_json` dependency: crates that
/// include it by path (`vesper-codegen-swap-test`) do not declare one.
pub fn program_json_input(
    program: &Program,
    expr_json: impl Fn(&Expr) -> Option<String>,
    float_json: impl Fn(f64) -> Option<String>,
) -> Option<Vec<u8>> {
    if !program.functions.values().all(function_fits) {
        return None;
    }
    let mut t = Tables::of(program);
    t.label_names();

    let mut expr_entries = Vec::new();
    for (pool_idx, item) in t.pool.items.iter().enumerate() {
        if let Payload::Expr(expr) = item {
            let json = expr_json(expr)?;
            let sym = t.enc.name(&json);
            expr_entries.push((pool_idx as u64, sym));
        }
    }

    let mut seen_floats = BTreeSet::new();
    let mut float_bits = Vec::new();
    for func in program.functions.values() {
        for block in &func.blocks {
            for inst in &block.instructions {
                match &inst.op {
                    Op::Constant(Literal::Float(x)) => {
                        let bits = x.to_bits();
                        if seen_floats.insert(bits) {
                            float_bits.push(bits);
                        }
                    }
                    Op::Bind { pattern, .. } => {
                        collect_pattern_floats(pattern, &mut seen_floats, &mut float_bits);
                    }
                    _ => {}
                }
            }
            if let Terminator::Match { arms, .. } = &block.terminator {
                for (pat, _) in arms {
                    collect_pattern_floats(pat, &mut seen_floats, &mut float_bits);
                }
            }
        }
    }

    let mut float_entries = Vec::with_capacity(float_bits.len());
    for bits in float_bits {
        let json = float_json(f64::from_bits(bits))?;
        let sym = t.enc.name(&json);
        float_entries.push((bits, sym));
    }

    let mut section = t.section();
    section.push(expr_entries.len() as u64);
    for (pool_idx, sym) in expr_entries {
        section.push(pool_idx);
        section.push(sym);
    }
    section.push(float_entries.len() as u64);
    for (bits, sym) in float_entries {
        section.push(bits);
        section.push(sym);
    }
    let world = [0, 0, 0, 0, 0, 0];
    Some(t.enc.finish(&world, &section))
}

/// `program` through a Vesper pass `call` (input bytes to output words) and
/// back: the identity hook of the IR swap point when `call` is
/// `place_ir_round_trip`. With `world` the input carries it; `None` when
/// the program cannot be encoded (the caller keeps the Rust program).
pub fn through_vesper(
    world: Option<&World>,
    program: &Program,
    call: impl FnOnce(&[u8]) -> Vec<u64>,
) -> Option<Program> {
    let (input, pool) = match world {
        Some(w) => program_input(w, program)?,
        None => program_only_input(program)?,
    };
    Some(decode_program(&call(&input), &pool))
}

/// The words `put_program` writes, made by Rust: names, types (no world),
/// then the program section. The Rust half of the round trip.
pub fn program_words(program: &Program) -> Option<(Vec<u64>, Pool)> {
    if !program.functions.values().all(function_fits) {
        return None;
    }
    let mut t = Tables::of(program);
    t.label_names();
    let section = t.section();
    let mut out = vec![t.enc.name_list.len() as u64];
    for n in &t.enc.name_list {
        out.push(n.len() as u64);
        let mut b = n.as_bytes().to_vec();
        while !b.len().is_multiple_of(8) {
            b.push(0);
        }
        for c in b.chunks(8) {
            out.push(u64::from_le_bytes(c.try_into().unwrap()));
        }
    }
    out.push(t.enc.type_count);
    out.extend(&t.enc.type_words);
    out.extend(section);
    Some((out, t.pool))
}

// ------------------------------------------------------- made payloads
//
// SH3 lane 12 (#1251, bounds hoisting) and lane 13 (#1252, Place IR
// lowering): the pool kinds a Vesper pass creates rather than keeps:
//
// - 5, `SeqOp::Hoisted(access)`: label 0 `Get`, 1 `Set`, 2 `TryGet`,
//   3 `TrySet`, `32 + w.code()` `Wide(w)` (numeric label, not a name).
// - 6, `SeqOp::BoundsGuard`: label bit 0 `inclusive`, bit 1
//   `form.negated`, bit 2 `form.scaled`, bits 8..12 `form.plus`, bits
//   12..16 `form.minus`, bits 16..20 `form.outer_plus`, bits 20..24
//   `form.outer_minus`, bits 24..32 `form.width` (0 for 1) (numeric
//   label, not a name).
// - 7, `SeqOp` (`POOL_MAKE_SEQ`): label is a name symbol holding the
//   `Debug` string of the `SeqOp`.
// - 8, `VectorOp` (`POOL_MAKE_VECTOR`): label is a name symbol holding
//   the `Debug` string of the `VectorOp`.
// - 9, `TiledOp` (`POOL_MAKE_TILED`): label is a name symbol holding the
//   `Debug` string of the `TiledOp`.
// - 10, `FipOp` (`POOL_MAKE_FIP`): label is a name symbol holding the
//   `Debug` string of the `FipOp`.
//
// packages/vesper-bounds-hoist/src/encode.ves (`POOL_HOISTED`,
// `POOL_GUARD`) and packages/vesper-place-ir-lower/src/lower.ves
// (`PoolKind::Make*`) write them. The input encoding has them only from
// [`program_input_made`].

/// `SeqOp::Hoisted`'s pool kind, and the code of its first `Wide` access.
pub const HOISTED_KIND: u64 = 5;
pub const HOISTED_WIDE_BASE: u64 = 32;
pub const POOL_MAKE_SEQ: u64 = 7;
pub const POOL_MAKE_VECTOR: u64 = 8;
pub const POOL_MAKE_TILED: u64 = 9;
pub const POOL_MAKE_FIP: u64 = 10;

fn parse_bool(s: &str) -> Option<bool> {
    match s {
        "true" => Some(true),
        "false" => Some(false),
        _ => None,
    }
}

fn parse_quoted_str(s: &str) -> Option<(String, &str)> {
    let rest = s.strip_prefix('"')?;
    let mut out = String::new();
    let mut chars = rest.char_indices();
    while let Some((idx, c)) = chars.next() {
        match c {
            '"' => return Some((out, &rest[idx + 1..])),
            '\\' => match chars.next()?.1 {
                '\\' => out.push('\\'),
                '"' => out.push('"'),
                '\'' => out.push('\''),
                'n' => out.push('\n'),
                'r' => out.push('\r'),
                't' => out.push('\t'),
                'x' => {
                    let (_, h1) = chars.next()?;
                    let (_, h2) = chars.next()?;
                    let mut hex = [0u8; 2];
                    hex[0] = h1 as u8;
                    hex[1] = h2 as u8;
                    let byte = u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?;
                    out.push(byte as char);
                }
                'u' => {
                    let (_, open) = chars.next()?;
                    if open != '{' {
                        return None;
                    }
                    let mut hex = String::new();
                    loop {
                        let (_, ch) = chars.next()?;
                        if ch == '}' {
                            break;
                        }
                        hex.push(ch);
                    }
                    let code = u32::from_str_radix(&hex, 16).ok()?;
                    out.push(char::from_u32(code)?);
                }
                _ => return None,
            },
            ch => out.push(ch),
        }
    }
    None
}

fn parse_elem(s: &str) -> Option<vesper::vector::Elem> {
    use vesper::vector::Elem;
    match s {
        "U8" => Some(Elem::U8),
        "U32" => Some(Elem::U32),
        "U64" => Some(Elem::U64),
        "I64" => Some(Elem::I64),
        "F32" => Some(Elem::F32),
        "F64" => Some(Elem::F64),
        _ => None,
    }
}

fn parse_shape(s: &str) -> Option<vesper::vector::Shape> {
    let inner = s.strip_prefix("Shape { ")?.strip_suffix(" }")?;
    let (elem_part, lanes_part) = inner.split_once(", ")?;
    let elem = parse_elem(elem_part.strip_prefix("elem: ")?)?;
    let lanes: u16 = lanes_part.strip_prefix("lanes: ")?.parse().ok()?;
    vesper::vector::Shape::new(elem, lanes)
}

fn parse_str_op(s: &str) -> Option<vesper::strings::StrOp> {
    use vesper::strings::StrOp;
    Some(match s {
        "Len" => StrOp::Len,
        "ByteAt" => StrOp::ByteAt,
        "TryByteAt" => StrOp::TryByteAt,
        "AsStr" => StrOp::AsStr,
        "AsBytes" => StrOp::AsBytes,
        "SubStr" => StrOp::SubStr,
        "PushStr" => StrOp::PushStr,
        "PushChar" => StrOp::PushChar,
        "Clear" => StrOp::Clear,
        "Reserve" => StrOp::Reserve,
        _ => return None,
    })
}

fn parse_seq_op(s: &str) -> Option<SeqOp> {
    use vesper::seq::{Access, IndexForm, Wide};
    use vesper::vector::SliceIo;
    Some(match s {
        "New" => SeqOp::New,
        "WithCapacity" => SeqOp::WithCapacity,
        "Len" => SeqOp::Len,
        "Push" => SeqOp::Push,
        "Pop" => SeqOp::Pop,
        "Get" => SeqOp::Get,
        "Set" => SeqOp::Set,
        "TryGet" => SeqOp::TryGet,
        "Last" => SeqOp::Last,
        "TrySet" => SeqOp::TrySet,
        "Clear" => SeqOp::Clear,
        "Truncate" => SeqOp::Truncate,
        "Reserve" => SeqOp::Reserve,
        "Extend" => SeqOp::Extend,
        "Finish" => SeqOp::Finish,
        "AsSlice" => SeqOp::AsSlice,
        "SubSlice" => SeqOp::SubSlice,
        "SliceLen" => SeqOp::SliceLen,
        "SliceGet" => SeqOp::SliceGet,
        "SliceSet" => SeqOp::SliceSet,
        "Fill" => SeqOp::Fill,
        "SumBe16" => SeqOp::SumBe16,
        "BytesEq" => SeqOp::BytesEq,
        "BytesCmp" => SeqOp::BytesCmp,
        "FindByte" => SeqOp::FindByte,
        "Swap" => SeqOp::Swap,
        "Replace" => SeqOp::Replace,
        "FindEither" => SeqOp::FindEither,
        "FindNotIn" => SeqOp::FindNotIn,
        "EqIgnoreAsciiCase" => SeqOp::EqIgnoreAsciiCase,
        "ExtendAsciiLowercase" => SeqOp::ExtendAsciiLowercase,
        "Resize" => SeqOp::Resize,
        "ExtendReversed" => SeqOp::ExtendReversed,
        "CopyFrom { total: false }" => SeqOp::CopyFrom { total: false },
        "CopyFrom { total: true }" => SeqOp::CopyFrom { total: true },
        "CopyWithin { total: false }" => SeqOp::CopyWithin { total: false },
        "CopyWithin { total: true }" => SeqOp::CopyWithin { total: true },
        "MakeAsciiLowercase { total: false }" => SeqOp::MakeAsciiLowercase { total: false },
        "MakeAsciiLowercase { total: true }" => SeqOp::MakeAsciiLowercase { total: true },
        "FillRange { total: false }" => SeqOp::FillRange { total: false },
        "FillRange { total: true }" => SeqOp::FillRange { total: true },
        "ExtendFromWithin { total: false }" => SeqOp::ExtendFromWithin { total: false },
        "ExtendFromWithin { total: true }" => SeqOp::ExtendFromWithin { total: true },
        "AtomicLoad { width: None }" => SeqOp::AtomicLoad { width: None },
        "AtomicLoad { width: Some(4) }" => SeqOp::AtomicLoad { width: Some(4) },
        "AtomicLoad { width: Some(8) }" => SeqOp::AtomicLoad { width: Some(8) },
        "AtomicStore { width: None }" => SeqOp::AtomicStore { width: None },
        "AtomicStore { width: Some(4) }" => SeqOp::AtomicStore { width: Some(4) },
        "AtomicStore { width: Some(8) }" => SeqOp::AtomicStore { width: Some(8) },
        _ if s.starts_with("Str(") && s.ends_with(')') => {
            SeqOp::Str(parse_str_op(&s[4..s.len() - 1])?)
        }
        _ if s.starts_with("Hoisted(") && s.ends_with(')') => {
            SeqOp::Hoisted(match &s[8..s.len() - 1] {
                "Get" => Access::Get,
                "Set" => Access::Set,
                "TryGet" => Access::TryGet,
                "TrySet" => Access::TrySet,
                inner => (0..24)
                    .filter_map(Wide::from_code)
                    .find(|w| format!("Wide({w:?})") == inner)
                    .map(Access::Wide)?,
            })
        }
        _ if s.starts_with("BoundsGuard { ") && s.ends_with(" }") => {
            let inner = s.strip_prefix("BoundsGuard { ")?.strip_suffix(" }")?;
            let (inc_part, form_part) = inner.split_once(", ")?;
            let inclusive = parse_bool(inc_part.strip_prefix("inclusive: ")?)?;
            let form_inner = form_part
                .strip_prefix("form: IndexForm { ")?
                .strip_suffix(" }")?;
            let mut parts = form_inner.split(", ");
            let negated = parse_bool(parts.next()?.strip_prefix("negated: ")?)?;
            let plus: u8 = parts.next()?.strip_prefix("plus: ")?.parse().ok()?;
            let minus: u8 = parts.next()?.strip_prefix("minus: ")?.parse().ok()?;
            let scaled = parse_bool(parts.next()?.strip_prefix("scaled: ")?)?;
            let outer_plus: u8 = parts.next()?.strip_prefix("outer_plus: ")?.parse().ok()?;
            let outer_minus: u8 = parts.next()?.strip_prefix("outer_minus: ")?.parse().ok()?;
            let width: u8 = parts.next()?.strip_prefix("width: ")?.parse().ok()?;
            if parts.next().is_some() {
                return None;
            }
            SeqOp::BoundsGuard {
                inclusive,
                form: IndexForm {
                    negated,
                    plus,
                    minus,
                    scaled,
                    outer_plus,
                    outer_minus,
                    width,
                },
            }
        }
        _ if s.starts_with("Wide(Wide { ") && s.ends_with(" })") => {
            let inner = s.strip_prefix("Wide(Wide { ")?.strip_suffix(" })")?;
            let mut parts = inner.split(", ");
            let bytes: u8 = parts.next()?.strip_prefix("bytes: ")?.parse().ok()?;
            let big = parse_bool(parts.next()?.strip_prefix("big: ")?)?;
            let write = parse_bool(parts.next()?.strip_prefix("write: ")?)?;
            let total = parse_bool(parts.next()?.strip_prefix("total: ")?)?;
            if parts.next().is_some() {
                return None;
            }
            SeqOp::Wide(Wide {
                bytes,
                big,
                write,
                total,
            })
        }
        _ if s.starts_with("Vector(SliceIo { ") && s.ends_with(" })") => {
            let inner = s.strip_prefix("Vector(SliceIo { ")?.strip_suffix(" })")?;
            let (shape_str, rest) = inner.split_once(", store: ")?;
            let shape = parse_shape(shape_str.strip_prefix("shape: ")?)?;
            let (store_str, masked_str) = rest.split_once(", masked: ")?;
            let store = parse_bool(store_str)?;
            let masked = parse_bool(masked_str)?;
            SeqOp::Vector(SliceIo {
                shape,
                store,
                masked,
            })
        }
        _ => return None,
    })
}

fn parse_intrinsic(s: &str) -> Option<vesper::vector::Intrinsic> {
    use vesper::vector::{BinOp, CmpOp, Conv, Intrinsic as I, MaskOp, ReduceOp, ShiftOp, UnaryOp};
    Some(match s {
        "Splat" => I::Splat,
        "From" => I::From,
        "Binary(Add)" => I::Binary(BinOp::Add),
        "Binary(Sub)" => I::Binary(BinOp::Sub),
        "Binary(Mul)" => I::Binary(BinOp::Mul),
        "Binary(Div)" => I::Binary(BinOp::Div),
        "Binary(Min)" => I::Binary(BinOp::Min),
        "Binary(Max)" => I::Binary(BinOp::Max),
        "Binary(And)" => I::Binary(BinOp::And),
        "Binary(Or)" => I::Binary(BinOp::Or),
        "Binary(Xor)" => I::Binary(BinOp::Xor),
        "Binary(SaturatingAdd)" => I::Binary(BinOp::SaturatingAdd),
        "Binary(SaturatingSub)" => I::Binary(BinOp::SaturatingSub),
        "Not" => I::Not,
        "Unary(Sqrt)" => I::Unary(UnaryOp::Sqrt),
        "Unary(Abs)" => I::Unary(UnaryOp::Abs),
        "Unary(Neg)" => I::Unary(UnaryOp::Neg),
        "MulAdd" => I::MulAdd,
        "Convert(ToBits)" => I::Convert(Conv::ToBits),
        "Convert(FromBits)" => I::Convert(Conv::FromBits),
        "Convert(Widen)" => I::Convert(Conv::Widen),
        "Convert(Narrow)" => I::Convert(Conv::Narrow),
        "Shift(Shl)" => I::Shift(ShiftOp::Shl),
        "Shift(Shr)" => I::Shift(ShiftOp::Shr),
        "Compare(Eq)" => I::Compare(CmpOp::Eq),
        "Compare(Ne)" => I::Compare(CmpOp::Ne),
        "Compare(Lt)" => I::Compare(CmpOp::Lt),
        "Compare(Le)" => I::Compare(CmpOp::Le),
        "Compare(Gt)" => I::Compare(CmpOp::Gt),
        "Compare(Ge)" => I::Compare(CmpOp::Ge),
        "Select" => I::Select,
        "MaskBinary(And)" => I::MaskBinary(MaskOp::And),
        "MaskBinary(Or)" => I::MaskBinary(MaskOp::Or),
        "MaskBinary(Xor)" => I::MaskBinary(MaskOp::Xor),
        "MaskNot" => I::MaskNot,
        "MaskCount" => I::MaskCount,
        "MaskBitmask" => I::MaskBitmask,
        "MaskAny" => I::MaskAny,
        "MaskAll" => I::MaskAll,
        "Reduce(Add)" => I::Reduce(ReduceOp::Add),
        "Reduce(Xor)" => I::Reduce(ReduceOp::Xor),
        "Reduce(Or)" => I::Reduce(ReduceOp::Or),
        "Reduce(And)" => I::Reduce(ReduceOp::And),
        "Reduce(Min)" => I::Reduce(ReduceOp::Min),
        "Reduce(Max)" => I::Reduce(ReduceOp::Max),
        "Extract" => I::Extract,
        "Replace" => I::Replace,
        "Shuffle" => I::Shuffle,
        "LoadMasked" => I::LoadMasked,
        "Load" => I::Load,
        "Store" => I::Store,
        "StoreMasked" => I::StoreMasked,
        "InBounds" => I::InBounds,
        "Active" => I::Active,
        "IsaSupported" => I::IsaSupported,
        _ => return None,
    })
}

fn parse_vector_op(s: &str) -> Option<VectorOp> {
    if let Some(p) = s
        .strip_prefix("IsaSupported(")
        .and_then(|x| x.strip_suffix(')'))
    {
        return vesper::vector::Profile::from_name(p).map(VectorOp::IsaSupported);
    }
    let inner = s.strip_prefix("Lanes { ")?.strip_suffix(" }")?;
    let (intr_str, rest) = inner.split_once(", shape: ")?;
    let intrinsic = parse_intrinsic(intr_str.strip_prefix("intrinsic: ")?)?;
    let (shape_str, consts_str) = rest.split_once(", constants: [")?;
    let shape = parse_shape(shape_str)?;
    let consts_inner = consts_str.strip_suffix(']')?;
    let constants = if consts_inner.is_empty() {
        vec![]
    } else {
        consts_inner
            .split(", ")
            .map(|c| c.parse::<u16>().ok())
            .collect::<Option<Vec<_>>>()?
    };
    Some(VectorOp::Lanes {
        intrinsic,
        shape,
        constants,
    })
}

fn parse_tiled_op(s: &str) -> Option<TiledOp> {
    if s == "Len" {
        return Some(TiledOp::Len);
    }
    if let Some(w) = s
        .strip_prefix("TileCount { tile_width: ")
        .and_then(|x| x.strip_suffix(" }"))
    {
        return Some(TiledOp::TileCount {
            tile_width: w.parse().ok()?,
        });
    }
    let (kind, rest) = s.split_once(" { ")?;
    let rest = rest.strip_suffix(" }")?;
    match kind {
        "New" | "WithCapacity" | "Push" | "Get" | "Set" => {
            let (adt, tail) = parse_quoted_str(rest.strip_prefix("adt: ")?)?;
            if !tail.is_empty() {
                return None;
            }
            Some(match kind {
                "New" => TiledOp::New { adt },
                "WithCapacity" => TiledOp::WithCapacity { adt },
                "Push" => TiledOp::Push { adt },
                "Get" => TiledOp::Get { adt },
                _ => TiledOp::Set { adt },
            })
        }
        "WithRegion" => {
            let (adt, tail) = parse_quoted_str(rest.strip_prefix("adt: ")?)?;
            let (region_label, tail) = parse_quoted_str(tail.strip_prefix(", region_label: ")?)?;
            if !tail.is_empty() {
                return None;
            }
            Some(TiledOp::WithRegion { adt, region_label })
        }
        "ColGet" | "ColSet" => {
            let (adt, tail) = parse_quoted_str(rest.strip_prefix("adt: ")?)?;
            let (field, tail) = parse_quoted_str(tail.strip_prefix(", field: ")?)?;
            if !tail.is_empty() {
                return None;
            }
            Some(if kind == "ColGet" {
                TiledOp::ColGet { adt, field }
            } else {
                TiledOp::ColSet { adt, field }
            })
        }
        "LoadTileVec" => {
            let (adt, tail) = parse_quoted_str(rest.strip_prefix("adt: ")?)?;
            let (field, tail) = parse_quoted_str(tail.strip_prefix(", field: ")?)?;
            let shape = parse_shape(tail.strip_prefix(", shape: ")?)?;
            Some(TiledOp::LoadTileVec { adt, field, shape })
        }
        _ => None,
    }
}

fn parse_fip_op(s: &str) -> Option<FipOp> {
    match s {
        "BoxNew" => Some(FipOp::BoxNew),
        "BoxNewInCaller" => Some(FipOp::BoxNewInCaller),
        _ if s.starts_with("BoxReuse { ") && s.ends_with(" }") => {
            let inner = s.strip_prefix("BoxReuse { ")?.strip_suffix(" }")?;
            let mut parts = inner.split(", ");
            let bind_dest: u32 = parts.next()?.strip_prefix("bind_dest: ")?.parse().ok()?;
            let slot_index: usize = parts.next()?.strip_prefix("slot_index: ")?.parse().ok()?;
            let size: u32 = parts.next()?.strip_prefix("size: ")?.parse().ok()?;
            if parts.next().is_some() {
                return None;
            }
            Some(FipOp::BoxReuse {
                bind_dest,
                slot_index,
                size,
            })
        }
        _ => None,
    }
}

/// The payload a Vesper pass made for pool `kind` with `label`, or `None`
/// for an entry of the input pool.
fn made_payload(kind: u64, label: u64, names: &[String]) -> Option<Payload> {
    use vesper::seq::{Access, IndexForm, Wide};
    match kind {
        HOISTED_KIND => Some(Payload::Seq(SeqOp::Hoisted(match label {
            0 => Access::Get,
            1 => Access::Set,
            2 => Access::TryGet,
            HOISTED_WIDE_BASE..56 => {
                Access::Wide(Wide::from_code((label - HOISTED_WIDE_BASE) as u8)?)
            }
            _ => Access::TrySet,
        }))),
        6 => Some(Payload::Seq(SeqOp::BoundsGuard {
            inclusive: label & 1 != 0,
            form: IndexForm {
                negated: label & 2 != 0,
                plus: ((label >> 8) & 15) as u8,
                minus: ((label >> 12) & 15) as u8,
                scaled: label & 4 != 0,
                outer_plus: ((label >> 16) & 15) as u8,
                outer_minus: ((label >> 20) & 15) as u8,
                width: match ((label >> 24) & 255) as u8 {
                    0 => 1,
                    w => w,
                },
            },
        })),
        POOL_MAKE_SEQ => names
            .get(label as usize)
            .and_then(|s| parse_seq_op(s))
            .map(Payload::Seq),
        POOL_MAKE_VECTOR => names
            .get(label as usize)
            .and_then(|s| parse_vector_op(s))
            .map(Payload::Vector),
        POOL_MAKE_TILED => names
            .get(label as usize)
            .and_then(|s| parse_tiled_op(s))
            .map(Payload::Tiled),
        POOL_MAKE_FIP => names
            .get(label as usize)
            .and_then(|s| parse_fip_op(s))
            .map(Payload::Fip),
        _ => None,
    }
}

// ------------------------------------------------------------------ decoder

fn pass_of(x: u64) -> Pass {
    match x {
        1 => Pass::Inout,
        2 => Pass::Sink,
        _ => Pass::In,
    }
}

fn mode_of(x: u64) -> Mode {
    match x {
        1 => Mode::Affine,
        2 => Mode::Linear,
        _ => Mode::Copy,
    }
}

/// The program section reader: names, types and paths resolved.
struct Dec<'a> {
    r: Words<'a>,
    names: Vec<String>,
    types: Vec<Type>,
    paths: Vec<Vec<String>>,
    pool: &'a Pool,
    /// Pool indices of the stream, mapped to `pool` (the entries a Vesper
    /// pass kept, which it may have reordered). An index past `pool` is
    /// an entry of `made`.
    pool_map: Vec<usize>,
    /// Payloads a Vesper pass made itself ([`made_payload`]).
    made: Vec<Payload>,
}

impl Dec<'_> {
    fn next(&mut self) -> u64 {
        self.r.next()
    }

    fn count(&mut self) -> usize {
        self.r.count()
    }

    fn u32(&mut self) -> u32 {
        self.next() as u32
    }

    fn usize(&mut self) -> usize {
        self.next() as usize
    }

    fn name(&mut self) -> String {
        let i = self.next() as usize;
        self.names.get(i).cloned().unwrap_or_default()
    }

    fn opt_name(&mut self) -> Option<String> {
        let i = self.next() as usize;
        (i != 0).then(|| self.names.get(i - 1).cloned().unwrap_or_default())
    }

    fn ty(&mut self) -> Type {
        let i = self.next() as usize;
        self.types.get(i).cloned().unwrap_or(Type::Infer)
    }

    fn path(&mut self) -> Vec<String> {
        let i = self.next() as usize;
        self.paths.get(i).cloned().unwrap_or_default()
    }

    fn payload(&mut self) -> Payload {
        let i = self.next() as usize;
        let at = self.pool_map.get(i).copied().unwrap_or(usize::MAX);
        let n = self.pool.items.len();
        let made = at.checked_sub(n).and_then(|j| self.made.get(j));
        self.pool
            .items
            .get(at)
            .or(made)
            .cloned()
            .unwrap_or(Payload::Fip(FipOp::BoxNew))
    }

    fn place(&mut self) -> Place {
        let root = self.name();
        let path = self.path();
        Place { root, path }
    }

    fn literal(&mut self) -> Literal {
        let tag = self.next();
        match tag {
            0 => {
                let lo = self.next() as u128;
                let hi = self.next() as u128;
                Literal::Int((hi << 64 | lo) as i128)
            }
            1 => {
                let x = f64::from_bits(self.next());
                self.next();
                Literal::Float(x)
            }
            2 => {
                let b = self.next() != 0;
                self.next();
                Literal::Bool(b)
            }
            4 => {
                let lo = self.next() as u128;
                let hi = self.next() as u128;
                Literal::WideInt(hi << 64 | lo)
            }
            5 => {
                let bytes =
                    vesper::ast::bytes_from_symbol(&self.name()).expect("byte string symbol");
                self.next();
                Literal::ByteString(bytes)
            }
            _ => {
                let s = self.name();
                self.next();
                Literal::String(s)
            }
        }
    }

    fn pattern(&mut self, depth: usize) -> Pattern {
        let kind = self.next();
        let span = self.usize()..self.usize();
        if depth > 512 {
            return Pattern {
                integer_kind: None,
                float_kind: None,
                kind: PatternKind::Wild,
                span,
            };
        }
        let kind = match kind {
            1 => PatternKind::Bind(self.name()),
            2 => PatternKind::Literal(self.literal()),
            3 => {
                let n = self.count();
                PatternKind::Tuple((0..n).map(|_| self.pattern(depth + 1)).collect())
            }
            4 => {
                let name = self.name();
                let named = self.next() != 0;
                let n = self.count();
                let fields = (0..n)
                    .map(|_| {
                        let f = self.name();
                        (f, self.pattern(depth + 1))
                    })
                    .collect();
                PatternKind::Constructor {
                    name,
                    fields,
                    named,
                }
            }
            5 => PatternKind::Range {
                first: Box::new(self.pattern(depth + 1)),
                last: Box::new(self.pattern(depth + 1)),
            },
            _ => PatternKind::Wild,
        };
        Pattern {
            kind,
            span,
            integer_kind: None,
            float_kind: None,
        }
    }

    fn args(&mut self) -> Vec<Argument> {
        let n = self.count();
        (0..n)
            .map(|_| {
                let pass = pass_of(self.next());
                let value = self.u32();
                let root = self.opt_name();
                let path = self.path();
                Argument {
                    pass,
                    value,
                    place: root.map(|root| Place { root, path }),
                }
            })
            .collect()
    }

    fn values(&mut self) -> Vec<u32> {
        let n = self.count();
        (0..n).map(|_| self.u32()).collect()
    }

    fn aliases(&mut self) -> BTreeMap<String, String> {
        let n = self.count();
        (0..n)
            .map(|_| {
                let k = self.name();
                (k, self.name())
            })
            .collect()
    }

    fn moves(&mut self) -> Vec<Place> {
        let n = self.count();
        (0..n).map(|_| self.place()).collect()
    }

    fn expr(&mut self) -> Expr {
        match self.payload() {
            Payload::Expr(e) => e,
            _ => Expr {
                kind: vesper::ast::ExprKind::Tuple(vec![]),
                span: 0..0,
            },
        }
    }

    fn op(&mut self, code: u64) -> Op {
        match code {
            0 => Op::Constant(self.literal()),
            2 => {
                let root = self.name();
                let path = self.path();
                let pass = pass_of(self.next());
                let n = self.count();
                let projections = (0..n).map(|_| self.path()).collect();
                Op::Read {
                    root,
                    path,
                    pass,
                    projections,
                }
            }
            3 => {
                let value = self.u32();
                Op::Bind {
                    value,
                    pattern: self.pattern(0),
                }
            }
            4 => {
                let place = self.name();
                let op = self.name();
                Op::Write {
                    place,
                    op,
                    value: self.u32(),
                }
            }
            5 => {
                let o = self.name();
                Op::Unary(o, self.u32())
            }
            6 => {
                let o = self.name();
                let a = self.u32();
                Op::Binary(o, a, self.u32())
            }
            7 => Op::Tuple(self.values()),
            8 => {
                let n = self.name();
                let k = self.count();
                let fs = (0..k)
                    .map(|_| {
                        let f = self.name();
                        (f, self.u32())
                    })
                    .collect();
                Op::Data(n, fs)
            }
            9 => {
                let v = self.u32();
                Op::Project(v, self.name())
            }
            10 => {
                let a = self.u32();
                Op::Index(a, self.u32())
            }
            11 => {
                let callee = self.name();
                let args = self.args();
                let k = self.count();
                let types = (0..k).map(|_| self.ty()).collect();
                Op::Call {
                    callee,
                    args,
                    types,
                    capability: self.opt_name(),
                }
            }
            12 => {
                let callee = self.u32();
                Op::Indirect {
                    callee,
                    args: self.args(),
                }
            }
            13 => Op::Try(self.u32()),
            14 => {
                let expr = self.expr();
                let aliases = self.aliases();
                Op::Closure {
                    expr,
                    aliases,
                    moves: self.moves(),
                }
            }
            15 => {
                let has = self.next() != 0;
                let v = self.u32();
                let expr = self.expr();
                let aliases = self.aliases();
                Op::Handle {
                    state_value: has.then_some(v),
                    expr,
                    aliases,
                    moves: self.moves(),
                }
            }
            16 => {
                let op = match self.payload() {
                    Payload::Vector(op) => op,
                    _ => return Op::Unit,
                };
                Op::Vector {
                    op,
                    args: self.values(),
                }
            }
            17 => {
                let op = match self.payload() {
                    Payload::Tiled(op) => op,
                    _ => return Op::Unit,
                };
                let args = self.args();
                Op::Tiled {
                    op,
                    args,
                    capability: self.opt_name(),
                }
            }
            18 => {
                let op = match self.payload() {
                    Payload::Seq(op) => op,
                    _ => return Op::Unit,
                };
                Op::Seq {
                    op,
                    args: self.args(),
                }
            }
            19 => {
                let op = match self.payload() {
                    Payload::Fip(op) => op,
                    _ => return Op::Unit,
                };
                Op::Fip {
                    op,
                    args: self.args(),
                }
            }
            20 => Op::Loop,
            21 => {
                let value = self.u32();
                Op::Exit {
                    value,
                    owner: self.name(),
                }
            }
            _ => Op::Unit,
        }
    }

    fn terminator(&mut self, code: u64) -> Terminator {
        match code {
            0 => Terminator::Return(self.u32()),
            1 => {
                let block = self.usize();
                Terminator::Jump {
                    block,
                    args: self.values(),
                }
            }
            2 => {
                let condition = self.u32();
                let yes = self.usize();
                Terminator::Branch {
                    condition,
                    yes,
                    no: self.usize(),
                }
            }
            3 => {
                let value = self.u32();
                let n = self.count();
                let arms = (0..n)
                    .map(|_| {
                        let p = self.pattern(0);
                        (p, self.usize())
                    })
                    .collect();
                Terminator::Match { value, arms }
            }
            _ => Terminator::Unreachable,
        }
    }

    fn drop(&mut self) -> FipDrop {
        match self.next() {
            0 => {
                let v = self.u32();
                FipDrop::Value(v, self.ty())
            }
            1 => {
                let p = self.place();
                FipDrop::Place(p, self.ty())
            }
            _ => {
                let value = self.u32();
                let ty = self.ty();
                FipDrop::OtherFields {
                    value,
                    ty,
                    keep: self.name(),
                }
            }
        }
    }

    fn inst_drops(&mut self) -> BTreeMap<usize, Vec<(usize, FipDrop)>> {
        let n = self.count();
        (0..n)
            .map(|_| {
                let b = self.usize();
                let k = self.count();
                let ds = (0..k)
                    .map(|_| {
                        let i = self.usize();
                        (i, self.drop())
                    })
                    .collect();
                (b, ds)
            })
            .collect()
    }

    fn function(&mut self) -> FunctionIr {
        let name = self.name();
        let np = self.count();
        let params = (0..np)
            .map(|_| {
                let name = self.name();
                let pass = pass_of(self.next());
                let k = self.count();
                let projections = (0..k).map(|_| self.path()).collect();
                let ty = self.ty();
                let span = self.usize()..self.usize();
                Param {
                    projection_passes: vec![],
                    name,
                    pass,
                    projections,
                    ty,
                    span,
                }
            })
            .collect();
        let result = self.ty();
        let effects = match self.ty() {
            Type::Row(e) => e,
            _ => Effects::default(),
        };
        let n = self.count();
        let bounds = (0..n)
            .map(|_| {
                let k = self.name();
                (k, mode_of(self.next()))
            })
            .collect();
        let n = self.count();
        let external_captures: BTreeSet<String> = (0..n).map(|_| self.name()).collect();
        let n = self.count();
        let values = (0..n)
            .map(|_| {
                let v = self.u32();
                (v, self.ty())
            })
            .collect();
        let n = self.count();
        let locals = (0..n)
            .map(|_| {
                let k = self.name();
                (k, self.ty())
            })
            .collect();
        let nb = self.count();
        let blocks = (0..nb).map(|_| self.block()).collect();
        let n = self.count();
        let fip_call_slots = (0..n)
            .map(|_| {
                let v = self.u32();
                let kind = self.next();
                let bind_dest = self.u32();
                let slot_index = self.usize();
                let size = self.u32();
                let s = if kind == 0 {
                    CallSlot::CallerSlot
                } else {
                    CallSlot::ReuseSlot {
                        bind_dest,
                        slot_index,
                        size,
                    }
                };
                (v, s)
            })
            .collect();
        let n = self.count();
        let fip_join_slots = (0..n)
            .map(|_| {
                let b = self.usize();
                let k = self.count();
                let slots = (0..k)
                    .map(|_| {
                        let v = self.u32();
                        let s = self.usize();
                        let m = self.count();
                        let incoming = (0..m)
                            .map(|_| {
                                let pb = self.usize();
                                let pv = self.u32();
                                (pb, pv, self.usize())
                            })
                            .collect();
                        FipJoinSlot {
                            dest_slot: (v, s),
                            incoming,
                        }
                    })
                    .collect();
                (b, slots)
            })
            .collect();
        let box_drops_before_inst = self.inst_drops();
        let box_drops_after_inst = self.inst_drops();
        let n = self.count();
        let box_drops_before_term = (0..n)
            .map(|_| {
                let b = self.usize();
                let k = self.count();
                (b, (0..k).map(|_| self.drop()).collect())
            })
            .collect();
        FunctionIr {
            fission: Default::default(),
            name,
            params,
            result,
            effects,
            bounds,
            external_captures,
            blocks,
            values,
            locals,
            fip_call_slots,
            fip_join_slots,
            box_drops_before_inst,
            box_drops_after_inst,
            box_drops_before_term,
        }
    }

    fn block(&mut self) -> Block {
        let entry_token = self.u32();
        let n = self.count();
        let incoming_tokens = (0..n)
            .map(|_| {
                let b = self.usize();
                (b, self.u32())
            })
            .collect();
        let outgoing_token = self.u32();
        let params = self.values();
        let n = self.count();
        let instructions = (0..n)
            .map(|_| {
                let dest = self.u32();
                let ty = self.ty();
                let span = self.usize()..self.usize();
                let has = self.next() != 0;
                let tin = self.u32();
                let tout = self.u32();
                let fallible = self.next() != 0;
                let code = self.next();
                let op = self.op(code);
                Instruction {
                    dest,
                    op,
                    ty,
                    span,
                    token: has.then_some((tin, tout)),
                    fallible,
                }
            })
            .collect();
        let code = self.next();
        let terminator = self.terminator(code);
        Block {
            entry_token,
            incoming_tokens,
            outgoing_token,
            params,
            instructions,
            terminator,
        }
    }
}

fn read_row(r: &mut Words, names: &[String], types: &[Type]) -> Effects {
    let name = |i: u64| names.get(i as usize).cloned().unwrap_or_default();
    let opt = |i: u64| (i != 0).then(|| name(i - 1));
    let ty = |i: u64| types.get(i as usize).cloned().unwrap_or(Type::Infer);
    let n = r.count();
    let mut instances = Vec::with_capacity(n);
    for _ in 0..n {
        let label = opt(r.next());
        let effect = name(r.next());
        let k = r.count();
        let args = (0..k).map(|_| ty(r.next())).collect();
        instances.push(vesper::ast::Effect {
            label,
            name: effect,
            args,
        });
    }
    let tail = opt(r.next());
    Effects { instances, tail }
}

/// One type of check-data's type section (its parts are earlier).
fn read_type(r: &mut Words, names: &[String], types: &[Type]) -> Type {
    let name = |i: u64| names.get(i as usize).cloned().unwrap_or_default();
    let ty = |i: u64| types.get(i as usize).cloned().unwrap_or(Type::Infer);
    match r.next() {
        0 => {
            let negative = r.next() != 0;
            let magnitude = r.next() as i128;
            Type::IntLiteral(if negative { -magnitude } else { magnitude })
        }
        1 => {
            let n = name(r.next());
            let k = r.count();
            Type::Named(n, (0..k).map(|_| ty(r.next())).collect())
        }
        2 => {
            let k = r.count();
            Type::Tuple((0..k).map(|_| ty(r.next())).collect())
        }
        3 => {
            let k = r.count();
            let params = (0..k)
                .map(|_| {
                    let p = pass_of(r.next());
                    (p, ty(r.next()))
                })
                .collect();
            let result = Box::new(ty(r.next()));
            let effects = read_row(r, names, types);
            let mode = mode_of(r.next());
            Type::Function {
                params,
                result,
                effects,
                mode,
            }
        }
        4 => Type::Row(read_row(r, names, types)),
        WIDE_LITERAL_WORD => {
            let negative = r.next() != 0;
            let low = u128::from(r.next());
            let high = u128::from(r.next());
            let magnitude = (high << u64::BITS | low) as i128;
            Type::IntLiteral(if negative {
                magnitude.wrapping_neg()
            } else {
                magnitude
            })
        }
        _ => Type::Infer,
    }
}

/// The type word of an integer literal past 64 bits: a sign, then the
/// magnitude's low and high words (`@vesper/check-data`'s `read_types`).
const WIDE_LITERAL_WORD: u64 = 6;

/// Reads the words of `put_program` (or [`program_words`]) back into a
/// `Program`; `pool` is the payload pool of the input encoding. A corrupt
/// stream decodes to garbage the differential tests catch, never a panic.
pub fn decode_program(words: &[u64], pool: &Pool) -> Program {
    let mut r = Words::new(words);
    let n = r.count();
    let names: Vec<String> = (0..n).map(|_| r.text()).collect();
    let k = r.count();
    let mut types = Vec::with_capacity(k);
    for _ in 0..k {
        let t = read_type(&mut r, &names, &types);
        types.push(t);
    }
    let mut d = Dec {
        r,
        names,
        types,
        paths: vec![],
        pool,
        pool_map: vec![],
        made: vec![],
    };
    // The pool: each entry's kind and label, matched to the input pool by
    // position (a Vesper pass keeps the input's pool and appends only the
    // entries of [`made_payload`]).
    let np = d.count();
    for i in 0..np {
        let kind = d.next();
        let label = d.next();
        match made_payload(kind, label, &d.names) {
            Some(p) => {
                d.pool_map.push(pool.items.len() + d.made.len());
                d.made.push(p);
            }
            None => {
                assert!(
                    kind < POOL_MAKE_SEQ,
                    "unparsed made payload kind={kind} label={:?}",
                    d.names.get(label as usize)
                );
                d.pool_map.push(i);
            }
        }
    }
    let n = d.count();
    for _ in 0..n {
        let k = d.count();
        let p: Vec<String> = (0..k).map(|_| d.name()).collect();
        d.paths.push(p);
    }
    let nf = d.count();
    let mut functions = BTreeMap::new();
    for _ in 0..nf {
        let f = d.function();
        functions.insert(f.name.clone(), f);
    }
    Program { functions }
}

// ------------------------------------------------------------------ dump

/// A name as the dump writes it: quoted, with `\`, `"`, and control bytes
/// escaped (`\n`, `\xHH`); other bytes as they are.
pub fn push_quoted(out: &mut String, s: &str) {
    out.push('"');
    for c in s.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '"' => out.push_str("\\\""),
            '\n' => out.push_str("\\n"),
            c if (c as u32) < 0x20 || c as u32 == 0x7f => {
                write!(out, "\\x{:02x}", c as u32).unwrap();
            }
            c => out.push(c),
        }
    }
    out.push('"');
}

impl Tables {
    fn word(&self, out: &mut String, x: u64, tag: u8) {
        let names = &self.enc.name_list;
        match tag {
            T_NAME => push_quoted(out, names.get(x as usize).map_or("", |s| s)),
            T_OPT_NAME if x == 0 => out.push('-'),
            T_OPT_NAME => push_quoted(out, names.get(x as usize - 1).map_or("", |s| s)),
            T_TYPE => write!(out, "{:?}", self.types[&x]).unwrap(),
            T_PATH => write!(out, "p{x}").unwrap(),
            T_POOL => write!(out, "#{x}").unwrap(),
            T_VALUE => write!(out, "%{x}").unwrap(),
            T_BLOCK => write!(out, "b{x}").unwrap(),
            _ => write!(out, "{x}").unwrap(),
        }
    }

    fn words(&self, out: &mut String, a: usize, n: usize) {
        for i in a..a + n {
            out.push(' ');
            self.word(out, self.ops[i], self.tags[i]);
        }
    }

    /// The canonical dump (`dump_program` of packages/vesper-place-ir).
    pub fn dump(&self) -> String {
        let mut o = String::new();
        for (i, p) in self.pool.items.iter().enumerate() {
            write!(o, "pool #{i} {} ", POOL_KINDS[p.kind() as usize]).unwrap();
            push_quoted(&mut o, &p.label());
            o.push('\n');
        }
        for (i, p) in self.paths.iter().enumerate() {
            write!(o, "path p{i}").unwrap();
            for n in p {
                o.push(' ');
                self.word(&mut o, *n, T_NAME);
            }
            o.push('\n');
        }
        for f in &self.fns {
            o.push_str("fn ");
            self.word(&mut o, f.name, T_NAME);
            o.push('\n');
            o.push_str("  header");
            self.words(&mut o, f.ha, f.hn);
            o.push('\n');
            for (bi, b) in self.blocks[f.b0..f.b0 + f.bc].iter().enumerate() {
                write!(o, "  b{bi}").unwrap();
                self.words(&mut o, b.ha, b.hn);
                o.push('\n');
                for i in &self.insts[b.i0..b.i0 + b.ic] {
                    write!(o, "    %{} ", i.dest).unwrap();
                    self.word(&mut o, i.ty, T_TYPE);
                    write!(
                        o,
                        " = {}",
                        OP_NAMES.get(i.op as usize).copied().unwrap_or("?")
                    )
                    .unwrap();
                    self.words(&mut o, i.a, i.n);
                    write!(o, " @{}..{}", i.s0, i.s1).unwrap();
                    if i.has_token != 0 {
                        write!(o, " tok {}->{}", i.tin, i.tout).unwrap();
                    }
                    if i.fallible != 0 {
                        o.push_str(" fallible");
                    }
                    o.push('\n');
                }
                write!(o, "    term {}", b.term).unwrap();
                self.words(&mut o, b.ta, b.tn);
                o.push('\n');
            }
            o.push_str("  trailer");
            self.words(&mut o, f.ta, f.tn);
            o.push('\n');
        }
        o
    }
}

/// The canonical dump of `program`.
pub fn dump(program: &Program) -> String {
    let mut t = Tables::of(program);
    t.label_names();
    t.dump()
}

// ------------------------------------------------------------------ pass harness

/// What [`compare_pass`] found; `None` fields agree.
#[derive(Debug, Default)]
pub struct PassOutcome {
    /// The first differing line of the two outputs' canonical dumps.
    pub dump: Option<String>,
    /// The outputs are not `Debug`-equal (the dump can hide nothing the
    /// words carry, so this only fires with `dump`, or on a payload).
    pub debug: bool,
    /// `ir_check::validate` disagrees on the two outputs.
    pub ir_check: bool,
    /// The input could not be encoded; nothing was compared.
    pub skipped: bool,
}

impl PassOutcome {
    pub fn agrees(&self) -> bool {
        self.dump.is_none() && !self.debug && !self.ir_check
    }
}

fn first_line_difference(a: &str, b: &str) -> Option<String> {
    let (x, y): (Vec<&str>, Vec<&str>) = (a.lines().collect(), b.lines().collect());
    (0..x.len().max(y.len())).find_map(|i| {
        let (p, q) = (x.get(i).copied(), y.get(i).copied());
        (p != q).then(|| {
            format!(
                "line {}:\n  rust:   {}\n  vesper: {}",
                i + 1,
                p.unwrap_or("<end>"),
                q.unwrap_or("<end>")
            )
        })
    })
}

/// Programs with more instructions than this skip [`compare_pass`]'s IR
/// check.
pub const IR_CHECK_CAP: usize = 20_000;

/// The instructions of `p`.
pub fn instructions(p: &Program) -> usize {
    p.functions
        .values()
        .flat_map(|f| &f.blocks)
        .map(|b| b.instructions.len())
        .sum()
}

/// The pass harness of the SH3 IR lanes: runs the Rust pass `rust` and the
/// Vesper pass `vesper` (input bytes of [`program_input`] to the words of
/// `put_program`) on the same `input`, and compares the outputs: their
/// canonical dumps, `Debug` equality, and the IR check's diagnostics on
/// each below [`IR_CHECK_CAP`] instructions (`@vesper/ir-check` runs
/// through `ir_check::validate` in the hybrid build). JIT results go through the swap point instead
/// (tests/self_host_place_ir_jit.rs).
pub fn compare_pass(
    world: &World,
    input: &Program,
    rust: impl FnOnce(&mut Program),
    vesper: impl FnOnce(&[u8]) -> Vec<u64>,
) -> PassOutcome {
    let Some(theirs) = through_vesper(Some(world), input, vesper) else {
        return PassOutcome {
            skipped: true,
            ..PassOutcome::default()
        };
    };
    let mut ours = input.clone();
    rust(&mut ours);
    let dump = first_line_difference(&dump(&ours), &dump(&theirs));
    let debug = format!("{ours:?}") != format!("{theirs:?}");
    // The IR check of a large optimized package can take minutes (one
    // inlined package: 247 s), so it runs only below the cap.
    let ir_check = instructions(input) <= IR_CHECK_CAP
        && vesper::ir_check::validate(world, &ours) != vesper::ir_check::validate(world, &theirs);
    PassOutcome {
        dump,
        debug,
        ir_check,
        skipped: false,
    }
}
