//! Direct machine-code tapes for the native Pulse ABI fixtures. The prototype
//! stays independent of the compiler so it serves as a behavioral reference.

use vesper_fiber_abi::abi::{OP_READ, OP_YIELD, ResumeKind, exit, offsets};

pub const PARK: usize = 0;
pub const ENTRY: usize = 1;
pub const MID: usize = 2;
pub const LEAF: usize = 3;
pub const NESTED: usize = 4;
pub const STALE: usize = 5;
pub const CLEANUP: usize = 6;
pub const PULSE: usize = 7;
pub const NAMES: [&str; PULSE + 1] = [
    "vesper_fiber_park",
    "vesper_proto_deep_entry",
    "vesper_proto_deep_mid",
    "vesper_proto_deep_leaf",
    "vesper_proto_nested",
    "vesper_proto_stale_base",
    "vesper_proto_cancel_repark",
    "vesper_proto_pulse_read",
];

pub const OUTER: usize = 0;
pub const INNER: usize = 1;
pub const OP_ASK: u32 = 4;
pub const EFFECT_ASK: u32 = 4;
pub const CANCEL_NOTE: u64 = 0xCA9CE1;
pub const CANCEL_TWICE_NOTE: u64 = 0xCA9CE2;
pub const CLEANUP_DONE: u64 = 1000;
pub const WORD: usize = size_of::<u64>();
pub const COUNTER: usize = 0;
pub const EXIT_NOTE: usize = 1;
pub const NESTED_INNER: usize = 4;
pub const NESTED_OUTER: usize = 5;
pub const ENTRY_SECRET: usize = 6;
pub const MID_SECRET: usize = 7;
pub const DATA_BYTES: usize = (MID_SECRET + 1) * WORD;
pub const STANDARD_DATA_BYTES: usize = (NESTED_OUTER + 1) * WORD;
pub const FRAME_WORDS: usize = 2;
pub const EFFECT_CLOCK: u32 = 1;
pub const EFFECT_NET: u32 = 3;
pub const OP_NOW: u32 = 1;
pub const NET: usize = 2;
pub const INBOX: usize = (EXIT_NOTE + 1) * WORD;
pub const CAPACITY: usize = 16;
pub const READ_LEN: u64 = 8;

const WORD_BITS: u64 = u64::BITS as u64;
const DWORD_BITS: u64 = u32::BITS as u64;
const CONTEXT: u64 = 0;
const ARGUMENT: u64 = 1;
const ARITY: u64 = 2;
const RECORD_WORDS: usize = 4;
const CONSTANT: u64 = 0;
const ADD: u64 = 1;
const MUL: u64 = 3;
const COMPARE: u64 = 12;
const EQUAL: u64 = 0;
const NOT_EQUAL: u64 = 1;
const UNSIGNED_LESS: u64 = 6;
const SELECT: u64 = 14;
const SIGN_EXTEND: u64 = 17;
const LOAD: u64 = 23;
const STORE_DWORD: u64 = 26;
const STORE_QWORD: u64 = 27;
const BRANCH_ZERO: u64 = 28;
const EARLY_RETURN: u64 = 29;
const STACK_SLOT: u64 = 30;
const STACK_ADDRESS: u64 = 31;
const STACK_LOAD: u64 = 32;
const STACK_STORE_DWORD: u64 = 35;
const STACK_STORE_QWORD: u64 = 36;
const CALL: u64 = 38;
const CALL_ARGUMENT: u64 = 39;
const FLOAT_CONSTANT: u64 = 80;
const FLOAT_MUL: u64 = 83;
const FLOAT_STACK_LOAD: u64 = 98;
const FLOAT_STACK_STORE64: u64 = 100;
const FLOAT_TO_SIGNED_SAT: u64 = 139;
const STACK_POINTER: u64 = 155;
const READ_FRAME_POINTER: u64 = 210;
const INDIRECT_CALL: u64 = 1 << (u64::BITS - 1);
const FAILURE: u64 = u64::MAX;
const NESTED_SCALE: u64 = 1000;
const YIELD_INCREMENT: u64 = 10;

struct Tape(Vec<u64>);

struct Resume {
    kind: u64,
    value: u64,
    data: u64,
}

impl Tape {
    fn emit(&mut self, op: u64, left: u64, right: u64, extra: u64) -> u64 {
        let value = ARITY + (self.0.len() / RECORD_WORDS) as u64;
        self.0.extend([op, left, right, extra]);
        value
    }

    fn constant(&mut self, value: u64) -> u64 {
        self.emit(CONSTANT, value, 0, 0)
    }

    fn add(&mut self, value: u64, increment: u64) -> u64 {
        let operand = self.constant(increment);
        self.emit(ADD, value, operand, WORD_BITS)
    }

    fn data(&mut self) -> u64 {
        self.emit(LOAD, CONTEXT, offsets::CTX_DATA_BASE as u64, WORD_BITS)
    }

    fn store(&mut self, data: u64, index: usize, value: u64) {
        self.emit(STORE_QWORD, data, value, (index * WORD) as u64);
    }

    fn counter(&mut self, data: u64, increment: u64) -> u64 {
        let old = self.emit(LOAD, data, (COUNTER * WORD) as u64, WORD_BITS);
        let new = self.add(old, increment);
        self.store(data, COUNTER, new);
        new
    }

    fn finish(&mut self, status: u64, result: u64) -> u64 {
        self.emit(STORE_QWORD, CONTEXT, result, offsets::CTX_RESULT as u64);
        self.constant(status)
    }

    fn return_if(&mut self, condition: u64, result: u64) {
        let branch = self.emit(BRANCH_ZERO, condition, 0, 0);
        self.emit(EARLY_RETURN, result, 0, branch);
    }

    fn park(&mut self, depth: usize, op: u32, arg: u64, violation: u64) -> Resume {
        self.park_with_args(depth, op, [arg, arg], violation)
    }

    fn park_with_args(&mut self, depth: usize, op: u32, args: [u64; 2], violation: u64) -> Resume {
        let evidence = self.emit(LOAD, CONTEXT, offsets::CTX_EVIDENCE as u64, WORD_BITS);
        let slots = self.emit(LOAD, evidence, offsets::EV_SLOTS as u64, WORD_BITS);
        let at = depth as u64 * offsets::SLOT_SIZE as u64 + offsets::SLOT_IDENTITY as u64;
        let identity = self.emit(LOAD, slots, at, WORD_BITS);
        let op = self.constant(u64::from(op));
        let zero = self.constant(0);
        let field = |offset| (offsets::CTX_PARK + offset) as u64;
        self.emit(
            STORE_QWORD,
            CONTEXT,
            identity,
            field(offsets::PARK_EVIDENCE),
        );
        self.emit(STORE_DWORD, CONTEXT, op, field(offsets::PARK_OP));
        self.emit(STORE_DWORD, CONTEXT, zero, field(offsets::PARK_FLAGS));
        self.emit(STORE_QWORD, CONTEXT, args[0], field(offsets::PARK_ARG0));
        self.emit(STORE_QWORD, CONTEXT, args[1], field(offsets::PARK_ARG1));
        self.emit(CALL_ARGUMENT, CONTEXT, 0, 0);
        let signal = self.emit(CALL, PARK as u64, 1, 0);
        let invalid = self.constant(violation);
        let null = self.emit(COMPARE, signal, zero, EQUAL);
        self.return_if(null, invalid);
        let echoed = self.emit(LOAD, signal, offsets::RESUME_EVIDENCE as u64, WORD_BITS);
        let wrong = self.emit(COMPARE, echoed, identity, NOT_EQUAL);
        self.return_if(wrong, invalid);
        Resume {
            kind: self.emit(LOAD, signal, offsets::RESUME_KIND as u64, DWORD_BITS),
            value: self.emit(LOAD, signal, offsets::RESUME_VALUE as u64, WORD_BITS),
            data: self.emit(LOAD, signal, offsets::RESUME_DATA_BASE as u64, WORD_BITS),
        }
    }

    // Record both physical registers immediately before each call. On
    // frameless targets the FP value is inherited unchanged from the caller.
    fn deep(&mut self, id: usize) -> u64 {
        let data = self.data();
        let sp = self.emit(STACK_POINTER, 0, 0, 0);
        self.store(data, (id - ENTRY) * FRAME_WORDS, sp);
        let fp = self.emit(READ_FRAME_POINTER, 0, 0, 0);
        self.store(data, (id - ENTRY) * FRAME_WORDS + 1, fp);
        let failure = self.constant(FAILURE);
        if id == LEAF {
            let resume = self.park(INNER, OP_YIELD, ARGUMENT, FAILURE);
            let sum = self.emit(ADD, ARGUMENT, resume.value, WORD_BITS);
            return self.emit(SELECT, resume.kind, failure, sum);
        }
        let secret = if id == ENTRY {
            ENTRY_SECRET
        } else {
            MID_SECRET
        };
        let live = self.emit(LOAD, data, (secret * WORD) as u64, WORD_BITS);
        let next = self.add(ARGUMENT, 1);
        self.emit(CALL_ARGUMENT, CONTEXT, 0, 0);
        self.emit(CALL_ARGUMENT, next, 0, 0);
        let answer = self.emit(CALL, (id + 1) as u64, ARITY, 0);
        let failed = self.emit(COMPARE, answer, failure, EQUAL);
        let sum = self.emit(ADD, live, answer, WORD_BITS);
        if id == MID {
            return self.emit(SELECT, failed, failure, sum);
        }
        let branch = self.emit(BRANCH_ZERO, failed, 0, 0);
        let zero = self.constant(0);
        let status = self.finish(exit::FAILED, zero);
        self.emit(EARLY_RETURN, status, 0, branch);
        self.finish(exit::COMPLETE, sum)
    }

    fn nested(&mut self) -> u64 {
        let failed = self.constant(exit::FAILED);
        let inner = self.park(INNER, OP_ASK, ARGUMENT, exit::ABI_VIOLATION);
        self.return_if(inner.kind, failed);
        self.store(inner.data, NESTED_INNER, inner.value);
        let outer = self.park(OUTER, OP_ASK, ARGUMENT, exit::ABI_VIOLATION);
        self.return_if(outer.kind, failed);
        self.store(outer.data, NESTED_OUTER, outer.value);
        let scale = self.constant(NESTED_SCALE);
        let hi = self.emit(MUL, inner.value, scale, WORD_BITS);
        let result = self.emit(ADD, hi, outer.value, WORD_BITS);
        self.finish(exit::COMPLETE, result)
    }

    fn stale(&mut self) -> u64 {
        // Intentional negative control. The old base stays allocated and
        // poisoned so an accidental use after relocation is observable.
        let data = self.data();
        let zero = self.constant(0);
        self.park(INNER, OP_YIELD, zero, exit::ABI_VIOLATION);
        let stale = self.emit(LOAD, data, (COUNTER * WORD) as u64, WORD_BITS);
        self.finish(exit::COMPLETE, stale)
    }

    fn on_error(&mut self, resume: &Resume) {
        let error = self.constant(ResumeKind::Error as u64);
        let failed = self.emit(COMPARE, resume.kind, error, EQUAL);
        let branch = self.emit(BRANCH_ZERO, failed, 0, 0);
        self.store(resume.data, EXIT_NOTE, resume.value);
        let status = self.finish(exit::FAILED, resume.value);
        self.emit(EARLY_RETURN, status, 0, branch);
    }

    fn pulse_edge(&mut self, resume: &Resume) {
        self.on_error(resume);
        let cancel = self.constant(ResumeKind::Cancelled as u64);
        let cancelled = self.emit(COMPARE, resume.kind, cancel, EQUAL);
        let branch = self.emit(BRANCH_ZERO, cancelled, 0, 0);
        let note = self.constant(CANCEL_NOTE);
        self.store(resume.data, EXIT_NOTE, note);
        let count = self.emit(LOAD, resume.data, (COUNTER * WORD) as u64, WORD_BITS);
        let status = self.finish(exit::CANCELLED, count);
        self.emit(EARLY_RETURN, status, 0, branch);
        let invalid = self.constant(exit::ABI_VIOLATION);
        self.return_if(resume.kind, invalid);
    }

    fn pulse_read(&mut self) -> u64 {
        const AGGREGATE: u64 = 0;
        const LOCAL: u64 = 1;
        const POINTER: u64 = 2;
        const FIRST: u64 = 0;
        const SECOND: u64 = WORD as u64;
        const THIRD: u64 = SECOND + size_of::<u32>() as u64;
        const FOURTH: u64 = THIRD + size_of::<u32>() as u64;
        const ALIGNMENT: u64 = WORD as u64;
        const AGGREGATE_SIZE: u64 = FOURTH + WORD as u64;
        const HANDLER_ARITY: u64 = 3;
        const READ_INCREMENT: u64 = 100;
        const LOCAL_SCALE: u64 = 1000;

        // Two typed stack places survive both parks. Clock mutates the
        // second by address through the installed direct handler. A third
        // place holds that address, so the suspended stack has a word that
        // points back into itself (as a saved frame pointer would) and the
        // final read goes through it.
        self.emit(STACK_SLOT, AGGREGATE_SIZE, ALIGNMENT, 0);
        self.emit(STACK_SLOT, WORD as u64, ALIGNMENT, 0);
        self.emit(STACK_SLOT, WORD as u64, ALIGNMENT, 0);
        let three = self.constant(3);
        let product = self.emit(MUL, ARGUMENT, three, WORD_BITS);
        let scalar = self.add(product, 1);
        let a = self.add(ARGUMENT, 100);
        let b = self.constant(0x5a5a);
        let c = self.constant((-7i32) as u32 as u64);
        let d = self.emit(FLOAT_CONSTANT, 2.5f64.to_bits(), 0, WORD_BITS);
        self.emit(STACK_STORE_QWORD, a, AGGREGATE, FIRST);
        self.emit(STACK_STORE_DWORD, b, AGGREGATE, SECOND);
        self.emit(STACK_STORE_DWORD, c, AGGREGATE, THIRD);
        self.emit(FLOAT_STACK_STORE64, d, AGGREGATE, FOURTH);
        let five = self.constant(5);
        self.emit(STACK_STORE_QWORD, five, LOCAL, 0);
        let addr = self.emit(STACK_ADDRESS, LOCAL, 0, 0);
        self.emit(STACK_STORE_QWORD, addr, POINTER, 0);
        let data = self.data();
        self.counter(data, 1);
        let evidence = self.emit(LOAD, CONTEXT, offsets::CTX_EVIDENCE as u64, WORD_BITS);
        let slots = self.emit(LOAD, evidence, offsets::EV_SLOTS as u64, WORD_BITS);
        let handler = self.emit(LOAD, slots, offsets::SLOT_HANDLER_FN as u64, WORD_BITS);
        let state = self.emit(LOAD, slots, offsets::SLOT_STATE_PTR as u64, WORD_BITS);
        let op = self.constant(u64::from(OP_NOW));
        for arg in [state, op, addr] {
            self.emit(CALL_ARGUMENT, arg, 0, 0);
        }
        let now = self.emit(CALL, handler, HANDLER_ARITY, INDIRECT_CALL);
        let zero = self.constant(0);
        let first = self.park(INNER, OP_YIELD, zero, exit::ABI_VIOLATION);
        self.pulse_edge(&first);
        self.counter(first.data, YIELD_INCREMENT);
        let length = self.constant(READ_LEN);
        let destination = self.constant(INBOX as u64);
        let read = self.park_with_args(NET, OP_READ, [length, destination], exit::ABI_VIOLATION);
        self.pulse_edge(&read);

        // Bound reads to the installed inbox even for an oversized reply.
        let mut bytes = zero;
        for index in 0..CAPACITY {
            let i = self.constant(index as u64);
            let present = self.emit(COMPARE, i, read.value, UNSIGNED_LESS);
            let byte = self.emit(LOAD, read.data, (INBOX + index) as u64, u8::BITS as u64);
            let addend = self.emit(SELECT, present, byte, zero);
            bytes = self.emit(ADD, bytes, addend, WORD_BITS);
        }
        self.counter(read.data, READ_INCREMENT);
        let a = self.emit(STACK_LOAD, AGGREGATE, FIRST, WORD_BITS);
        let b = self.emit(STACK_LOAD, AGGREGATE, SECOND, DWORD_BITS);
        let b = self.emit(SIGN_EXTEND, b, DWORD_BITS, WORD_BITS);
        let c = self.emit(STACK_LOAD, AGGREGATE, THIRD, DWORD_BITS);
        let c = self.emit(SIGN_EXTEND, c, DWORD_BITS, WORD_BITS);
        let d = self.emit(FLOAT_STACK_LOAD, AGGREGATE, FOURTH, WORD_BITS);
        let two = self.emit(FLOAT_CONSTANT, 2.0f64.to_bits(), 0, WORD_BITS);
        let d = self.emit(FLOAT_MUL, d, two, WORD_BITS);
        // This aggregate's product is finite and in range, so both hosts
        // can use the common signed conversion operation.
        let d = self.emit(FLOAT_TO_SIGNED_SAT, d, WORD_BITS, WORD_BITS);
        let pointer = self.emit(STACK_LOAD, POINTER, 0, WORD_BITS);
        let local = self.emit(LOAD, pointer, 0, WORD_BITS);
        let scale = self.constant(LOCAL_SCALE);
        let place = self.emit(MUL, local, scale, WORD_BITS);
        let mut result = scalar;
        for part in [a, b, c, d, bytes, now, place] {
            result = self.emit(ADD, result, part, WORD_BITS);
        }
        self.finish(exit::COMPLETE, result)
    }

    fn cleanup(&mut self) -> u64 {
        let data = self.data();
        self.counter(data, 1);
        let zero = self.constant(0);
        let first = self.park(INNER, OP_YIELD, zero, exit::ABI_VIOLATION);
        self.on_error(&first);
        let ok = self.emit(COMPARE, first.kind, zero, EQUAL);
        let branch = self.emit(BRANCH_ZERO, ok, 0, 0);
        let counter = self.counter(first.data, YIELD_INCREMENT);
        let status = self.finish(exit::COMPLETE, counter);
        self.emit(EARLY_RETURN, status, 0, branch);
        let cancel = self.constant(ResumeKind::Cancelled as u64);
        let invalid = self.constant(exit::ABI_VIOLATION);
        let unknown = self.emit(COMPARE, first.kind, cancel, NOT_EQUAL);
        self.return_if(unknown, invalid);
        let note = self.constant(CANCEL_NOTE);
        self.store(first.data, EXIT_NOTE, note);
        let second = self.park(INNER, OP_YIELD, zero, exit::ABI_VIOLATION);
        self.on_error(&second);
        let twice = self.emit(COMPARE, second.kind, cancel, EQUAL);
        let branch = self.emit(BRANCH_ZERO, twice, 0, 0);
        let note = self.constant(CANCEL_TWICE_NOTE);
        self.store(second.data, EXIT_NOTE, note);
        let counter = self.emit(LOAD, second.data, (COUNTER * WORD) as u64, WORD_BITS);
        let status = self.finish(exit::CANCELLED, counter);
        self.emit(EARLY_RETURN, status, 0, branch);
        self.return_if(second.kind, invalid);
        let counter = self.counter(second.data, CLEANUP_DONE);
        self.finish(exit::CANCELLED, counter)
    }
}

pub fn tape(id: usize) -> Vec<u64> {
    let mut body = Tape(Vec::new());
    let result = match id {
        ENTRY..=LEAF => body.deep(id),
        NESTED => body.nested(),
        STALE => body.stale(),
        CLEANUP => body.cleanup(),
        PULSE => body.pulse_read(),
        _ => panic!("unknown prototype {id}"),
    };
    let mut tape = vec![ARITY, result];
    tape.extend(body.0);
    tape
}
