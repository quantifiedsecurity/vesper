// Where the Vesper parser is the default, only the helpers the rest of the crate uses are live;
// the rest is the reference the differential tests check it against.
#![cfg_attr(all(vesper_port, not(test)), allow(dead_code))]
use super::*;
use std::{collections::BTreeMap, ops::RangeInclusive};

/// Radixes of `0b`, `0o`, plain and `0x` integer literals.
const BINARY_RADIX: u32 = 2;
const OCTAL_RADIX: u32 = 8;
const DECIMAL_RADIX: u32 = 10;
const HEX_RADIX: u32 = 16;
/// Bytes of a radix prefix (`0b`, `0o`, `0x`).
const RADIX_PREFIX_BYTES: usize = 2;
/// Value of the hex digit `a` or `A`.
const HEX_LETTER_VALUE: u8 = 10;
/// Hex digits that spell one byte (`\xNN`, one byte of a digest).
const HEX_DIGITS_PER_BYTE: usize = 2;
/// Most hex digits a `\u{...}` escape may hold.
const MAX_UNICODE_ESCAPE_DIGITS: usize = 6;
/// Longest identifier the lexer accepts.
const MAX_IDENTIFIER_BYTES: usize = 128;
/// Characters a manifest string may contain: printable ASCII.
const PRINTABLE_ASCII: RangeInclusive<u32> = 0x20..=0x7e;
/// Components of a `pkg_config` version (`A.B.C`).
const PKG_CONFIG_VERSION_COMPONENTS: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
enum TokenKind {
    Word(String),
    Text(String),
    Number(u64),
    Punct(u8),
    Arrow,
    /// `...`: the start of a variadic function's variadic arguments.
    Ellipsis,
    Eof,
}
#[derive(Debug, Clone)]
struct Token {
    kind: TokenKind,
    span: Range<usize>,
}
fn lex_number(bytes: &[u8], start: usize) -> Result<(u64, usize), Error> {
    let mut at = start;
    let radix = if bytes[at] == b'0' {
        match bytes.get(at + 1) {
            Some(b'x' | b'X') => {
                at += RADIX_PREFIX_BYTES;
                HEX_RADIX
            }
            Some(b'o' | b'O') => {
                at += RADIX_PREFIX_BYTES;
                OCTAL_RADIX
            }
            Some(b'b' | b'B') => {
                at += RADIX_PREFIX_BYTES;
                BINARY_RADIX
            }
            _ => DECIMAL_RADIX,
        }
    } else {
        DECIMAL_RADIX
    };
    let mut value: u64 = 0;
    let mut digits = 0usize;
    while at < bytes.len() {
        let b = bytes[at];
        if b == b'_' {
            at += 1;
            continue;
        }
        let digit = match (radix, b) {
            (BINARY_RADIX, b'0'..=b'1')
            | (OCTAL_RADIX, b'0'..=b'7')
            | (DECIMAL_RADIX, b'0'..=b'9')
            | (HEX_RADIX, b'0'..=b'9') => (b - b'0') as u64,
            (HEX_RADIX, b'a'..=b'f') => (b - b'a' + HEX_LETTER_VALUE) as u64,
            (HEX_RADIX, b'A'..=b'F') => (b - b'A' + HEX_LETTER_VALUE) as u64,
            _ if b.is_ascii_alphanumeric() => {
                return Err(Error::new(
                    ErrorKind::Syntax,
                    start..at + 1,
                    format!("invalid digit '{}' in integer literal", b as char),
                ));
            }
            _ => break,
        };
        digits += 1;
        value = value
            .checked_mul(u64::from(radix))
            .and_then(|v| v.checked_add(digit))
            .ok_or_else(|| {
                Error::new(
                    ErrorKind::Type,
                    start..at + 1,
                    "integer literal exceeds u64",
                )
            })?;
        at += 1;
    }
    if digits == 0 {
        return Err(Error::new(
            ErrorKind::Syntax,
            start..at,
            "integer literal has no digits",
        ));
    }
    Ok((value, at))
}
fn manifest_escape(bytes: &[u8], start: usize) -> Option<(u32, usize)> {
    let code = *bytes.get(start)?;
    let next = start + 1;
    let simple = match code {
        b'"' | b'\'' | b'\\' => u32::from(code),
        b'0' => 0,
        b'n' => u32::from(b'\n'),
        b'r' => u32::from(b'\r'),
        b't' => u32::from(b'\t'),
        b'x' | b'u' => {
            let (digits, end) = if code == b'x' {
                (
                    bytes.get(next..next + HEX_DIGITS_PER_BYTE)?,
                    next + HEX_DIGITS_PER_BYTE,
                )
            } else {
                if bytes.get(next) != Some(&b'{') {
                    return None;
                }
                let first = next + 1;
                let width = bytes
                    .get(first..)?
                    .iter()
                    // The digits and the closing brace.
                    .take(MAX_UNICODE_ESCAPE_DIGITS + 1)
                    .position(|byte| *byte == b'}')?;
                if width == 0 {
                    return None;
                }
                (bytes.get(first..first + width)?, first + width + 1)
            };
            let scalar = digits.iter().try_fold(0, |value, byte| {
                Some(value * HEX_RADIX + char::from(*byte).to_digit(HEX_RADIX)?)
            })?;
            return char::from_u32(scalar).map(|_| (scalar, end));
        }
        _ => return None,
    };
    Some((simple, next))
}

fn lex(source: &str, limits: Limits) -> Result<Vec<Token>, Error> {
    if source.len() > limits.source_bytes {
        return Err(Error::new(
            ErrorKind::Limit,
            0..source.len(),
            "source byte budget exceeded",
        ));
    }
    let bytes = source.as_bytes();
    let mut tokens = vec![];
    let mut at = 0;
    while at < bytes.len() {
        if bytes[at].is_ascii_whitespace() {
            at += 1;
            continue;
        }
        if bytes[at..].starts_with(b"//") {
            while at < bytes.len() && bytes[at] != b'\n' {
                at += 1;
            }
            continue;
        }
        if tokens.len() >= limits.tokens {
            return Err(Error::new(
                ErrorKind::Limit,
                at..at,
                "token budget exceeded",
            ));
        }
        let start = at;
        let kind = match bytes[at] {
            b'a'..=b'z' | b'A'..=b'Z' | b'_' => {
                at += 1;
                while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                    at += 1;
                }
                if at - start > MAX_IDENTIFIER_BYTES {
                    return Err(Error::new(
                        ErrorKind::Limit,
                        start..at,
                        "identifier byte budget exceeded",
                    ));
                }
                TokenKind::Word(source[start..at].into())
            }
            b'0'..=b'9' => {
                let (n, next) = lex_number(bytes, start)?;
                at = next;
                TokenKind::Number(n)
            }
            b'"' => {
                at += 1;
                let mut s = String::new();
                let mut closed = false;
                while at < bytes.len() {
                    if bytes[at] == b'"' {
                        at += 1;
                        closed = true;
                        break;
                    }
                    let (scalar, next) = if bytes[at] == b'\\' {
                        manifest_escape(bytes, at + 1).ok_or_else(|| {
                            Error::new(
                                ErrorKind::Syntax,
                                start..at + 1,
                                "invalid manifest string escape",
                            )
                        })?
                    } else {
                        (u32::from(bytes[at]), at + 1)
                    };
                    if !PRINTABLE_ASCII.contains(&scalar) {
                        return Err(Error::new(
                            ErrorKind::Syntax,
                            start..next,
                            "manifest strings must be printable ASCII",
                        ));
                    }
                    if s.len() >= limits.string_bytes {
                        return Err(Error::new(
                            ErrorKind::Limit,
                            start..at,
                            "string byte budget exceeded",
                        ));
                    }
                    s.push(char::from_u32(scalar).expect("checked ASCII"));
                    at = next;
                }
                if !closed {
                    return Err(Error::new(
                        ErrorKind::Syntax,
                        start..at,
                        "unterminated string",
                    ));
                }
                TokenKind::Text(s)
            }
            b'-' if bytes.get(at + 1) == Some(&b'>') => {
                at += 2;
                TokenKind::Arrow
            }
            b'.' if bytes.get(at + 1) == Some(&b'.') && bytes.get(at + 2) == Some(&b'.') => {
                at += 3;
                TokenKind::Ellipsis
            }
            c @ (b'{' | b'}' | b'(' | b')' | b'[' | b']' | b',' | b';' | b':' | b'=' | b'#'
            | b'-' | b'@') => {
                at += 1;
                TokenKind::Punct(c)
            }
            _ => {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    start..start + 1,
                    "unsupported token (variadics, attributes and imperative code are forbidden)",
                ));
            }
        };
        tokens.push(Token {
            kind,
            span: start..at,
        });
    }
    tokens.push(Token {
        kind: TokenKind::Eof,
        span: at..at,
    });
    Ok(tokens)
}
struct Parser {
    tokens: Vec<Token>,
    at: usize,
    limits: Limits,
}
impl Parser {
    fn token(&self) -> &Token {
        &self.tokens[self.at]
    }
    fn error(&self, kind: ErrorKind, msg: &str) -> Error {
        Error::new(kind, self.token().span.clone(), msg)
    }
    fn bump(&mut self) -> TokenKind {
        let t = self.tokens[self.at].kind.clone();
        if t != TokenKind::Eof {
            self.at += 1;
        }
        t
    }
    fn eat(&mut self, p: u8) -> bool {
        if self.token().kind == TokenKind::Punct(p) {
            self.at += 1;
            true
        } else {
            false
        }
    }
    fn expect(&mut self, p: u8) -> Result<(), Error> {
        if self.eat(p) {
            Ok(())
        } else {
            Err(self.error(ErrorKind::Syntax, &format!("expected '{}'", p as char)))
        }
    }
    fn is_word(&self, s: &str) -> bool {
        matches!(&self.token().kind,TokenKind::Word(w) if w==s)
    }
    fn keyword(&mut self, s: &str) -> Result<(), Error> {
        if self.is_word(s) {
            self.at += 1;
            Ok(())
        } else {
            Err(self.error(ErrorKind::Syntax, &format!("expected '{s}'")))
        }
    }
    fn word(&mut self) -> Result<String, Error> {
        if !matches!(self.token().kind, TokenKind::Word(_)) {
            return Err(self.error(ErrorKind::Syntax, "expected identifier"));
        }
        match self.bump() {
            TokenKind::Word(w) => Ok(w),
            _ => unreachable!(),
        }
    }
    fn text(&mut self) -> Result<String, Error> {
        if !matches!(self.token().kind, TokenKind::Text(_)) {
            return Err(self.error(ErrorKind::Syntax, "expected quoted text"));
        }
        match self.bump() {
            TokenKind::Text(w) => Ok(w),
            _ => unreachable!(),
        }
    }
    fn number(&mut self) -> Result<u64, Error> {
        if !matches!(self.token().kind, TokenKind::Number(_)) {
            return Err(self.error(ErrorKind::Syntax, "expected integer literal"));
        }
        match self.bump() {
            TokenKind::Number(w) => Ok(w),
            _ => unreachable!(),
        }
    }
    fn constant(&mut self) -> Result<ConstDescriptor, Error> {
        self.keyword("const")?;
        let name = self.word()?;
        reject_reserved_type(&name)?;
        if matches!(name.as_str(), "true" | "false") {
            return Err(self.error(ErrorKind::Type, "reserved constant name"));
        }
        self.expect(b':')?;
        let scalar_name = self.word()?;
        let scalar = scalar(&scalar_name).ok_or_else(|| {
            self.error(
                ErrorKind::Unsupported,
                "constant type must be an integer scalar (u8, i8, u16, i16, u32, i32, u64, i64, usize)",
            )
        })?;
        self.expect(b'=')?;
        let negative = self.eat(b'-');
        let magnitude = self.number()?;
        let value = if negative {
            if !scalar.signed() {
                return Err(self.error(
                    ErrorKind::Type,
                    &format!(
                        "unsigned constant `{name}: {}` cannot be negative",
                        scalar.name()
                    ),
                ));
            }
            let max_neg = 1u64 << (scalar.bits() - 1);
            if magnitude > max_neg {
                return Err(self.error(
                    ErrorKind::Type,
                    &format!("constant `{name}` is out of range for {}", scalar.name()),
                ));
            }
            -(magnitude as i128)
        } else {
            let max_pos = if scalar.signed() {
                (1u64 << (scalar.bits() - 1)) - 1
            } else if u32::from(scalar.bits()) == crate::CARRIER_BITS {
                u64::MAX
            } else {
                (1u64 << scalar.bits()) - 1
            };
            if magnitude > max_pos {
                return Err(self.error(
                    ErrorKind::Type,
                    &format!("constant `{name}` is out of range for {}", scalar.name()),
                ));
            }
            magnitude as i128
        };
        self.expect(b';')?;
        Ok(ConstDescriptor {
            name,
            scalar,
            value,
        })
    }
    fn enumeration(&mut self) -> Result<EnumDescriptor, Error> {
        self.keyword("enum")?;
        let name = self.word()?;
        reject_reserved_type(&name)?;
        self.expect(b':')?;
        let scalar = scalar(&self.word()?).ok_or_else(|| {
            self.error(
                ErrorKind::Unsupported,
                "enum needs an unsigned fixed-width integer carrier",
            )
        })?;
        if scalar.signed() || scalar == Scalar::Usize {
            return Err(self.error(
                ErrorKind::Unsupported,
                "enum carrier must be u8/u16/u32/u64",
            ));
        }
        self.expect(b'{')?;
        let mut variants = vec![];
        let mut values = BTreeSet::new();
        while !self.eat(b'}') {
            if variants.len() >= self.limits.variants {
                return Err(self.error(ErrorKind::Limit, "enum variant budget exceeded"));
            }
            let name = self.word()?;
            self.expect(b'=')?;
            let value = self.number()?;
            if u32::from(scalar.bits()) < crate::CARRIER_BITS && value >= 1u64 << scalar.bits() {
                return Err(self.error(ErrorKind::Type, "enum discriminant exceeds carrier width"));
            }
            if !values.insert(value) {
                return Err(self.error(ErrorKind::Duplicate, "enum discriminants must be unique"));
            }
            variants.push((name, value));
            if !self.eat(b',') {
                self.expect(b'}')?;
                break;
            }
        }
        if variants.is_empty() {
            return Err(self.error(ErrorKind::Type, "empty enum is unsupported"));
        }
        unique(
            variants.iter().map(|(n, _)| n.as_str()),
            "duplicate enum variant",
        )?;
        variants.sort();
        Ok(EnumDescriptor::new(name, scalar, variants))
    }
    fn value_type(&mut self) -> Result<RawType, Error> {
        let name = self.word()?;
        if name == "Ptr" || name == "NullablePtr" {
            self.expect(b'[')?;
            let pointee = scalar(&self.word()?).ok_or_else(|| {
                self.error(
                    ErrorKind::Unsupported,
                    "pointer pointee must be an integer scalar",
                )
            })?;
            self.expect(b']')?;
            return Ok(RawType::Address {
                pointee,
                nullable: name == "NullablePtr",
            });
        }
        if matches!(
            name.as_str(),
            "CSlice" | "ForeignVal" | "Option" | "fn" | "bool32" | "c_long" | "long" | "char"
        ) {
            return Err(self.error(
                ErrorKind::Unsupported,
                "unsupported value layout; use explicit supported carriers",
            ));
        }
        Ok(RawType::Name(name))
    }
    fn peek_punct(&self, offset: usize) -> Option<u8> {
        match &self.tokens.get(self.at + offset)?.kind {
            TokenKind::Punct(p) => Some(*p),
            _ => None,
        }
    }
    /// `linear extern type Name;`, `affine extern type Name;` or
    /// `affine extern type Name drop symbol;`.
    fn extern_type(&mut self) -> Result<ExternTypeDescriptor, Error> {
        let linearity = if self.is_word("linear") {
            Linearity::Linear
        } else {
            Linearity::Affine
        };
        self.bump();
        self.keyword("extern")?;
        // `linear extern mapping M[T];`: foreign memory Vesper views in
        // place, `len` elements of `T` at an address the library owns.
        if self.is_word("mapping") {
            if linearity != Linearity::Linear {
                return Err(self.error(
                    ErrorKind::Type,
                    "a mapping is `linear extern mapping M[T];`: its memory is released only by a `sink` import",
                ));
            }
            self.bump();
            let name = self.word()?;
            reject_reserved_type(&name)?;
            self.expect(b'[')?;
            let element = self.word()?;
            let element = scalar(&element)
                .filter(|s| in_place_scalar(*s))
                .ok_or_else(|| {
                    self.error(
                        ErrorKind::Unsupported,
                        "a mapping's elements are u8, u32, u64, i64 or usize (their packed stride is their C size)",
                    )
                })?;
            self.expect(b']')?;
            self.expect(b';')?;
            return Ok(ExternTypeDescriptor {
                name,
                linearity,
                drop: None,
                mapping: Some(element),
            });
        }
        self.keyword("type")?;
        let name = self.word()?;
        reject_reserved_type(&name)?;
        let drop = if self.is_word("drop") {
            if linearity == Linearity::Linear {
                return Err(self.error(
                    ErrorKind::Type,
                    "only an affine extern type declares a drop import; a linear handle is finalized explicitly",
                ));
            }
            self.bump();
            Some(self.word()?)
        } else {
            None
        };
        self.expect(b';')?;
        Ok(ExternTypeDescriptor {
            name,
            linearity,
            drop,
            mapping: None,
        })
    }
    fn peek_word(&self, offset: usize) -> Option<&str> {
        match &self.tokens.get(self.at + offset)?.kind {
            TokenKind::Word(w) => Some(w),
            _ => None,
        }
    }
    /// `wire struct Name { field: type, ... }`.
    fn wire_struct(&mut self) -> Result<RawWireStruct, Error> {
        let start = self.token().span.start;
        self.keyword("wire")?;
        self.keyword("struct")?;
        let name = self.word()?;
        reject_reserved_type(&name)?;
        self.expect(b'{')?;
        let mut fields = vec![];
        while !self.eat(b'}') {
            if fields.len() >= self.limits.wire_fields {
                return Err(self.error(ErrorKind::Limit, "wire struct field budget exceeded"));
            }
            let field = self.word()?;
            self.expect(b':')?;
            let ty = self.wire_field_type()?;
            fields.push((field, ty));
            if !self.eat(b',') {
                self.expect(b'}')?;
                break;
            }
        }
        if fields.is_empty() {
            return Err(self.error(ErrorKind::Type, "empty wire struct is unsupported"));
        }
        unique(
            fields.iter().map(|(name, _)| name.as_str()),
            "duplicate wire struct field",
        )?;
        Ok(RawWireStruct {
            name,
            fields,
            span: start..self.tokens[self.at.saturating_sub(1)].span.end,
        })
    }
    fn wire_field_type(&mut self) -> Result<RawWireType, Error> {
        use crate::{Endian, Integer, WireType};
        let name = self.word()?;
        if name == "ByteArray" || name == "ZeroPad" {
            self.expect(b'[')?;
            let padding = name == "ZeroPad";
            if matches!(self.token().kind, TokenKind::Word(_)) {
                let span = self.token().span.clone();
                let name = self.word()?;
                self.expect(b']')?;
                return Ok(RawWireType::NamedLength {
                    name,
                    padding,
                    span,
                });
            }
            let n = self.number()?;
            self.expect(b']')?;
            return Ok(RawWireType::Fixed(wire_array_type(
                i128::from(n),
                padding,
                self.token().span.clone(),
            )?));
        }
        let (base, endian) = if let Some(b) = name.strip_suffix("be") {
            (b, Endian::Big)
        } else if let Some(b) = name.strip_suffix("le") {
            (b, Endian::Little)
        } else {
            (name.as_str(), Endian::Native)
        };
        if let Some(s) = scalar(base) {
            if s == Scalar::Usize {
                return Err(self.error(
                    ErrorKind::Unsupported,
                    "wire struct fields use fixed-width integers, not usize",
                ));
            }
            if endian != Endian::Native && s.bytes() == 1 {
                return Err(self.error(
                    ErrorKind::Unsupported,
                    "8-bit wire integers have no byte order; write u8/i8",
                ));
            }
            let bits = u16::from(s.bits());
            return Ok(RawWireType::Fixed(WireType::Integer(if s.signed() {
                Integer::signed(bits, endian)
            } else {
                Integer::unsigned(bits, endian)
            })));
        }
        if matches!(
            name.as_str(),
            "bool"
                | "Unit"
                | "CSlice"
                | "ForeignVal"
                | "Option"
                | "Ptr"
                | "NullablePtr"
                | "f32"
                | "f64"
                | "char"
                | "long"
                | "c_long"
        ) {
            return Err(self.error(
                ErrorKind::Unsupported,
                "wire struct fields must admit every bit pattern: fixed-width integers, ByteArray[N], ZeroPad[N] or wire structs",
            ));
        }
        Ok(RawWireType::Fixed(WireType::Struct(name)))
    }
    /// `@link_name("symbol")` before a `fn`: the C symbol it imports.
    fn link_attribute(&mut self) -> Result<String, Error> {
        let close = if self.eat(b'@') {
            self.keyword("link_name")?;
            self.expect(b'(')?;
            b')'
        } else {
            self.expect(b'#')?;
            self.expect(b'[')?;
            self.keyword("link_name")?;
            self.expect(b'=')?;
            b']'
        };
        let symbol = self.text()?;
        self.expect(close)?;
        if !c_identifier(&symbol) {
            return Err(self.error(ErrorKind::Syntax, "link_name must be a C identifier"));
        }
        Ok(symbol)
    }

    fn cfg_attribute(&mut self, target: Target) -> Result<bool, Error> {
        self.expect(b'@')?;
        self.keyword("cfg")?;
        self.expect(b'(')?;
        let mut os = None;
        let mut arch = None;
        loop {
            let key = self.word()?;
            self.expect(b'=')?;
            let value = self.text()?;
            let (condition, matches) = match key.as_str() {
                "os" => {
                    let matches = match value.as_str() {
                        "linux" => matches!(
                            target,
                            Target::LinuxX86_64 | Target::LinuxAarch64 | Target::LinuxRiscv64
                        ),
                        "macos" => target == Target::DarwinAarch64,
                        "windows" => target == Target::WindowsX86_64,
                        _ => {
                            return Err(
                                self.error(ErrorKind::Target, "unknown @cfg operating system")
                            );
                        }
                    };
                    (&mut os, matches)
                }
                "arch" => {
                    let matches = match value.as_str() {
                        "x86_64" => matches!(target, Target::LinuxX86_64 | Target::WindowsX86_64),
                        "aarch64" => matches!(target, Target::LinuxAarch64 | Target::DarwinAarch64),
                        "riscv64" => target == Target::LinuxRiscv64,
                        _ => return Err(self.error(ErrorKind::Target, "unknown @cfg architecture")),
                    };
                    (&mut arch, matches)
                }
                _ => return Err(self.error(ErrorKind::Syntax, "@cfg accepts os and arch")),
            };
            if condition.replace(matches).is_some() {
                return Err(self.error(ErrorKind::Duplicate, "duplicate @cfg option"));
            }
            if self.eat(b')') {
                break;
            }
            self.expect(b',')?;
            if self.eat(b')') {
                break;
            }
        }
        Ok(os.unwrap_or(true) && arch.unwrap_or(true))
    }
    /// `fn symbol(..) -> ForeignVal[T];`, or with `keyword` "callback",
    /// `callback Name(..) -> ForeignVal[T];`: the signature of a C
    /// function pointer type.
    fn function(&mut self, keyword: &str) -> Result<RawFunction, Error> {
        self.keyword(keyword)?;
        let symbol = self.word()?;
        self.expect(b'(')?;
        let mut parameters = vec![];
        // `fn f(fixed.., ..., variadic..)`: the parameters after `...` are
        // the variadic arguments every call passes (C's `...`).
        let mut variadic: Option<usize> = None;
        while !self.eat(b')') {
            if parameters.len() >= self.limits.parameters {
                return Err(self.error(ErrorKind::Limit, "function parameter budget exceeded"));
            }
            if self.token().kind == TokenKind::Ellipsis {
                if variadic.is_some() || parameters.is_empty() {
                    return Err(self.error(
                        ErrorKind::Syntax,
                        "`...` comes once, after at least one fixed parameter",
                    ));
                }
                self.bump();
                if !self.eat(b',') || self.peek_punct(0) == Some(b')') {
                    return Err(self.error(
                        ErrorKind::Syntax,
                        "`...` must be followed by the variadic parameters every call passes",
                    ));
                }
                variadic = Some(parameters.len());
                continue;
            }
            let span_start = self.token().span.start;
            // `nocapture f: Cb` / `retain f: Cb`: a function handed to C.
            if (self.is_word("nocapture") || self.is_word("retain"))
                && self.peek_punct(2) == Some(b':')
                && !matches!(self.peek_word(1), Some("in" | "out" | "inout"))
            {
                let retain = self.is_word("retain");
                self.bump();
                let name = self.word()?;
                self.expect(b':')?;
                let span = self.token().span.clone();
                let callback = self.word()?;
                parameters.push((
                    name,
                    RawParameterType::Function {
                        callback,
                        span,
                        retain,
                    },
                ));
                if !self.eat(b',') {
                    self.expect(b')')?;
                    break;
                }
                continue;
            }
            let nocapture = if self.is_word("nocapture") {
                self.bump();
                true
            } else {
                false
            };
            // An access keyword is followed by the parameter name; a parameter
            // that is itself named `in` is followed by ':'.
            if !nocapture && self.is_word("sink") && self.peek_word(1).is_some() {
                // `sink h: H`: a consumed extern-type handle (a finalizer).
                self.bump();
                let name = self.word()?;
                self.expect(b':')?;
                let span = self.token().span.clone();
                let handle = self.word()?;
                parameters.push((
                    name,
                    RawParameterType::Handle {
                        handle,
                        span,
                        access: HandleAccess::Sink,
                        pointer: None,
                    },
                ));
                if !self.eat(b',') {
                    self.expect(b')')?;
                    break;
                }
                continue;
            }
            let access = match self.peek_word(0) {
                Some(w @ ("in" | "out" | "inout")) if self.peek_word(1).is_some() => {
                    let a = match w {
                        "in" => PointerAccess::In,
                        "out" => PointerAccess::Out,
                        _ => PointerAccess::Inout,
                    };
                    self.bump();
                    Some(a)
                }
                _ => None,
            };
            let access = match (nocapture, access) {
                (true, Some(a)) => Some(a),
                (true, None) => {
                    return Err(self.error(
                        ErrorKind::Unsupported,
                        "nocapture must be followed by in, out or inout",
                    ));
                }
                (false, a) => {
                    // Without `nocapture`, `in`/`inout` name an extern-type
                    // handle; anything else is a capturing pointer, rejected
                    // once the declared extern types are known.
                    let name = self.word()?;
                    self.expect(b':')?;
                    let span = self.token().span.clone();
                    let ty = match a {
                        Some(a) if self.is_word("Pinned") && self.peek_punct(1) == Some(b'[') => {
                            // `in b: Pinned[T]` / `inout b: Pinned[T]`: a
                            // buffer C may keep until the program releases it.
                            let access = match a {
                                PointerAccess::In => Access::In,
                                PointerAccess::Inout => Access::Inout,
                                PointerAccess::Out => {
                                    return Err(self.error(
                                        ErrorKind::Unsupported,
                                        "a pinned buffer is lent `in` or `inout`",
                                    ));
                                }
                            };
                            self.bump();
                            self.expect(b'[')?;
                            let element = scalar(&self.word()?)
                                .filter(|s| in_place_scalar(*s))
                                .ok_or_else(|| {
                                    self.error(
                                        ErrorKind::Unsupported,
                                        "a pinned buffer's elements are u8, u32, u64, i64 or usize",
                                    )
                                })?;
                            self.expect(b']')?;
                            RawParameterType::Pinned { element, access }
                        }
                        Some(a) => {
                            let handle = self.word()?;
                            let pointer = Error::new(
                                ErrorKind::Unsupported,
                                span_start..self.tokens[self.at.saturating_sub(1)].span.end,
                                format!(
                                    "borrowed `{}` pointer parameters must be declared `nocapture`; capturing foreign pointers are unsupported",
                                    a.keyword()
                                ),
                            );
                            if !matches!(self.peek_punct(0), Some(b',' | b')')) {
                                return Err(pointer);
                            }
                            let access = match a {
                                PointerAccess::In => HandleAccess::In,
                                PointerAccess::Inout => HandleAccess::Inout,
                                // An `out` handle would be a handle result.
                                PointerAccess::Out => {
                                    return Err(pointer);
                                }
                            };
                            RawParameterType::Handle {
                                handle,
                                span,
                                access,
                                pointer: Some(pointer),
                            }
                        }
                        None => RawParameterType::Value(self.value_type()?),
                    };
                    parameters.push((name, ty));
                    if !self.eat(b',') {
                        self.expect(b')')?;
                        break;
                    }
                    continue;
                }
            };
            let name = self.word()?;
            self.expect(b':')?;
            let ty = match access {
                Some(access) => self.borrowed_type(access)?,
                None => RawParameterType::Value(self.value_type()?),
            };
            parameters.push((name, ty));
            if !self.eat(b',') {
                self.expect(b')')?;
                break;
            }
        }
        unique(
            parameters.iter().map(|(n, _)| n.as_str()),
            "duplicate parameter",
        )?;
        let (result, errno, length) = if keyword == "fn" && self.peek_punct(0) == Some(b';') {
            (RawType::Name("Unit".into()), false, None)
        } else {
            self.foreign_result(keyword == "callback")?
        };
        self.expect(b';')?;
        Ok(RawFunction {
            symbol,
            parameters,
            result,
            errno,
            variadic,
            length,
            link_name: None,
            indirect: keyword == "callback",
        })
    }

    fn foreign_result(
        &mut self,
        is_callback: bool,
    ) -> Result<(RawType, bool, Option<String>), Error> {
        if self.bump() != TokenKind::Arrow {
            return Err(self.error(
                ErrorKind::Syntax,
                "foreign returns must explicitly use -> ForeignVal[T]",
            ));
        }
        self.keyword("ForeignVal")?;
        self.expect(b'[')?;
        // `ForeignVal[Option[H]]`: a nullable extern-type handle;
        // `ForeignVal[NonNull[H]]`: one the library promises is not NULL.
        let mut length = None;
        let result = if self.is_word("Option") && self.peek_punct(1) == Some(b'[') {
            self.bump();
            self.expect(b'[')?;
            let name = self.word()?;
            // `ForeignVal[Option[M[len]]]`: a mapping of `len` elements.
            if self.eat(b'[') {
                length = Some(self.word()?);
                self.expect(b']')?;
            }
            self.expect(b']')?;
            if name == "CStr" && length.is_none() {
                if is_callback {
                    return Err(self.error(
                        ErrorKind::Unsupported,
                        "a callback cannot return a C string: nothing would own or free it",
                    ));
                }
                RawType::OptionCStr
            } else if name == "CWStr" && length.is_none() {
                if is_callback {
                    return Err(self.error(
                        ErrorKind::Unsupported,
                        "a callback cannot return a wide C string: nothing would own or free it",
                    ));
                }
                RawType::OptionCWStr
            } else {
                RawType::OptionHandle(name)
            }
        } else if self.is_word("NonNull") && self.peek_punct(1) == Some(b'[') {
            self.bump();
            self.expect(b'[')?;
            let name = self.word()?;
            self.expect(b']')?;
            RawType::NonNullHandle(name)
        } else {
            self.value_type()?
        };
        self.expect(b']')?;
        // `-> ForeignVal[T] errno`: read the OS error code after the call.
        let errno = if self.is_word("errno") {
            self.bump();
            true
        } else {
            false
        };
        Ok((result, errno, length))
    }
    /// The type after `nocapture <access> name:`: a slice, a single pointee,
    /// or an explicitly nullable `Option[...]` of either.
    fn borrowed_type(&mut self, access: PointerAccess) -> Result<RawParameterType, Error> {
        let nullable = if self.is_word("Option") {
            self.bump();
            self.expect(b'[')?;
            true
        } else {
            false
        };
        let ty = if self.is_word("CStr") {
            // `nocapture in s: CStr`: a NUL-terminated copy of a byte slice.
            if access != PointerAccess::In || nullable {
                return Err(self.error(
                    ErrorKind::Unsupported,
                    "a C string parameter is `nocapture in s: CStr`: C may only read it, and it is never NULL",
                ));
            }
            self.bump();
            RawParameterType::CStr
        } else if self.is_word("CStrList") {
            // `nocapture in argv: CStrList`: a NULL-terminated array of C
            // strings built from one byte slice of NUL-ended strings.
            if access != PointerAccess::In || nullable {
                return Err(self.error(
                    ErrorKind::Unsupported,
                    "a C string list parameter is `nocapture in argv: CStrList`: C may only read it, and it is never NULL",
                ));
            }
            self.bump();
            RawParameterType::CStrList
        } else if self.is_word("CWStr") {
            // `nocapture in s: CWStr`: a NUL-terminated copy of a UTF-16 slice.
            if access != PointerAccess::In || nullable {
                return Err(self.error(
                    ErrorKind::Unsupported,
                    "a wide C string parameter is `nocapture in s: CWStr`: C may only read it, and it is never NULL",
                ));
            }
            self.bump();
            RawParameterType::CWStr
        } else if self.is_word("CSlice") {
            let slice_access = match access {
                PointerAccess::In => Access::In,
                PointerAccess::Inout => Access::Inout,
                PointerAccess::Out => {
                    return Err(self.error(
                        ErrorKind::Unsupported,
                        "CSlice is in or inout; an out slice would expose uninitialized elements",
                    ));
                }
            };
            self.bump();
            self.expect(b'[')?;
            let span = self.token().span.clone();
            let element = self.word()?;
            match element.as_str() {
                "Option" | "Ptr" | "NullablePtr" => {
                    return Err(Error::new(
                        ErrorKind::Unsupported,
                        span,
                        "slice elements are values; arrays of pointers or nullable elements are unsupported",
                    ));
                }
                "CSlice" | "ForeignVal" => {
                    return Err(Error::new(
                        ErrorKind::Unsupported,
                        span,
                        "nested borrowed layouts are unsupported",
                    ));
                }
                _ => {}
            }
            self.expect(b']')?;
            RawParameterType::Slice {
                element,
                span,
                access: slice_access,
                nullable,
            }
        } else {
            let span = self.token().span.clone();
            let pointee = self.word()?;
            match pointee.as_str() {
                "Ptr" | "NullablePtr" if nullable => {
                    return Err(Error::new(
                        ErrorKind::Unsupported,
                        span,
                        "pointer-to-pointer parameters are unsupported",
                    ));
                }
                "Ptr" => {
                    return Err(Error::new(
                        ErrorKind::Unsupported,
                        span,
                        "pointer-to-pointer parameters are unsupported; a nocapture pointee is one scalar or wire struct",
                    ));
                }
                "NullablePtr" => {
                    return Err(Error::new(
                        ErrorKind::Type,
                        span,
                        "a nullable single pointer must be declared explicitly as Option[T]; pointer-to-pointer parameters are unsupported",
                    ));
                }
                "Option" | "ForeignVal" => {
                    return Err(Error::new(
                        ErrorKind::Unsupported,
                        span,
                        "nested borrowed layouts are unsupported",
                    ));
                }
                _ => {}
            }
            RawParameterType::Pointer {
                pointee,
                span,
                access,
                nullable,
            }
        };
        if nullable {
            self.expect(b']')?;
        }
        Ok(ty)
    }
}
struct RawWireStruct {
    name: String,
    fields: Vec<(String, RawWireType)>,
    span: Range<usize>,
}
enum RawWireType {
    Fixed(crate::WireType),
    NamedLength {
        name: String,
        padding: bool,
        span: Range<usize>,
    },
}

/// Largest accepted wire struct pointee, and largest byte array field.
const MAX_WIRE_STRUCT_BYTES: usize = 1 << 20;

fn wire_array_type(
    length: i128,
    padding: bool,
    span: Range<usize>,
) -> Result<crate::WireType, Error> {
    let length = usize::try_from(length)
        .ok()
        .filter(|length| (1..=MAX_WIRE_STRUCT_BYTES).contains(length))
        .ok_or_else(|| {
            Error::new(
                ErrorKind::Limit,
                span,
                format!("byte array length must be 1..={MAX_WIRE_STRUCT_BYTES} bytes"),
            )
        })?;
    Ok(if padding {
        crate::WireType::ZeroPad(length)
    } else {
        crate::WireType::ByteArray(length)
    })
}
#[derive(Clone)]
enum RawType {
    Name(String),
    Address {
        pointee: Scalar,
        nullable: bool,
    },
    /// `Option[H]` of an extern type, as a result.
    OptionHandle(String),
    /// `NonNull[H]` of an extern type, as a result.
    NonNullHandle(String),
    /// `Option[CStr]`, as a result: a C string copied at the call.
    OptionCStr,
    /// `Option[CWStr]`, as a result: a wide C string copied at the call.
    OptionCWStr,
}
enum RawParameterType {
    Value(RawType),
    Slice {
        element: String,
        span: Range<usize>,
        access: Access,
        nullable: bool,
    },
    Pointer {
        pointee: String,
        span: Range<usize>,
        access: PointerAccess,
        nullable: bool,
    },
    /// `in`/`inout`/`sink h: H` without `nocapture`. `pointer` is the
    /// error to report when `H` is not an extern type.
    Handle {
        handle: String,
        span: Range<usize>,
        access: HandleAccess,
        pointer: Option<Error>,
    },
    /// `nocapture in s: CStr`.
    CStr,
    /// `nocapture in s: CWStr`.
    CWStr,
    /// `nocapture in argv: CStrList`.
    CStrList,
    /// `nocapture f: Cb` or `retain f: Cb`: a Vesper function as a pointer
    /// of callback type `Cb`.
    Function {
        callback: String,
        span: Range<usize>,
        retain: bool,
    },
    /// `in`/`inout b: Pinned[T]`.
    Pinned {
        element: Scalar,
        access: Access,
    },
}
struct RawFunction {
    symbol: String,
    parameters: Vec<(String, RawParameterType)>,
    result: RawType,
    errno: bool,
    /// Index of the first variadic parameter (after `...`).
    variadic: Option<usize>,
    /// The parameter named in a mapping result `Option[M[len]]`.
    length: Option<String>,
    /// `#[link_name = "sym"]`.
    link_name: Option<String>,
    /// A `callback` declaration rather than a `fn`.
    indirect: bool,
}
/// Whether a buffer of `s` may be viewed in place: its packed sequence
/// stride is its C size.
fn in_place_scalar(s: Scalar) -> bool {
    matches!(
        s,
        Scalar::U8 | Scalar::U32 | Scalar::U64 | Scalar::I64 | Scalar::Usize
    )
}
/// A C identifier: what `@link_name` may name.
fn c_identifier(n: &str) -> bool {
    n.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && n.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}
/// The first parameter of a callback type's call: the pointer.
pub const CALLEE: &str = "callee";
pub(super) fn scalar(name: &str) -> Option<Scalar> {
    Some(match name {
        "u8" => Scalar::U8,
        "i8" => Scalar::I8,
        "u16" => Scalar::U16,
        "i16" => Scalar::I16,
        "u32" => Scalar::U32,
        "i32" => Scalar::I32,
        "u64" => Scalar::U64,
        "i64" => Scalar::I64,
        "usize" => Scalar::Usize,
        _ => return None,
    })
}
pub(super) fn float(name: &str) -> Option<Float> {
    Some(match name {
        "f32" => Float::F32,
        "f64" => Float::F64,
        _ => return None,
    })
}
fn reject_reserved_type(n: &str) -> Result<(), Error> {
    if scalar(n).is_some()
        || float(n).is_some()
        || matches!(
            n,
            "Unit"
                | "bool"
                | "CSlice"
                | "CStr"
                | "CStrList"
                | "NonNull"
                | "ForeignVal"
                | "Ptr"
                | "NullablePtr"
                | "Option"
                | "ByteArray"
                | "ZeroPad"
                | "Pinned"
        )
    {
        return Err(Error::new(ErrorKind::Type, 0..0, "reserved type name"));
    }
    Ok(())
}
fn resolve(
    t: RawType,
    enums: &[EnumDescriptor],
    externs: &[ExternTypeDescriptor],
) -> Result<ValueType, Error> {
    match t {
        RawType::Address { pointee, nullable } => Ok(ValueType::Address { pointee, nullable }),
        RawType::OptionCStr => Ok(ValueType::CStr),
        RawType::OptionCWStr => Ok(ValueType::CWStr),
        RawType::OptionHandle(n) => match externs.iter().find(|e| e.name() == n) {
            Some(handle) => Ok(ValueType::Handle {
                handle: handle.clone(),
                nullable: true,
            }),
            None => Err(Error::new(
                ErrorKind::Unsupported,
                0..0,
                format!(
                    "ForeignVal[Option[{n}]] needs `{n}` to be a linear or affine extern type; other nullable results are unsupported"
                ),
            )),
        },
        RawType::NonNullHandle(n) => match externs.iter().find(|e| e.name() == n) {
            Some(handle) => Ok(ValueType::NonNullHandle {
                handle: handle.clone(),
            }),
            None => Err(Error::new(
                ErrorKind::Unsupported,
                0..0,
                format!(
                    "ForeignVal[NonNull[{n}]] needs `{n}` to be a linear or affine extern type"
                ),
            )),
        },
        RawType::Name(n) => {
            if let Some(handle) = externs.iter().find(|e| e.name() == n) {
                Ok(ValueType::Handle {
                    handle: handle.clone(),
                    nullable: false,
                })
            } else if let Some(s) = scalar(&n) {
                Ok(ValueType::Scalar(s))
            } else if let Some(f) = float(&n) {
                Ok(ValueType::Float(f))
            } else if n == "Unit" {
                Ok(ValueType::Unit)
            } else if n == "bool" {
                Ok(ValueType::Bool)
            } else if let Some(e) = enums.iter().find(|e| e.name() == n) {
                Ok(ValueType::Enum(e.clone()))
            } else {
                Err(Error::new(
                    ErrorKind::Type,
                    0..0,
                    format!("unknown foreign type '{n}'; aggregates/handles are unsupported"),
                ))
            }
        }
    }
}
/// The length parameter of a mapping result `ForeignVal[Option[M[len]]]`:
/// a by-value unsigned 32- or 64-bit parameter of the same function. A
/// mapping is only ever returned in that form, and only a mapping names a
/// length.
fn mapping_length(
    symbol: &str,
    result: &ValueType,
    length: Option<String>,
    parameters: &[ParameterDescriptor],
) -> Result<Option<usize>, Error> {
    let mapping = match result {
        ValueType::Handle { handle, nullable } if handle.mapping.is_some() => {
            Some((handle.name(), *nullable))
        }
        ValueType::NonNullHandle { handle } if handle.mapping.is_some() => {
            Some((handle.name(), false))
        }
        _ => None,
    };
    match (mapping, length) {
        (None, None) => Ok(None),
        (None, Some(_)) => Err(Error::new(
            ErrorKind::Type,
            0..0,
            format!("`{symbol}`: only a mapping result names a length (`Option[M[len]]`)"),
        )),
        (Some((name, nullable)), length) => {
            let Some(length) = length.filter(|_| nullable) else {
                return Err(Error::new(
                    ErrorKind::Type,
                    0..0,
                    format!(
                        "`{symbol}` returns the mapping `{name}`: declare it `ForeignVal[Option[{name}[len]]]`, where `len` is the parameter giving its length"
                    ),
                ));
            };
            let index = parameters.iter().position(|p| {
                p.name == length
                    && matches!(
                        p.ty,
                        ParameterType::Value(ValueType::Scalar(
                            Scalar::U32 | Scalar::U64 | Scalar::Usize
                        ))
                    )
            });
            index.map(Some).ok_or_else(|| {
                Error::new(
                    ErrorKind::Type,
                    0..0,
                    format!(
                        "`{symbol}`: the length of `{name}[{length}]` must be a by-value u32, u64 or usize parameter of `{symbol}`"
                    ),
                )
            })
        }
    }
}
fn option<'a>(options: &'a BTreeMap<String, String>, key: &str) -> Result<&'a str, Error> {
    options.get(key).map(String::as_str).ok_or_else(|| {
        Error::new(
            ErrorKind::Syntax,
            0..0,
            format!("required library option '{key}' is missing"),
        )
    })
}
/// A bare library name: `-l<name>` and `lib<name>.so` (versioned ones such
/// as `glib-2.0` included), never a flag or a path.
fn link_name(n: &str) -> bool {
    n.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphanumeric() || *b == b'_')
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"_-.".contains(&b))
        && !n.contains("..")
}
#[cfg(any(not(vesper_port), test))]
pub(super) fn header_reference(n: &str) -> bool {
    !n.is_empty()
        && n.split('/').all(|part| {
            !part.is_empty()
                && part != "."
                && part != ".."
                && part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_.-".contains(&b))
        })
}
pub(super) fn header(n: &str) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port::header_valid(n)
    }
    #[cfg(not(vesper_port))]
    {
        header_reference(n)
    }
}
fn pkg_config(n: &str) -> bool {
    let Some((name, version)) = n.split_once(' ') else {
        return false;
    };
    if !link_name(name) {
        return false;
    }
    let version = version.strip_prefix(['=', '^', '~']).unwrap_or("");
    let components: Vec<_> = version.split('.').collect();
    components.len() == PKG_CONFIG_VERSION_COMPONENTS
        && components.iter().all(|n| {
            !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()) && n.parse::<u32>().is_ok()
        })
}
pub(super) fn parse(source: &str, limits: Limits) -> Result<LibraryDescriptor, Error> {
    let mut p = Parser {
        tokens: lex(source, limits)?,
        at: 0,
        limits,
    };
    p.keyword("sys")?;
    p.keyword("library")?;
    let name = p.word()?;
    p.expect(b'(')?;
    let mut options = BTreeMap::new();
    while !p.eat(b')') {
        let key = p.word()?;
        if !matches!(
            key.as_str(),
            "target" | "abi" | "link" | "name" | "artifact" | "header" | "pkg_config"
        ) {
            return Err(p.error(ErrorKind::Unsupported, "unsupported library option"));
        }
        p.expect(b'=')?;
        let value = p.text()?;
        if options.insert(key, value).is_some() {
            return Err(p.error(ErrorKind::Duplicate, "duplicate library option"));
        }
        if !p.eat(b',') {
            p.expect(b')')?;
            break;
        }
    }
    let target = match option(&options, "target")? {
        TRIPLE_LINUX_X86_64 => Target::LinuxX86_64,
        TRIPLE_LINUX_AARCH64 => Target::LinuxAarch64,
        TRIPLE_DARWIN_AARCH64 => Target::DarwinAarch64,
        TRIPLE_WINDOWS_X86_64 => Target::WindowsX86_64,
        TRIPLE_LINUX_RISCV64 => Target::LinuxRiscv64,
        _ => return Err(p.error(ErrorKind::Target, "unsupported explicit target triple")),
    };
    if option(&options, "abi")? != target.convention().name() {
        return Err(p.error(
            ErrorKind::Target,
            "calling convention does not match explicit target",
        ));
    }
    let mode = match option(&options, "link")? {
        "static" => LinkMode::Static,
        "dynamic" => LinkMode::Dynamic,
        _ => return Err(p.error(ErrorKind::Link, "link must be static or dynamic")),
    };
    let library_name = option(&options, "name")?;
    if !link_name(library_name) {
        return Err(p.error(
            ErrorKind::Link,
            "link name must be a bare library name, never flags/paths",
        ));
    }
    if options.get("header").is_some_and(|s| !header(s)) {
        return Err(p.error(
            ErrorKind::Link,
            "header must be a normalized relative include path",
        ));
    }
    if options.get("pkg_config").is_some_and(|s| !pkg_config(s)) {
        return Err(p.error(
            ErrorKind::Link,
            "pkg_config must be 'name =A.B.C', 'name ^A.B.C', or 'name ~A.B.C'",
        ));
    }
    let digest = option(&options, "artifact")?
        .strip_prefix(BLAKE3_DIGEST_PREFIX)
        .ok_or_else(|| {
            p.error(
                ErrorKind::Link,
                "artifact requires blake3: plus 64 lowercase hex digits",
            )
        })?;
    if digest.len() != blake3::OUT_LEN * HEX_DIGITS_PER_BYTE
        || !digest
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(p.error(ErrorKind::Link, "invalid canonical artifact digest"));
    }
    let mut artifact_blake3 = [0u8; blake3::OUT_LEN];
    for (i, b) in artifact_blake3.iter_mut().enumerate() {
        let hex = i * HEX_DIGITS_PER_BYTE;
        *b = u8::from_str_radix(&digest[hex..hex + HEX_DIGITS_PER_BYTE], HEX_RADIX)
            .expect("checked hex");
    }
    let link = LinkDescriptor {
        mode,
        name: library_name.into(),
        artifact_blake3,
        header: options.get("header").cloned(),
        pkg_config: options.get("pkg_config").cloned(),
    };
    p.expect(b'{')?;
    let mut enums = vec![];
    let mut raw_structs = vec![];
    let mut raw_functions = vec![];
    let mut extern_types: Vec<ExternTypeDescriptor> = vec![];
    let mut consts = vec![];
    while !p.eat(b'}') {
        let mut active = true;
        let mut link_name = None;
        while matches!(p.peek_punct(0), Some(b'#' | b'@')) {
            if p.peek_punct(0) == Some(b'@') && p.peek_word(1) == Some("cfg") {
                active &= p.cfg_attribute(target)?;
            } else if link_name.replace(p.link_attribute()?).is_some() {
                return Err(p.error(ErrorKind::Duplicate, "duplicate link_name attribute"));
            }
        }
        if link_name.is_some() && !p.is_word("fn") {
            return Err(p.error(
                ErrorKind::Syntax,
                "link_name applies to the `fn` that follows it",
            ));
        }
        if p.is_word("wire") {
            if active && raw_structs.len() >= limits.wire_structs {
                return Err(p.error(ErrorKind::Limit, "wire struct declaration budget exceeded"));
            }
            let declaration = p.wire_struct()?;
            if active {
                raw_structs.push(declaration);
            }
        } else if p.is_word("enum") {
            if active && enums.len() >= limits.enums {
                return Err(p.error(ErrorKind::Limit, "enum declaration budget exceeded"));
            }
            let declaration = p.enumeration()?;
            if active {
                enums.push(declaration);
            }
        } else if p.is_word("const") {
            if active && consts.len() >= limits.variants {
                return Err(p.error(ErrorKind::Limit, "constant declaration budget exceeded"));
            }
            let declaration = p.constant()?;
            if active {
                consts.push(declaration);
            }
        } else if (p.is_word("linear") || p.is_word("affine")) && p.peek_word(1) == Some("extern") {
            if active && extern_types.len() >= limits.enums {
                return Err(p.error(ErrorKind::Limit, "extern type declaration budget exceeded"));
            }
            let declaration = p.extern_type()?;
            if active {
                extern_types.push(declaration);
            }
        } else if p.is_word("fn") || p.is_word("callback") {
            if active && raw_functions.len() >= limits.functions {
                return Err(p.error(ErrorKind::Limit, "function declaration budget exceeded"));
            }
            let keyword = if p.is_word("callback") {
                "callback"
            } else {
                "fn"
            };
            let mut f = p.function(keyword)?;
            f.link_name = link_name;
            if f.indirect && f.variadic.is_some() {
                return Err(p.error(ErrorKind::Unsupported, "a callback type cannot be variadic"));
            }
            if active {
                raw_functions.push(f);
            }
        } else {
            return Err(p.error(
                ErrorKind::Unsupported,
                "expected fn/callback/const/enum/wire struct/linear extern type/affine extern type; C structs and code are unsupported",
            ));
        }
    }
    if p.token().kind != TokenKind::Eof {
        return Err(p.error(ErrorKind::Syntax, "trailing declarations after library"));
    }
    if raw_functions.is_empty() && consts.is_empty() {
        return Err(p.error(
            ErrorKind::Type,
            "library must declare at least one function or constant",
        ));
    }
    unique(
        enums.iter().map(EnumDescriptor::name),
        "duplicate enum declaration",
    )?;
    unique(
        consts.iter().map(ConstDescriptor::name),
        "duplicate constant declaration",
    )?;
    consts.sort_by(|a, b| a.name().cmp(b.name()));
    unique(
        raw_functions.iter().map(|f| f.symbol.as_str()),
        "duplicate foreign symbol",
    )?;
    enums.sort_by(|a, b| a.name().cmp(b.name()));
    unique(
        extern_types.iter().map(ExternTypeDescriptor::name),
        "duplicate extern type declaration",
    )?;
    // Each `callback` declares a copyable handle type of its name: the C
    // function pointer.
    for f in raw_functions.iter().filter(|f| f.indirect) {
        extern_types.push(ExternTypeDescriptor {
            name: f.symbol.clone(),
            linearity: Linearity::Callback,
            drop: None,
            mapping: None,
        });
    }
    unique(
        extern_types.iter().map(ExternTypeDescriptor::name),
        "duplicate extern or callback type declaration",
    )?;
    extern_types.sort_by(|a, b| a.name.cmp(&b.name));
    for t in &extern_types {
        if enums.iter().any(|e| e.name() == t.name())
            || raw_structs.iter().any(|w| w.name == t.name())
        {
            return Err(Error::new(
                ErrorKind::Duplicate,
                0..0,
                format!(
                    "extern type `{}` collides with an enum or wire struct",
                    t.name()
                ),
            ));
        }
    }
    let wire_structs = compile_wire_structs(raw_structs, &enums, &consts)?;
    let mut functions = vec![];
    for f in raw_functions {
        let mut parameters = vec![];
        if f.indirect {
            reject_reserved_type(&f.symbol)?;
            // The call of a callback type takes the pointer first.
            let callee = extern_types
                .iter()
                .find(|t| t.name() == f.symbol)
                .expect("declared above");
            parameters.push(ParameterDescriptor {
                name: CALLEE.into(),
                ty: ParameterType::Handle {
                    handle: callee.clone(),
                    access: HandleAccess::In,
                },
            });
        }
        for (index, (name, ty)) in f.parameters.into_iter().enumerate() {
            if f.indirect && name == CALLEE {
                return Err(Error::new(
                    ErrorKind::Duplicate,
                    0..0,
                    format!("`{CALLEE}` names the pointer of callback `{}`", f.symbol),
                ));
            }
            let ty = match ty {
                RawParameterType::Value(t) => {
                    let t = resolve(t, &enums, &extern_types)?;
                    if let ValueType::Handle { handle, .. } = &t {
                        return Err(Error::new(
                            ErrorKind::Unsupported,
                            0..0,
                            format!(
                                "handle parameter `{name}: {}` needs a mode: in, inout or sink",
                                handle.name()
                            ),
                        ));
                    }
                    if matches!(t, ValueType::Unit | ValueType::Address { .. }) {
                        return Err(p.error(
                            ErrorKind::Unsupported,
                            "unit/raw-pointer parameters unsupported; use nocapture CSlice",
                        ));
                    }
                    ParameterType::Value(t)
                }
                RawParameterType::Handle {
                    handle,
                    span,
                    access,
                    pointer,
                } => match extern_types.iter().find(|t| t.name() == handle) {
                    Some(handle) => ParameterType::Handle {
                        handle: handle.clone(),
                        access,
                    },
                    None => {
                        return Err(pointer.unwrap_or_else(|| {
                            Error::new(
                                ErrorKind::Type,
                                span,
                                format!(
                                    "`sink {name}: {handle}` needs `{handle}` to be a linear or affine extern type"
                                ),
                            )
                        }));
                    }
                },
                RawParameterType::Slice {
                    element,
                    span,
                    access,
                    nullable,
                } => ParameterType::Slice {
                    element: resolve_pointee(
                        &element,
                        span,
                        "slice element",
                        &enums,
                        &wire_structs,
                    )?,
                    access,
                    nullable,
                },
                RawParameterType::Pointer {
                    pointee,
                    span,
                    access,
                    nullable,
                } => ParameterType::Pointer {
                    pointee: resolve_pointee(&pointee, span, "pointee", &enums, &wire_structs)?,
                    access,
                    nullable,
                },
                RawParameterType::CStr => ParameterType::CStr,
                RawParameterType::CWStr => ParameterType::CWStr,
                RawParameterType::CStrList => ParameterType::CStrList,
                RawParameterType::Function {
                    callback,
                    span,
                    retain,
                } => match extern_types
                    .iter()
                    .find(|t| t.name() == callback && t.linearity() == Linearity::Callback)
                {
                    Some(t) if !f.indirect => ParameterType::Function {
                        callback: t.clone(),
                        retain,
                    },
                    Some(_) => {
                        return Err(Error::new(
                            ErrorKind::Unsupported,
                            span,
                            format!(
                                "callback `{}` cannot take a function `{name}`; declare it on a `fn`",
                                f.symbol
                            ),
                        ));
                    }
                    None => {
                        return Err(Error::new(
                            ErrorKind::Unsupported,
                            span,
                            format!(
                                "`{} {name}: {callback}` needs a pointer mode (in, out or inout), or `{callback}` to be a callback type",
                                if retain { "retain" } else { "nocapture" }
                            ),
                        ));
                    }
                },
                RawParameterType::Pinned { element, access } => {
                    ParameterType::Pinned { element, access }
                }
            };
            // A variadic argument occupies one 8-byte slot on every target
            // (Apple arm64 passes them all on the stack), so it is declared
            // at its promoted, word-sized type.
            if f.variadic.is_some_and(|v| index >= v) {
                let word = match &ty {
                    ParameterType::Value(ValueType::Scalar(s)) => s.bits() == target.pointer_bits(),
                    ParameterType::Value(_) => false,
                    _ => true,
                };
                if !word {
                    return Err(Error::new(
                        ErrorKind::Unsupported,
                        0..0,
                        format!(
                            "variadic parameter `{name}` of `{}` must be word-sized: declare an `int` argument as i64 (C promotes it), or pass a pointer",
                            f.symbol
                        ),
                    ));
                }
            }
            // A callback's arguments are each one machine word, as C hands
            // them to (or takes them from) a function pointer.
            if f.indirect && matches!(ty, ParameterType::Slice { .. }) {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    0..0,
                    format!(
                        "parameter `{name}` of callback `{}` is a slice, which is two words; a callback takes word-sized carriers (integers, bool, enums, handles, pointers, CStr)",
                        f.symbol
                    ),
                ));
            }
            // A function pointer is a copyable word: lent `in`, never
            // replaced or consumed.
            if let ParameterType::Handle { handle, access } = &ty
                && handle.linearity() == Linearity::Callback
                && *access != HandleAccess::In
            {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    0..0,
                    format!(
                        "callback parameter `{name}: {}` is passed `in`; `{}` has no meaning for a function pointer",
                        handle.name(),
                        access.keyword()
                    ),
                ));
            }
            parameters.push(ParameterDescriptor { name, ty });
        }
        // A refused C string skips the call, so it must not take a handle
        // whose ownership the call would consume.
        if parameters
            .iter()
            .any(|p| matches!(p.ty, ParameterType::CStr | ParameterType::CWStr))
            && parameters.iter().any(|p| {
                matches!(
                    p.ty,
                    ParameterType::Handle {
                        access: HandleAccess::Sink,
                        ..
                    }
                )
            })
        {
            return Err(Error::new(
                ErrorKind::Unsupported,
                0..0,
                format!(
                    "`{}` takes both a CStr and a `sink` handle: a refused C string would skip the finalizer",
                    f.symbol
                ),
            ));
        }
        // LP64D spills a ninth float argument into an integer register, where
        // Cranelift puts it on the stack: the two disagree, so refuse it.
        if target.convention() == CallingConvention::Lp64d
            && parameters
                .iter()
                .filter(|p| matches!(p.ty, ParameterType::Value(ValueType::Float(_))))
                .count()
                > LP64D_FLOAT_ARGUMENT_REGISTERS
        {
            return Err(Error::new(
                ErrorKind::Unsupported,
                0..0,
                format!(
                    "`{}` takes more than {LP64D_FLOAT_ARGUMENT_REGISTERS} floating-point arguments, which the {} calling convention passes differently from the native backend",
                    f.symbol,
                    CallingConvention::Lp64d.name()
                ),
            ));
        }
        let result = resolve(f.result, &enums, &extern_types)?;
        let mapping_length = mapping_length(&f.symbol, &result, f.length, &parameters)?;
        functions.push(FunctionDescriptor {
            symbol: f.symbol,
            parameters,
            result,
            convention: target.convention(),
            errno: f.errno,
            variadic: f.variadic,
            mapping_length,
            link_name: f.link_name,
            indirect: f.indirect,
        });
    }
    functions.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    // A drop import takes exactly the handle, `sink`, and returns
    // `ForeignVal[Unit]`: dropping cannot fail or return anything.
    for t in &extern_types {
        let Some(symbol) = t.drop_import() else {
            continue;
        };
        let ok = functions.iter().find(|f| f.symbol == symbol).is_some_and(|f| {
            matches!(f.result, ValueType::Unit)
                && !f.errno
                && matches!(
                    f.parameters.as_slice(),
                    [p] if matches!(&p.ty, ParameterType::Handle { handle, access: HandleAccess::Sink } if handle.name() == t.name())
                )
        });
        if !ok {
            return Err(Error::new(
                ErrorKind::Type,
                0..0,
                format!(
                    "drop import `{symbol}` of `{}` must be declared as `fn {symbol}(sink h: {}) -> ForeignVal[Unit];`",
                    t.name(),
                    t.name()
                ),
            ));
        }
    }
    // A linear handle must have a way out: at least one finalizer.
    for t in &extern_types {
        let finalized = functions.iter().any(|f| {
            f.parameters.iter().any(|p| {
                matches!(&p.ty, ParameterType::Handle { handle, access: HandleAccess::Sink } if handle.name() == t.name())
            })
        });
        if t.linearity() == Linearity::Linear && !finalized {
            return Err(Error::new(
                ErrorKind::Type,
                0..0,
                format!(
                    "linear extern type `{}` has no finalizer: declare an import taking `sink h: {}`",
                    t.name(),
                    t.name()
                ),
            ));
        }
    }
    for c in &consts {
        if enums.iter().any(|e| e.name() == c.name())
            || wire_structs.iter().any(|w| w.name() == c.name())
            || extern_types.iter().any(|t| t.name() == c.name())
            || functions.iter().any(|f| f.symbol() == c.name())
        {
            return Err(Error::new(
                ErrorKind::Duplicate,
                0..0,
                format!(
                    "constant `{}` collides with another declaration in library",
                    c.name()
                ),
            ));
        }
    }
    let mut library = LibraryDescriptor {
        name,
        target,
        link,
        enums,
        wire_structs,
        extern_types,
        functions,
        consts,
        canonical: vec![],
        identity: DescriptorId([0; blake3::OUT_LEN]),
    };
    library.canonical = canonicalize(&library, limits.canonical_bytes)?;
    library.identity = DescriptorId(crate::blake3_digest(&library.canonical));
    Ok(library)
}

fn compile_wire_structs(
    raw: Vec<RawWireStruct>,
    enums: &[EnumDescriptor],
    consts: &[ConstDescriptor],
) -> Result<Vec<WireStructDescriptor>, Error> {
    unique(
        raw.iter().map(|w| w.name.as_str()),
        "duplicate wire struct declaration",
    )?;
    let mut declarations = Vec::with_capacity(raw.len());
    for w in raw {
        if enums.iter().any(|e| e.name() == w.name) {
            return Err(Error::new(
                ErrorKind::Duplicate,
                w.span.clone(),
                "wire struct name collides with an enum",
            ));
        }
        let mut fields = Vec::with_capacity(w.fields.len());
        for (name, ty) in w.fields {
            let ty = match ty {
                RawWireType::Fixed(ty) => ty,
                RawWireType::NamedLength {
                    name,
                    padding,
                    span,
                } => {
                    let index = consts
                        .binary_search_by(|c| c.name().cmp(&name))
                        .map_err(|_| {
                            Error::new(
                                ErrorKind::Type,
                                span.clone(),
                                format!("unknown wire array length constant `{name}`"),
                            )
                        })?;
                    wire_array_type(consts[index].value(), padding, span)?
                }
            };
            if let crate::WireType::Struct(n) = &ty
                && enums.iter().any(|e| e.name() == n)
            {
                return Err(Error::new(
                    ErrorKind::Unsupported,
                    w.span.clone(),
                    format!(
                        "field `{}` uses enum `{n}`; sparse enums do not admit every bit pattern",
                        name
                    ),
                ));
            }
            fields.push(crate::Field::new(name, ty));
        }
        declarations.push((crate::Declaration::new(w.name, fields), w.span));
    }
    let registry = crate::Registry::new(
        declarations
            .iter()
            .map(|(declaration, _)| declaration.clone()),
    )
    .map_err(|e| Error::new(ErrorKind::Duplicate, 0..0, e.to_string()))?;
    let mut out = vec![];
    for (declaration, span) in declarations {
        let layout = registry
            .compile(&declaration.name)
            .map_err(|e| Error::new(ErrorKind::Type, span.clone(), e.to_string()))?;
        if layout.size() > MAX_WIRE_STRUCT_BYTES {
            return Err(Error::new(
                ErrorKind::Limit,
                span,
                "wire struct pointee exceeds 1048576 bytes",
            ));
        }
        out.push(WireStructDescriptor {
            shared: Arc::new(WireStructData {
                declaration,
                layout,
            }),
        });
    }
    out.sort_by(|a, b| a.name().cmp(b.name()));
    Ok(out)
}
fn resolve_pointee(
    name: &str,
    span: Range<usize>,
    what: &str,
    enums: &[EnumDescriptor],
    structs: &[WireStructDescriptor],
) -> Result<Pointee, Error> {
    if let Some(s) = scalar(name) {
        return Ok(Pointee::Scalar(s));
    }
    if let Some(w) = structs.iter().find(|w| w.name() == name) {
        return Ok(Pointee::Struct(w.clone()));
    }
    let why = if name == "bool" || enums.iter().any(|e| e.name() == name) {
        format!(
            "{what} `{name}` does not admit every bit pattern foreign code may write; use its integer carrier"
        )
    } else if name == "Unit" {
        format!("void {what}s are opaque and unsupported")
    } else {
        format!("unknown {what} `{name}`; declare it as a wire struct")
    };
    Err(Error::new(ErrorKind::Type, span, why))
}
