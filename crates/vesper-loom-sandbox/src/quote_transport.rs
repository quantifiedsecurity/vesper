//! Versioned untrusted quotation claims, independent from flat sandbox v1.
//! Input slot ordinals are not scopes, host handles, provenance or approval.
use crate::transport::{DefId, Delimiter, Diagnostic, Span, TokenKind};
use serde::{Deserialize, Serialize};

pub const PROTOCOL_VERSION: u32 = 1;
pub const WIT_PACKAGE: &str = "vesper:forge-quote@0.1.0";
pub const QUOTATION_INTERFACE: &str = "vesper:forge-quote/quotation@0.1.0";
pub const WIT_SOURCE: &str = include_str!("../wit/forge-quote/quotation.wit");

/// Longest accepted macro entry-point name, in bytes.
#[cfg(test)]
const MAX_ENTRY_BYTES: usize = 256;
/// Most arguments one invocation may carry.
#[cfg(test)]
const MAX_ARGUMENTS: usize = 64;
/// Item tags of the flat arrays handed to the Vesper accounting.
#[cfg(vesper_port)]
const ITEM_GENERATED: u64 = 0;
#[cfg(vesper_port)]
const ITEM_INPUT_SLOT: u64 = 1;
/// Verdicts of a packed generated token's text, as the Vesper accounting reads them.
#[cfg(vesper_port)]
const PACKED_NOT_UTF8: u8 = 0;
#[cfg(vesper_port)]
const PACKED_TOKEN_VALID: u8 = 1;
#[cfg(vesper_port)]
const PACKED_UTF8_ONLY: u8 = 2;
/// Status codes of the Vesper accounting.
#[cfg(vesper_port)]
const ACCOUNTING_OK: u8 = 0;
#[cfg(vesper_port)]
const ACCOUNTING_BUDGET: u8 = 1;
#[cfg(vesper_port)]
const ACCOUNTING_SLOT: u8 = 2;
#[cfg(vesper_port)]
const ACCOUNTING_SLICE: u8 = 3;
#[cfg(vesper_port)]
const ACCOUNTING_UTF8: u8 = 4;
#[cfg(vesper_port)]
const ACCOUNTING_TOKEN: u8 = 5;
#[cfg(vesper_port)]
const ACCOUNTING_DELIMITERS: u8 = 6;
#[cfg(vesper_port)]
const ACCOUNTING_ITEMS_IN_FAILURE: u8 = 7;
/// Words per packed text slice (offset and length) in the flat arrays handed to Vesper.
#[cfg(vesper_port)]
const PACKED_SLICE_WORDS: usize = 2;
/// Work units charged per byte of token text checked on input or outcome.
const CHECKED_TEXT_WORK_PER_BYTE: usize = 2;
/// Work units charged per byte of packed guest text (bounds, UTF-8, copy).
const PACKED_TEXT_WORK_PER_BYTE: usize = 4;
/// The one multi-character punctuation token (path separator).
#[cfg(test)]
const PATH_SEPARATOR: &str = "::";
/// Last ASCII control byte, which JSON strings must escape.
#[cfg(test)]
const LAST_ASCII_CONTROL: u8 = 0x1f;
/// UTF-16 high (leading) surrogate code units.
#[cfg(test)]
const HIGH_SURROGATES: std::ops::RangeInclusive<u16> = 0xd800..=0xdbff;
/// UTF-16 low (trailing) surrogate code units.
#[cfg(test)]
const LOW_SURROGATES: std::ops::RangeInclusive<u16> = 0xdc00..=0xdfff;
/// Introduces a `\uXXXX` escape inside a string literal.
#[cfg(test)]
const UNICODE_ESCAPE_PREFIX: &[u8] = b"\\u";
/// Hex digits in a `\uXXXX` escape.
#[cfg(test)]
const UNICODE_ESCAPE_DIGITS: usize = 4;
#[cfg(test)]
const HEX_PREFIX: &str = "0x";
#[cfg(test)]
const HEX_RADIX: u64 = 16;
#[cfg(test)]
const DECIMAL_RADIX: u64 = 10;
/// VFQI/schema1 fixed bytes: magic (4), schema version (4), macro kind (1),
/// slot count (4), argument count (4) and the entry's length prefix (4).
#[cfg(test)]
const VFQI_HEADER_BYTES: usize = 21;
/// VFQI/schema1 length prefix of each string.
#[cfg(test)]
const VFQI_STRING_PREFIX_BYTES: usize = 4;
/// VFQI/schema1 fixed bytes per slot: category (1) and token count (4).
#[cfg(test)]
const VFQI_SLOT_BYTES: usize = 5;
/// VFQI/schema1 fixed bytes per token: kind, delimiter, span and the text's
/// length prefix.
#[cfg(test)]
const VFQI_TOKEN_BYTES: usize = 19;
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum MacroKind {
    ProcMacro,
    DeriveMacro,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Category {
    Expr,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct InputToken {
    pub kind: TokenKind,
    pub text: String,
    pub reported_span: Option<Span>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct InputSlot {
    pub category: Category,
    pub tokens: Vec<InputToken>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Invocation {
    pub protocol_version: u32,
    pub kind: MacroKind,
    pub entry: String,
    pub args: Vec<String>,
    pub slots: Vec<InputSlot>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct GeneratedToken {
    pub kind: TokenKind,
    pub text: String,
    pub reported_span: Option<Span>,
    pub claimed_def: Option<DefId>,
}
#[derive(Clone, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub enum Item {
    Generated(GeneratedToken),
    InputSlot(u32),
}
#[derive(Clone, Debug, Default, Eq, PartialEq, Serialize, Deserialize)]
pub struct Outcome {
    pub items: Vec<Item>,
    pub diagnostics: Vec<Diagnostic>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Slice {
    pub offset: u32,
    pub len: u32,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackedGenerated {
    pub kind: TokenKind,
    pub text: Slice,
    pub reported_span: Option<Span>,
    pub claimed_def: Option<DefId>,
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PackedItem {
    Generated(PackedGenerated),
    InputSlot(u32),
}
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PackedDiagnostic {
    pub severity: crate::transport::Severity,
    pub message: Slice,
    pub reported_span: Option<Span>,
}
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct PackedResult {
    pub items: Vec<PackedItem>,
    pub diagnostics: Vec<PackedDiagnostic>,
    pub text: Vec<u8>,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq, Serialize, Deserialize)]
pub struct Limits {
    pub max_slots: usize,
    pub max_input_tokens: usize,
    pub max_input_text_bytes: usize,
    pub max_output_items: usize,
    pub max_slot_occurrences: usize,
    pub max_copied_output_text_bytes: usize,
    pub max_diagnostics: usize,
    pub max_diagnostic_text_bytes: usize,
    pub max_expanded_tokens: usize,
    pub max_expanded_text_bytes: usize,
    pub max_expanded_scopes: usize,
    pub max_depth: usize,
    pub max_record_bytes: usize,
    pub max_invocation_bytes: usize,
    pub max_work: usize,
}
impl Default for Limits {
    fn default() -> Self {
        Self {
            max_slots: 64,
            max_input_tokens: 65536,
            max_input_text_bytes: 1 << 20,
            max_output_items: 65536,
            max_slot_occurrences: 4096,
            max_copied_output_text_bytes: 1 << 20,
            max_diagnostics: 256,
            max_diagnostic_text_bytes: 64 << 10,
            max_expanded_tokens: 65536,
            max_expanded_text_bytes: 1 << 20,
            max_expanded_scopes: 262144,
            max_depth: 128,
            max_record_bytes: 8 << 20,
            max_invocation_bytes: 4 << 20,
            max_work: 16 << 20,
        }
    }
}
impl Limits {
    pub const HARD: Self = Self {
        max_slots: 256,
        max_input_tokens: 262144,
        max_input_text_bytes: 8 << 20,
        max_output_items: 262144,
        max_slot_occurrences: 16384,
        max_copied_output_text_bytes: 8 << 20,
        max_diagnostics: 4096,
        max_diagnostic_text_bytes: 1 << 20,
        max_expanded_tokens: 262144,
        max_expanded_text_bytes: 8 << 20,
        max_expanded_scopes: 1 << 20,
        max_depth: 128,
        max_record_bytes: 32 << 20,
        max_invocation_bytes: 32 << 20,
        max_work: 128 << 20,
    };
    pub fn validate(self) -> Result<(), Error> {
        #[cfg(vesper_port)]
        {
            let a = self.fields().map(|v| v as u64);
            let b = Self::HARD.fields().map(|v| v as u64);
            if !crate::binding::quote_validate_limits(&a, &b) {
                return Err(Error::InvalidLimits);
            }
            Ok(())
        }
    }
    #[cfg(test)]
    fn validate_ref(self) -> Result<(), Error> {
        let a = self.fields();
        let b = Self::HARD.fields();
        if a.into_iter().zip(b).any(|(a, b)| a > b) {
            return Err(Error::InvalidLimits);
        }
        Ok(())
    }
    fn fields(self) -> [usize; 15] {
        [
            self.max_slots,
            self.max_input_tokens,
            self.max_input_text_bytes,
            self.max_output_items,
            self.max_slot_occurrences,
            self.max_copied_output_text_bytes,
            self.max_diagnostics,
            self.max_diagnostic_text_bytes,
            self.max_expanded_tokens,
            self.max_expanded_text_bytes,
            self.max_expanded_scopes,
            self.max_depth,
            self.max_record_bytes,
            self.max_invocation_bytes,
            self.max_work,
        ]
    }
    pub fn check_invocation(self, inv: &Invocation) -> Result<(), Error> {
        self.validate()?;
        if inv.protocol_version != PROTOCOL_VERSION {
            return Err(Error::Protocol);
        }
        #[cfg(vesper_port)]
        {
            let entry_ok = crate::binding::quote_check_entry(&inv.entry);
            if !entry_ok {
                return Err(Error::Entry);
            }
            let limits = self.fields().map(|v| v as u64);
            let arg_lens: Vec<u64> = inv.args.iter().map(|a| a.len() as u64).collect();
            let slot_token_counts: Vec<u64> =
                inv.slots.iter().map(|s| s.tokens.len() as u64).collect();
            let tokens = || inv.slots.iter().flat_map(|s| s.tokens.iter());
            let token_kinds: Vec<u64> = tokens()
                .map(|t| crate::transport::token_kind_code(t.kind))
                .collect();
            let token_lens: Vec<u64> = tokens().map(|t| t.text.len() as u64).collect();
            // The Vesper pass charges the same work before it reads a verdict,
            // so text past the work budget is never lexed here.
            let mut spent = inv.entry.len();
            for arg in &inv.args {
                spent = spent.saturating_add(arg.len().saturating_add(1));
            }
            let mut token_valid = Vec::with_capacity(token_lens.len());
            for slot in &inv.slots {
                spent = spent.saturating_add(1);
                for t in &slot.tokens {
                    spent = spent.saturating_add(
                        t.text
                            .len()
                            .saturating_mul(CHECKED_TEXT_WORK_PER_BYTE)
                            .saturating_add(1),
                    );
                    token_valid.push(u8::from(
                        spent <= self.max_work && valid_token(t.kind, &t.text),
                    ));
                }
            }
            let (code, value) = crate::binding::quote_check_invocation(
                &limits,
                inv.entry.len() as u64,
                &arg_lens,
                &slot_token_counts,
                &token_kinds,
                &token_lens,
                &token_valid,
            );
            accounting_result(code, value)
        }
    }
    #[cfg(test)]
    fn check_invocation_ref(self, inv: &Invocation) -> Result<(), Error> {
        self.validate_ref()?;
        if inv.protocol_version != PROTOCOL_VERSION {
            return Err(Error::Protocol);
        }
        if !check_entry_ref(&inv.entry) {
            return Err(Error::Entry);
        }
        bound(inv.slots.len(), self.max_slots, Resource::Slots)?;
        bound(inv.args.len(), MAX_ARGUMENTS, Resource::Arguments)?;
        let mut work = Budget::new(self.max_work);
        work.charge(inv.entry.len())?;
        let mut text = inv.entry.len();
        for arg in &inv.args {
            text = add(text, arg.len(), Resource::Text)?;
            bound(text, self.max_input_text_bytes, Resource::Text)?;
            work.charge(arg.len() + 1)?;
        }
        let mut tokens = 0;
        for slot in &inv.slots {
            work.charge(1)?;
            tokens = add(tokens, slot.tokens.len(), Resource::Tokens)?;
            bound(tokens, self.max_input_tokens, Resource::Tokens)?;
            let mut stack = Vec::new();
            for token in &slot.tokens {
                text = add(text, token.text.len(), Resource::Text)?;
                bound(text, self.max_input_text_bytes, Resource::Text)?;
                work.charge(
                    token
                        .text
                        .len()
                        .checked_mul(CHECKED_TEXT_WORK_PER_BYTE)
                        .and_then(|n| n.checked_add(1))
                        .ok_or(Error::Budget(Resource::Work))?,
                )?;
                if !valid_token(token.kind, &token.text) {
                    return Err(Error::Token);
                }
                delimiters(token.kind, &mut stack, self.max_depth)?;
            }
            if !stack.is_empty() {
                return Err(Error::Delimiters);
            }
        }
        bound(text, self.max_input_text_bytes, Resource::Text)?;
        let encoded = invocation_size_ref(inv)?;
        bound(encoded, self.max_invocation_bytes, Resource::Invocation)?;
        work.charge(encoded)
    }
    pub fn check_outcome(self, out: &Outcome, slots: usize, failed: bool) -> Result<(), Error> {
        self.validate()?;
        #[cfg(vesper_port)]
        {
            let limits = self.fields().map(|v| v as u64);
            let mut item_tags = Vec::with_capacity(out.items.len());
            let mut item_values = Vec::with_capacity(out.items.len());
            let mut item_valid = Vec::with_capacity(out.items.len());
            // As for invocations, lex only text the work budget covers.
            let mut spent = 0usize;
            for item in &out.items {
                spent = spent.saturating_add(1);
                match item {
                    Item::Generated(t) => {
                        item_tags.push(ITEM_GENERATED);
                        item_values.push(t.text.len() as u64);
                        spent = spent.saturating_add(
                            t.text.len().saturating_mul(CHECKED_TEXT_WORK_PER_BYTE),
                        );
                        item_valid.push(u8::from(
                            spent <= self.max_work && valid_token(t.kind, &t.text),
                        ));
                    }
                    Item::InputSlot(i) => {
                        item_tags.push(ITEM_INPUT_SLOT);
                        item_values.push(u64::from(*i));
                        item_valid.push(0);
                    }
                }
            }
            let diag_lens: Vec<u64> = out
                .diagnostics
                .iter()
                .map(|d| d.message.len() as u64)
                .collect();
            let (code, value) = crate::binding::quote_check_outcome(
                &limits,
                slots as u64,
                failed,
                &item_tags,
                &item_values,
                &item_valid,
                &diag_lens,
            );
            accounting_result(code, value)
        }
    }
    #[cfg(test)]
    fn check_outcome_ref(self, out: &Outcome, slots: usize, failed: bool) -> Result<(), Error> {
        self.validate_ref()?;
        bound(slots, self.max_slots, Resource::Slots)?;
        bound(out.items.len(), self.max_output_items, Resource::Items)?;
        bound(
            out.diagnostics.len(),
            self.max_diagnostics,
            Resource::Diagnostics,
        )?;
        if failed && !out.items.is_empty() {
            return Err(Error::ItemsInFailure);
        }
        let (mut text, mut refs) = (0, 0);
        let mut work = Budget::new(self.max_work);
        for item in &out.items {
            work.charge(1)?;
            match item {
                Item::Generated(t) => {
                    text = add(text, t.text.len(), Resource::Text)?;
                    bound(text, self.max_copied_output_text_bytes, Resource::Text)?;
                    work.charge(
                        t.text
                            .len()
                            .checked_mul(CHECKED_TEXT_WORK_PER_BYTE)
                            .ok_or(Error::Budget(Resource::Work))?,
                    )?;
                    if !valid_token(t.kind, &t.text) {
                        return Err(Error::Token);
                    }
                }
                Item::InputSlot(i) => {
                    if *i as usize >= slots {
                        return Err(Error::Slot);
                    }
                    refs = add(refs, 1, Resource::References)?;
                    bound(refs, self.max_slot_occurrences, Resource::References)?;
                }
            }
        }
        let mut text = 0;
        for d in &out.diagnostics {
            text = add(text, d.message.len(), Resource::DiagnosticText)?;
            bound(
                text,
                self.max_diagnostic_text_bytes,
                Resource::DiagnosticText,
            )?;
            work.charge(d.message.len() + 1)?;
        }
        Ok(())
    }
    /// All referenced slices, their UTF8/kind and aggregate aliased copy costs
    /// are checked in a first pass before any per-item strings are allocated.
    pub fn unpack(
        self,
        packed: &PackedResult,
        slots: usize,
        failed: bool,
    ) -> Result<Outcome, Error> {
        self.validate()?;
        #[cfg(vesper_port)]
        {
            let limits = self.fields().map(|v| v as u64);
            let mut item_tags = Vec::with_capacity(packed.items.len());
            let mut item_values = Vec::with_capacity(packed.items.len() * PACKED_SLICE_WORDS);
            let mut item_valid = Vec::with_capacity(packed.items.len());
            // The Vesper pass charges the same work before it reads a verdict,
            // so text past the work budget is never scanned here: aliased
            // slices cannot make this pass cost more than `max_work`.
            let mut spent = 0usize;
            for item in &packed.items {
                spent = spent.saturating_add(1);
                match item {
                    PackedItem::Generated(t) => {
                        item_tags.push(ITEM_GENERATED);
                        item_values.push(u64::from(t.text.offset));
                        item_values.push(u64::from(t.text.len));
                        spent = spent.saturating_add(
                            (t.text.len as usize).saturating_mul(PACKED_TEXT_WORK_PER_BYTE),
                        );
                        item_valid.push(match slice_bytes(&packed.text, t.text) {
                            Ok(bytes) if spent <= self.max_work => match std::str::from_utf8(bytes)
                            {
                                Ok(s) if valid_token(t.kind, s) => PACKED_TOKEN_VALID,
                                Ok(_) => PACKED_UTF8_ONLY,
                                Err(_) => PACKED_NOT_UTF8,
                            },
                            _ => PACKED_NOT_UTF8,
                        });
                    }
                    PackedItem::InputSlot(i) => {
                        item_tags.push(ITEM_INPUT_SLOT);
                        item_values.push(u64::from(*i));
                        item_values.push(0);
                        item_valid.push(PACKED_NOT_UTF8);
                    }
                }
            }
            let mut diag_slices = Vec::with_capacity(packed.diagnostics.len() * PACKED_SLICE_WORDS);
            let mut diag_utf8 = Vec::with_capacity(packed.diagnostics.len());
            for d in &packed.diagnostics {
                diag_slices.push(u64::from(d.message.offset));
                diag_slices.push(u64::from(d.message.len));
                spent = spent.saturating_add(1).saturating_add(
                    (d.message.len as usize).saturating_mul(PACKED_TEXT_WORK_PER_BYTE),
                );
                diag_utf8.push(u8::from(
                    spent <= self.max_work
                        && slice_bytes(&packed.text, d.message)
                            .is_ok_and(|bytes| std::str::from_utf8(bytes).is_ok()),
                ));
            }
            let (code, value) = crate::binding::quote_check_packed(
                &limits,
                slots as u64,
                failed,
                packed.text.len() as u64,
                &item_tags,
                &item_values,
                &item_valid,
                &diag_slices,
                &diag_utf8,
            );
            accounting_result(code, value)?;
        }
        let mut out = Outcome::default();
        out.items
            .try_reserve_exact(packed.items.len())
            .map_err(|_| Error::Allocation)?;
        out.diagnostics
            .try_reserve_exact(packed.diagnostics.len())
            .map_err(|_| Error::Allocation)?;
        for item in &packed.items {
            out.items.push(match item {
                PackedItem::Generated(t) => Item::Generated(GeneratedToken {
                    kind: t.kind,
                    text: copy(borrow_slice(&packed.text, t.text)?)?,
                    reported_span: t.reported_span,
                    claimed_def: t.claimed_def,
                }),
                PackedItem::InputSlot(i) => Item::InputSlot(*i),
            });
        }
        for d in &packed.diagnostics {
            out.diagnostics.push(Diagnostic {
                severity: d.severity,
                message: copy(borrow_slice(&packed.text, d.message)?)?,
                span: d.reported_span,
            });
        }
        Ok(out)
    }
    /// All referenced slices, their UTF8/kind and aggregate aliased copy costs
    /// are checked in a first pass before any per-item strings are allocated.
    #[cfg(test)]
    fn unpack_ref(
        self,
        packed: &PackedResult,
        slots: usize,
        failed: bool,
    ) -> Result<Outcome, Error> {
        self.validate_ref()?;
        bound(slots, self.max_slots, Resource::Slots)?;
        bound(packed.items.len(), self.max_output_items, Resource::Items)?;
        bound(
            packed.diagnostics.len(),
            self.max_diagnostics,
            Resource::Diagnostics,
        )?;
        let table_cap = add(
            self.max_copied_output_text_bytes,
            self.max_diagnostic_text_bytes,
            Resource::Text,
        )?;
        bound(packed.text.len(), table_cap, Resource::Text)?;
        if failed && !packed.items.is_empty() {
            return Err(Error::ItemsInFailure);
        }
        let (mut copied, mut refs, mut diagtext) = (0, 0, 0);
        let mut work = Budget::new(self.max_work);
        for item in &packed.items {
            work.charge(1)?;
            match item {
                PackedItem::Generated(t) => {
                    let bytes = slice_bytes(&packed.text, t.text)?;
                    copied = add(copied, bytes.len(), Resource::Text)?;
                    bound(copied, self.max_copied_output_text_bytes, Resource::Text)?;
                    work.charge(
                        bytes
                            .len()
                            .checked_mul(PACKED_TEXT_WORK_PER_BYTE)
                            .ok_or(Error::Budget(Resource::Work))?,
                    )?;
                    let s = std::str::from_utf8(bytes).map_err(|_| Error::Utf8)?;
                    if !valid_token(t.kind, s) {
                        return Err(Error::Token);
                    }
                }
                PackedItem::InputSlot(i) => {
                    if *i as usize >= slots {
                        return Err(Error::Slot);
                    }
                    refs = add(refs, 1, Resource::References)?;
                    bound(refs, self.max_slot_occurrences, Resource::References)?;
                }
            }
        }
        for d in &packed.diagnostics {
            let bytes = slice_bytes(&packed.text, d.message)?;
            diagtext = add(diagtext, bytes.len(), Resource::DiagnosticText)?;
            bound(
                diagtext,
                self.max_diagnostic_text_bytes,
                Resource::DiagnosticText,
            )?;
            work.charge(
                bytes
                    .len()
                    .checked_mul(PACKED_TEXT_WORK_PER_BYTE)
                    .and_then(|n| n.checked_add(1))
                    .ok_or(Error::Budget(Resource::Work))?,
            )?;
            std::str::from_utf8(bytes).map_err(|_| Error::Utf8)?;
        }
        let mut out = Outcome::default();
        out.items
            .try_reserve_exact(packed.items.len())
            .map_err(|_| Error::Allocation)?;
        out.diagnostics
            .try_reserve_exact(packed.diagnostics.len())
            .map_err(|_| Error::Allocation)?;
        for item in &packed.items {
            out.items.push(match item {
                PackedItem::Generated(t) => Item::Generated(GeneratedToken {
                    kind: t.kind,
                    text: copy(borrow_slice(&packed.text, t.text)?)?,
                    reported_span: t.reported_span,
                    claimed_def: t.claimed_def,
                }),
                PackedItem::InputSlot(i) => Item::InputSlot(*i),
            });
        }
        for d in &packed.diagnostics {
            out.diagnostics.push(Diagnostic {
                severity: d.severity,
                message: copy(borrow_slice(&packed.text, d.message)?)?,
                span: d.reported_span,
            });
        }
        Ok(out)
    }
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Resource {
    Slots,
    Arguments,
    Tokens,
    Scopes,
    Text,
    Items,
    References,
    Diagnostics,
    DiagnosticText,
    Depth,
    Record,
    Invocation,
    Work,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Error {
    InvalidLimits,
    Budget(Resource),
    Protocol,
    Entry,
    Slot,
    Slice,
    Utf8,
    Token,
    Delimiters,
    ItemsInFailure,
    Allocation,
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "quotation transport {self:?}")
    }
}
impl std::error::Error for Error {}
/// Resources in the order of the Vesper accounting's resource codes.
#[cfg(vesper_port)]
const RESOURCES: [Resource; 13] = [
    Resource::Slots,
    Resource::Arguments,
    Resource::Tokens,
    Resource::Scopes,
    Resource::Text,
    Resource::Items,
    Resource::References,
    Resource::Diagnostics,
    Resource::DiagnosticText,
    Resource::Depth,
    Resource::Record,
    Resource::Invocation,
    Resource::Work,
];
/// Maps a Vesper accounting status and value to the transport error.
#[cfg(vesper_port)]
fn accounting_result(code: u8, value: u64) -> Result<(), Error> {
    match code {
        ACCOUNTING_OK => Ok(()),
        ACCOUNTING_BUDGET => Err(Error::Budget(RESOURCES[value as usize])),
        ACCOUNTING_SLOT => Err(Error::Slot),
        ACCOUNTING_SLICE => Err(Error::Slice),
        ACCOUNTING_UTF8 => Err(Error::Utf8),
        ACCOUNTING_TOKEN => Err(Error::Token),
        ACCOUNTING_DELIMITERS => Err(Error::Delimiters),
        ACCOUNTING_ITEMS_IN_FAILURE => Err(Error::ItemsInFailure),
        other => panic!("unexpected quotation accounting code {other}"),
    }
}
pub(crate) fn bound(n: usize, cap: usize, r: Resource) -> Result<(), Error> {
    if n > cap {
        Err(Error::Budget(r))
    } else {
        Ok(())
    }
}
pub(crate) fn add(a: usize, b: usize, r: Resource) -> Result<usize, Error> {
    a.checked_add(b).ok_or(Error::Budget(r))
}
pub(crate) fn copy(s: &str) -> Result<String, Error> {
    let mut out = String::new();
    out.try_reserve_exact(s.len())
        .map_err(|_| Error::Allocation)?;
    out.push_str(s);
    Ok(out)
}
#[cfg(test)]
pub(crate) struct Budget(usize);
#[cfg(test)]
impl Budget {
    pub(crate) fn new(n: usize) -> Self {
        Self(n)
    }
    pub(crate) fn charge(&mut self, n: usize) -> Result<(), Error> {
        self.0 = self.0.checked_sub(n).ok_or(Error::Budget(Resource::Work))?;
        Ok(())
    }
}
fn slice_bytes(text: &[u8], s: Slice) -> Result<&[u8], Error> {
    let start = s.offset as usize;
    let end = start.checked_add(s.len as usize).ok_or(Error::Slice)?;
    text.get(start..end).ok_or(Error::Slice)
}
fn borrow_slice(text: &[u8], s: Slice) -> Result<&str, Error> {
    std::str::from_utf8(slice_bytes(text, s)?).map_err(|_| Error::Utf8)
}
#[cfg(test)]
fn delimiters(kind: TokenKind, stack: &mut Vec<Delimiter>, depth: usize) -> Result<(), Error> {
    match kind {
        TokenKind::Open(d) => {
            bound(stack.len() + 1, depth, Resource::Depth)?;
            stack.try_reserve(1).map_err(|_| Error::Allocation)?;
            stack.push(d);
        }
        TokenKind::Close(d) if stack.pop() != Some(d) => return Err(Error::Delimiters),
        _ => {}
    }
    Ok(())
}
/// Lexical coherence only; category/template parsing is the Forge host's job.
pub fn valid_token(kind: TokenKind, text: &str) -> bool {
    match kind {
        TokenKind::Ident => {
            let mut c = text.chars();
            c.next()
                .is_some_and(|c| c.is_alphabetic() || c == '_' || c == '@')
                && c.all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '/'))
        }
        TokenKind::IntLiteral => {
            #[cfg(vesper_port)]
            {
                crate::binding::quote_valid_int(text)
            }
        }
        TokenKind::Punct => {
            #[cfg(vesper_port)]
            {
                crate::binding::quote_valid_punct(text)
            }
        }
        TokenKind::Open(d) => {
            text == match d {
                Delimiter::Paren => "(",
                Delimiter::Bracket => "[",
                Delimiter::Brace => "{",
            }
        }
        TokenKind::Close(d) => {
            text == match d {
                Delimiter::Paren => ")",
                Delimiter::Bracket => "]",
                Delimiter::Brace => "}",
            }
        }
        TokenKind::StringLiteral => {
            #[cfg(vesper_port)]
            {
                crate::binding::quote_valid_string(text)
            }
        }
    }
}
#[cfg(test)]
fn valid_punct(text: &str) -> bool {
    text == PATH_SEPARATOR
        || (text.len() == 1
            && text.as_bytes()[0].is_ascii_punctuation()
            && !matches!(
                text.as_bytes()[0],
                b'(' | b')' | b'[' | b']' | b'{' | b'}' | b'"' | b'@' | b'_'
            ))
}
#[cfg(test)]
fn valid_string(s: &str) -> bool {
    let b = s.as_bytes();
    if b.first() != Some(&b'"') || b.last() != Some(&b'"') || b.len() < 2 {
        return false;
    }
    let mut i = 1;
    while i < b.len() - 1 {
        match b[i] {
            0..=LAST_ASCII_CONTROL | b'"' => return false,
            b'\\' => {
                i += 1;
                if i >= b.len() - 1 {
                    return false;
                }
                match b[i] {
                    b'"' | b'\\' | b'/' | b'b' | b'f' | b'n' | b'r' | b't' => {}
                    b'u' => {
                        let Some(unit) = hex4(b, i + 1) else {
                            return false;
                        };
                        i += UNICODE_ESCAPE_DIGITS;
                        if HIGH_SURROGATES.contains(&unit) {
                            if b.get(i + 1..i + 1 + UNICODE_ESCAPE_PREFIX.len())
                                != Some(UNICODE_ESCAPE_PREFIX)
                            {
                                return false;
                            }
                            let Some(low) = hex4(b, i + 1 + UNICODE_ESCAPE_PREFIX.len()) else {
                                return false;
                            };
                            if !LOW_SURROGATES.contains(&low) {
                                return false;
                            }
                            i += UNICODE_ESCAPE_PREFIX.len() + UNICODE_ESCAPE_DIGITS;
                        } else if LOW_SURROGATES.contains(&unit) {
                            return false;
                        }
                    }
                    _ => return false,
                }
            }
            _ => {}
        }
        i += 1;
    }
    i == b.len() - 1
}
#[cfg(test)]
fn hex4(b: &[u8], at: usize) -> Option<u16> {
    let digits = b.get(at..at.checked_add(UNICODE_ESCAPE_DIGITS)?)?;
    let mut n = 0u16;
    for digit in digits {
        n = n.checked_mul(HEX_RADIX as u16)?.checked_add(match digit {
            b'0'..=b'9' => (*digit - b'0') as u16,
            b'a'..=b'f' => (*digit - b'a' + 10) as u16,
            b'A'..=b'F' => (*digit - b'A' + 10) as u16,
            _ => return None,
        })?;
    }
    Some(n)
}

#[cfg(test)]
fn valid_int(text: &str) -> bool {
    if !text.as_bytes().first().is_some_and(u8::is_ascii_digit) {
        return false;
    }
    let (text, base) = if let Some(s) = text.strip_prefix(HEX_PREFIX) {
        (s, HEX_RADIX)
    } else {
        (text, DECIMAL_RADIX)
    };
    let mut value = 0u64;
    let mut digits = 0;
    for b in text.bytes() {
        if b == b'_' {
            continue;
        }
        let digit = match b {
            b'0'..=b'9' => (b - b'0') as u64,
            b'a'..=b'f' if base == HEX_RADIX => (b - b'a' + 10) as u64,
            b'A'..=b'F' if base == HEX_RADIX => (b - b'A' + 10) as u64,
            _ => return false,
        };
        if digit >= base {
            return false;
        }
        let Some(n) = value.checked_mul(base).and_then(|n| n.checked_add(digit)) else {
            return false;
        };
        value = n;
        digits += 1;
    }
    digits > 0
}

/// Exact VFQI/schema1 canonical invocation length used by the raw runner.
/// Structural count/text validation is performed by check_invocation first.
pub fn invocation_size(inv: &Invocation) -> Result<usize, Error> {
    #[cfg(vesper_port)]
    {
        let arg_lens: Vec<u64> = inv.args.iter().map(|a| a.len() as u64).collect();
        let token_text_lens: Vec<u64> = inv
            .slots
            .iter()
            .flat_map(|s| s.tokens.iter().map(|t| t.text.len() as u64))
            .collect();
        let (ok, total) = crate::binding::quote_invocation_size(
            inv.entry.len() as u64,
            &arg_lens,
            inv.slots.len() as u64,
            &token_text_lens,
        );
        if !ok {
            return Err(Error::Budget(Resource::Invocation));
        }
        usize::try_from(total).map_err(|_| Error::Budget(Resource::Invocation))
    }
}

#[cfg(test)]
fn invocation_size_ref(inv: &Invocation) -> Result<usize, Error> {
    let mut n = add(VFQI_HEADER_BYTES, inv.entry.len(), Resource::Invocation)?;
    for arg in &inv.args {
        n = add(
            n,
            add(VFQI_STRING_PREFIX_BYTES, arg.len(), Resource::Invocation)?,
            Resource::Invocation,
        )?;
    }
    for slot in &inv.slots {
        n = add(n, VFQI_SLOT_BYTES, Resource::Invocation)?;
        for token in &slot.tokens {
            n = add(
                n,
                add(VFQI_TOKEN_BYTES, token.text.len(), Resource::Invocation)?,
                Resource::Invocation,
            )?;
        }
    }
    Ok(n)
}

#[cfg(test)]
fn check_entry_ref(entry: &str) -> bool {
    !entry.is_empty() && entry.len() <= MAX_ENTRY_BYTES && !entry.chars().any(char::is_control)
}

#[cfg(all(test, vesper_port))]
mod port_differential {
    use super::*;
    use std::hint::black_box;
    use std::time::Instant;

    #[test]
    fn quote_valid_token_matches_rust_reference() {
        let ints = [
            "",
            "0",
            "42",
            "1_000_000",
            "0xdead_BEEF",
            "0x",
            "0x_",
            "0xg",
            "_1",
            "18446744073709551615",
            "18446744073709551616",
            "0xffffffffffffffff",
            "0x10000000000000000",
            "12a",
        ];
        for &s in &ints {
            assert_eq!(
                crate::binding::quote_valid_int(s),
                valid_int(s),
                "int {s:?}"
            );
        }

        let strings = [
            "",
            "\"",
            "\"\"",
            "\"hello\"",
            "\"a\\nb\\tc\\\"\\\\\\/\\r\\f\\b\"",
            "\"unterminated\\",
            "\"bad\\x\"",
            "\"ctrl\n\"",
            "\"\\u0041\"",
            "\"\\u00\"",
            "\"\\uD83D\\uDE00\"",
            "\"\\uD83D\"",
            "\"\\uD83Dx\"",
            "\"\\uDE00\"",
            "\"\\uD83D\\u0041\"",
        ];
        for &s in &strings {
            assert_eq!(
                crate::binding::quote_valid_string(s),
                valid_string(s),
                "string {s:?}"
            );
        }

        let puncts = [
            "", "::", ":::", "+", "-", "*", "(", ")", "[", "]", "{", "}", "\"", "@", "_", "!", "~",
            "a",
        ];
        for &s in &puncts {
            assert_eq!(
                crate::binding::quote_valid_punct(s),
                valid_punct(s),
                "punct {s:?}"
            );
        }
    }

    #[test]
    #[ignore]
    fn abba_quote_valid_token() {
        const ROUNDS: usize = 40;
        const ITERS: usize = 2_000;
        let ints = ["42", "1_000_000", "0xdead_BEEF", "18446744073709551615"];
        let strings = ["\"hello\"", "\"\\uD83D\\uDE00\"", "\"a\\nb\\tc\""];
        let mut ratios = Vec::with_capacity(ROUNDS * 2);
        for _ in 0..ROUNDS {
            let t0 = Instant::now();
            for _ in 0..ITERS {
                for &s in &ints {
                    black_box(crate::binding::quote_valid_int(black_box(s)));
                }
                for &s in &strings {
                    black_box(crate::binding::quote_valid_string(black_box(s)));
                }
            }
            let a1 = t0.elapsed().as_nanos().max(1) as f64;
            let t1 = Instant::now();
            for _ in 0..ITERS {
                for &s in &ints {
                    black_box(valid_int(black_box(s)));
                }
                for &s in &strings {
                    black_box(valid_string(black_box(s)));
                }
            }
            let b1 = t1.elapsed().as_nanos().max(1) as f64;
            ratios.push(a1 / b1);

            let t2 = Instant::now();
            for _ in 0..ITERS {
                for &s in &ints {
                    black_box(valid_int(black_box(s)));
                }
                for &s in &strings {
                    black_box(valid_string(black_box(s)));
                }
            }
            let b2 = t2.elapsed().as_nanos().max(1) as f64;
            let t3 = Instant::now();
            for _ in 0..ITERS {
                for &s in &ints {
                    black_box(crate::binding::quote_valid_int(black_box(s)));
                }
                for &s in &strings {
                    black_box(crate::binding::quote_valid_string(black_box(s)));
                }
            }
            let a2 = t3.elapsed().as_nanos().max(1) as f64;
            ratios.push(a2 / b2);
        }
        ratios.sort_by(f64::total_cmp);
        let n = ratios.len();
        eprintln!(
            "quote_valid_token port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[n / 2],
            ratios[(n * 25) / 1000],
            ratios[(n * 975) / 1000]
        );
    }

    #[test]
    fn quote_limits_and_invocation_size_match_rust_reference() {
        assert_eq!(
            Limits::default().validate(),
            Limits::default().validate_ref()
        );
        assert_eq!(Limits::HARD.validate(), Limits::HARD.validate_ref());
        let bad = Limits {
            max_work: Limits::HARD.max_work + 1,
            ..Limits::default()
        };
        assert_eq!(bad.validate(), bad.validate_ref());

        let inv = Invocation {
            protocol_version: PROTOCOL_VERSION,
            kind: MacroKind::DeriveMacro,
            entry: "derive_wire_hash".into(),
            args: vec!["--strict".into(), "foo".into()],
            slots: vec![
                InputSlot {
                    category: Category::Expr,
                    tokens: vec![
                        InputToken {
                            kind: TokenKind::Ident,
                            text: "alpha".into(),
                            reported_span: None,
                        },
                        InputToken {
                            kind: TokenKind::IntLiteral,
                            text: "42".into(),
                            reported_span: None,
                        },
                    ],
                },
                InputSlot {
                    category: Category::Expr,
                    tokens: vec![],
                },
            ],
        };
        assert_eq!(invocation_size(&inv), invocation_size_ref(&inv));

        let long_ok = "a".repeat(256);
        let long_bad = "a".repeat(257);
        let entries = [
            "",
            "derive_wire_hash",
            "ok_123",
            "bad\nline",
            "bad\x7fdel",
            "bad\u{0085}nel",
            "bad\u{009f}apc",
            "ok\u{00a0}nbsp",
            &long_ok,
            &long_bad,
        ];
        for &e in &entries {
            assert_eq!(
                crate::binding::quote_check_entry(e),
                check_entry_ref(e),
                "entry {e:?}"
            );
        }
    }

    /// Deterministic generator for the differential cases.
    struct Rng(u64);

    impl Rng {
        fn next(&mut self) -> u64 {
            let (state, out) = crate::binding::host_splitmix64_next(self.0);
            self.0 = state;
            out
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
        fn pick<'a, T>(&mut self, items: &'a [T]) -> &'a T {
            &items[self.below(items.len())]
        }
    }

    /// Token kinds with texts that are valid and invalid for each.
    fn sample_token(rng: &mut Rng) -> (TokenKind, String) {
        use crate::transport::Delimiter::{Brace, Bracket, Paren};
        let long = "x".repeat(40);
        let cases: [(TokenKind, &str); 18] = [
            (TokenKind::Ident, "alpha"),
            (TokenKind::Ident, "9bad"),
            (TokenKind::Ident, &long),
            (TokenKind::IntLiteral, "42"),
            (TokenKind::IntLiteral, "0x"),
            (TokenKind::StringLiteral, "\"ok\""),
            (TokenKind::StringLiteral, "\"bad"),
            (TokenKind::Punct, "+"),
            (TokenKind::Punct, "::"),
            (TokenKind::Punct, "ab"),
            (TokenKind::Open(Paren), "("),
            (TokenKind::Open(Bracket), "["),
            (TokenKind::Open(Brace), "{"),
            (TokenKind::Close(Paren), ")"),
            (TokenKind::Close(Bracket), "]"),
            (TokenKind::Close(Brace), "}"),
            (TokenKind::Open(Paren), "x"),
            (TokenKind::Close(Brace), "]"),
        ];
        let (kind, text) = *rng.pick(&cases);
        (kind, text.to_string())
    }

    fn sample_limits(rng: &mut Rng) -> Limits {
        let mut limits = Limits::default();
        let small = [0usize, 1, 2, 3, 5, 8, 21, 64, 200];
        let fields: [&mut usize; 15] = [
            &mut limits.max_slots,
            &mut limits.max_input_tokens,
            &mut limits.max_input_text_bytes,
            &mut limits.max_output_items,
            &mut limits.max_slot_occurrences,
            &mut limits.max_copied_output_text_bytes,
            &mut limits.max_diagnostics,
            &mut limits.max_diagnostic_text_bytes,
            &mut limits.max_expanded_tokens,
            &mut limits.max_expanded_text_bytes,
            &mut limits.max_expanded_scopes,
            &mut limits.max_depth,
            &mut limits.max_record_bytes,
            &mut limits.max_invocation_bytes,
            &mut limits.max_work,
        ];
        for field in fields {
            if rng.below(4) == 0 {
                *field = *rng.pick(&small);
            }
        }
        limits
    }

    fn sample_invocation(rng: &mut Rng) -> Invocation {
        let entries = ["derive", "", "bad\nline", "ok_entry"];
        let slots = (0..rng.below(4))
            .map(|_| InputSlot {
                category: Category::Expr,
                tokens: (0..rng.below(7))
                    .map(|_| {
                        let (kind, text) = sample_token(rng);
                        InputToken {
                            kind,
                            text,
                            reported_span: None,
                        }
                    })
                    .collect(),
            })
            .collect();
        Invocation {
            protocol_version: if rng.below(20) == 0 {
                PROTOCOL_VERSION + 1
            } else {
                PROTOCOL_VERSION
            },
            kind: MacroKind::ProcMacro,
            entry: rng.pick(&entries).to_string(),
            args: (0..if rng.below(10) == 0 { 70 } else { rng.below(4) })
                .map(|_| "a".repeat(rng.below(12)))
                .collect(),
            slots,
        }
    }

    #[test]
    fn quote_accounting_matches_rust_reference() {
        let mut rng = Rng(0x051a_b1e5);
        for case in 0..20_000 {
            let limits = sample_limits(&mut rng);
            let inv = sample_invocation(&mut rng);
            assert_eq!(
                limits.check_invocation(&inv),
                limits.check_invocation_ref(&inv),
                "invocation case {case} {limits:?} {inv:?}"
            );

            let slots = rng.below(4);
            let failed = rng.below(4) == 0;
            let out = Outcome {
                items: (0..rng.below(6))
                    .map(|_| {
                        if rng.below(3) == 0 {
                            Item::InputSlot(rng.below(5) as u32)
                        } else {
                            let (kind, text) = sample_token(&mut rng);
                            Item::Generated(GeneratedToken {
                                kind,
                                text,
                                reported_span: None,
                                claimed_def: None,
                            })
                        }
                    })
                    .collect(),
                diagnostics: (0..rng.below(4))
                    .map(|_| Diagnostic {
                        severity: crate::transport::Severity::Note,
                        message: "m".repeat(rng.below(30)),
                        span: None,
                    })
                    .collect(),
            };
            assert_eq!(
                limits.check_outcome(&out, slots, failed),
                limits.check_outcome_ref(&out, slots, failed),
                "outcome case {case} {limits:?} {out:?}"
            );

            let table: Vec<u8> = (0..rng.below(80))
                .map(|_| *rng.pick(b"ab+(\")9\"\xff\xc3"))
                .collect();
            let slice = |rng: &mut Rng| Slice {
                offset: rng.below(table.len() + 3) as u32,
                len: if rng.below(30) == 0 {
                    u32::MAX
                } else {
                    rng.below(12) as u32
                },
            };
            let packed = PackedResult {
                items: (0..rng.below(6))
                    .map(|_| {
                        if rng.below(3) == 0 {
                            PackedItem::InputSlot(rng.below(5) as u32)
                        } else {
                            PackedItem::Generated(PackedGenerated {
                                kind: sample_token(&mut rng).0,
                                text: slice(&mut rng),
                                reported_span: None,
                                claimed_def: None,
                            })
                        }
                    })
                    .collect(),
                diagnostics: (0..rng.below(3))
                    .map(|_| PackedDiagnostic {
                        severity: crate::transport::Severity::Error,
                        message: slice(&mut rng),
                        reported_span: None,
                    })
                    .collect(),
                text: table.clone(),
            };
            assert_eq!(
                limits.unpack(&packed, slots, failed),
                limits.unpack_ref(&packed, slots, failed),
                "packed case {case} {limits:?} {packed:?}"
            );
        }
    }

    #[test]
    #[ignore]
    fn abba_quote_limits_and_size() {
        const ROUNDS: usize = 40;
        const ITERS: usize = 2_000;
        let inv = Invocation {
            protocol_version: PROTOCOL_VERSION,
            kind: MacroKind::DeriveMacro,
            entry: "derive_wire_hash".into(),
            args: vec!["--strict".into(), "foo".into()],
            slots: vec![InputSlot {
                category: Category::Expr,
                tokens: vec![InputToken {
                    kind: TokenKind::Ident,
                    text: "alpha".into(),
                    reported_span: None,
                }],
            }],
        };
        let mut ratios = Vec::with_capacity(ROUNDS * 2);
        for _ in 0..ROUNDS {
            let t0 = Instant::now();
            for _ in 0..ITERS {
                black_box(invocation_size(black_box(&inv)).unwrap());
            }
            let a1 = t0.elapsed().as_nanos().max(1) as f64;
            let t1 = Instant::now();
            for _ in 0..ITERS {
                black_box(invocation_size_ref(black_box(&inv)).unwrap());
            }
            let b1 = t1.elapsed().as_nanos().max(1) as f64;
            ratios.push(a1 / b1);

            let t2 = Instant::now();
            for _ in 0..ITERS {
                black_box(invocation_size_ref(black_box(&inv)).unwrap());
            }
            let b2 = t2.elapsed().as_nanos().max(1) as f64;
            let t3 = Instant::now();
            for _ in 0..ITERS {
                black_box(invocation_size(black_box(&inv)).unwrap());
            }
            let a2 = t3.elapsed().as_nanos().max(1) as f64;
            ratios.push(a2 / b2);
        }
        ratios.sort_by(f64::total_cmp);
        let n = ratios.len();
        eprintln!(
            "quote_invocation_size port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[n / 2],
            ratios[(n * 25) / 1000],
            ratios[(n * 975) / 1000]
        );
    }

    /// Median ratio of the port to the Rust reference, in alternating ABBA order.
    fn abba_ratio(port: impl Fn(), rust: impl Fn()) -> (f64, f64, f64) {
        const ROUNDS: usize = 40;
        const ITERS: usize = 500;
        /// Reported interval bounds, in thousandths of the sorted ratios.
        const PERCENTILE_LOW: usize = 25;
        const PERCENTILE_HIGH: usize = 975;
        const PERCENTILE_SCALE: usize = 1000;
        let time = |f: &dyn Fn()| {
            let t = Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_nanos().max(1) as f64
        };
        let mut ratios = Vec::with_capacity(ROUNDS * 2);
        for _ in 0..ROUNDS {
            let a1 = time(&port);
            let b1 = time(&rust);
            ratios.push(a1 / b1);
            let b2 = time(&rust);
            let a2 = time(&port);
            ratios.push(a2 / b2);
        }
        ratios.sort_by(f64::total_cmp);
        let n = ratios.len();
        (
            ratios[n / 2],
            ratios[(n * PERCENTILE_LOW) / PERCENTILE_SCALE],
            ratios[(n * PERCENTILE_HIGH) / PERCENTILE_SCALE],
        )
    }

    #[test]
    #[ignore]
    fn abba_quote_accounting() {
        let tokens = |n: usize| -> Vec<InputToken> {
            (0..n)
                .map(|i| InputToken {
                    kind: if i % 2 == 0 {
                        TokenKind::Ident
                    } else {
                        TokenKind::IntLiteral
                    },
                    text: if i % 2 == 0 { "alpha_beta" } else { "1_000" }.into(),
                    reported_span: None,
                })
                .collect()
        };
        let inv = Invocation {
            protocol_version: PROTOCOL_VERSION,
            kind: MacroKind::ProcMacro,
            entry: "derive_wire_hash".into(),
            args: vec!["--strict".into(), "foo".into()],
            slots: (0..4)
                .map(|_| InputSlot {
                    category: Category::Expr,
                    tokens: tokens(24),
                })
                .collect(),
        };
        let limits = Limits::default();
        let out = Outcome {
            items: (0..48)
                .map(|i| {
                    if i % 4 == 0 {
                        Item::InputSlot(0)
                    } else {
                        Item::Generated(GeneratedToken {
                            kind: TokenKind::Ident,
                            text: "alpha_beta".into(),
                            reported_span: None,
                            claimed_def: None,
                        })
                    }
                })
                .collect(),
            diagnostics: vec![],
        };
        let text: Vec<u8> = "alpha_beta".repeat(48).into_bytes();
        let packed = PackedResult {
            items: (0..48)
                .map(|i| {
                    PackedItem::Generated(PackedGenerated {
                        kind: TokenKind::Ident,
                        text: Slice {
                            offset: i * 10,
                            len: 10,
                        },
                        reported_span: None,
                        claimed_def: None,
                    })
                })
                .collect(),
            diagnostics: vec![],
            text,
        };
        let (m, lo, hi) = abba_ratio(
            || {
                let _ = black_box(limits.check_invocation(black_box(&inv)));
            },
            || {
                let _ = black_box(limits.check_invocation_ref(black_box(&inv)));
            },
        );
        eprintln!("quote_check_invocation port/rust median {m:.3}x [{lo:.3}, {hi:.3}]");
        let (m, lo, hi) = abba_ratio(
            || {
                let _ = black_box(limits.check_outcome(black_box(&out), 4, false));
            },
            || {
                let _ = black_box(limits.check_outcome_ref(black_box(&out), 4, false));
            },
        );
        eprintln!("quote_check_outcome port/rust median {m:.3}x [{lo:.3}, {hi:.3}]");
        let (m, lo, hi) = abba_ratio(
            || {
                let _ = black_box(limits.unpack(black_box(&packed), 4, false));
            },
            || {
                let _ = black_box(limits.unpack_ref(black_box(&packed), 4, false));
            },
        );
        eprintln!("quote_unpack port/rust median {m:.3}x [{lo:.3}, {hi:.3}]");
    }
}
