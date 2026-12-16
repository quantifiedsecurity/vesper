//! Rebuilds a [`LibraryDescriptor`] from its canonical bytes.
//!
//! The canonical encoding (`canonicalize` in the parent module) spells every
//! declaration a descriptor holds, so a library parsed elsewhere (the Vesper
//! `@vesper/vsys` parser) crosses back into this crate as those bytes. This
//! decoder is the inverse of `canonicalize`: it reads the same fields in the
//! same order, resolves names to the enums, extern types and wire structs
//! declared later in the stream, and derives what the bytes leave out (the
//! calling convention, wire struct layouts, the identity digest).
use super::{
    Access, CallingConvention, ConstDescriptor, EnumDescriptor, Error, ErrorKind,
    ExternTypeDescriptor, Float, FunctionDescriptor, HandleAccess, LibraryDescriptor, Linearity,
    LinkDescriptor, LinkMode, ParameterDescriptor, ParameterType, Pointee, PointerAccess, SCHEMA,
    Scalar, Target, ValueType, WireStructData, WireStructDescriptor,
};
use crate::{Declaration, Endian, Field, Integer, Registry, WireType};
use std::sync::Arc;

use super::{
    CANONICAL_ADDRESS, CANONICAL_BOOL, CANONICAL_BYTES, CANONICAL_CALLBACK_FUNCTION,
    CANONICAL_CALLBACKS, CANONICAL_CONSTS, CANONICAL_CSTR_LIST, CANONICAL_CSTR_PARAM,
    CANONICAL_CWSTR_PARAM, CANONICAL_DATA_MODEL, CANONICAL_DROP_IMPORTS, CANONICAL_DYNAMIC,
    CANONICAL_ENDIAN_BIG, CANONICAL_ENDIAN_LITTLE, CANONICAL_ENDIAN_NATIVE, CANONICAL_ENUM,
    CANONICAL_ERRNO, CANONICAL_EXTERN_HANDLE, CANONICAL_EXTERN_TYPES, CANONICAL_FLOAT,
    CANONICAL_HANDLE, CANONICAL_INTEGER, CANONICAL_LINK_NAME, CANONICAL_MAPPING_LENGTH,
    CANONICAL_MAPPINGS, CANONICAL_NONNULL_HANDLE, CANONICAL_NULLABLE_ADDRESS,
    CANONICAL_NULLABLE_CSTR, CANONICAL_NULLABLE_CWSTR, CANONICAL_NULLABLE_HANDLE, CANONICAL_PINNED,
    CANONICAL_POINTER, CANONICAL_RETAIN, CANONICAL_SIGNED, CANONICAL_SLICE, CANONICAL_SLICE_2,
    CANONICAL_SOME, CANONICAL_STATIC, CANONICAL_STRUCT, CANONICAL_UNIT, CANONICAL_VALUE,
    CANONICAL_VARIADIC, CANONICAL_WIRE_STRUCTS, CANONICAL_ZERO_PAD,
};

/// Bytes of a canonical `u16`, `u64` and `i128`-as-`u64` field.
const U16_BYTES: usize = 2;
const U64_BYTES: usize = 8;

fn malformed(why: &str) -> Error {
    Error::new(
        ErrorKind::Syntax,
        0..0,
        format!("malformed canonical descriptor: {why}"),
    )
}

struct Reader<'a> {
    bytes: &'a [u8],
    at: usize,
}

impl<'a> Reader<'a> {
    fn field(&mut self) -> Result<&'a [u8], Error> {
        let head = self
            .bytes
            .get(self.at..self.at + super::CANONICAL_LENGTH_BYTES)
            .ok_or_else(|| malformed("truncated length"))?;
        let length = u32::from_le_bytes(head.try_into().expect("four bytes")) as usize;
        let start = self.at + super::CANONICAL_LENGTH_BYTES;
        let body = self
            .bytes
            .get(start..start + length)
            .ok_or_else(|| malformed("truncated field"))?;
        self.at = start + length;
        Ok(body)
    }
    fn text(&mut self) -> Result<&'a str, Error> {
        std::str::from_utf8(self.field()?).map_err(|_| malformed("text is not UTF-8"))
    }
    fn owned(&mut self) -> Result<String, Error> {
        self.text().map(str::to_owned)
    }
    fn word(&mut self) -> Result<u64, Error> {
        let bytes = self.field()?;
        let array: [u8; U64_BYTES] = bytes.try_into().map_err(|_| malformed("bad count"))?;
        Ok(u64::from_le_bytes(array))
    }
    fn count(&mut self) -> Result<usize, Error> {
        usize::try_from(self.word()?).map_err(|_| malformed("count too large"))
    }
    /// The next text, left unread.
    fn peek(&self) -> Option<&'a str> {
        let mut ahead = Reader {
            bytes: self.bytes,
            at: self.at,
        };
        ahead.text().ok()
    }
    /// Consumes the next text when it is `tag`.
    fn eat(&mut self, tag: &str) -> Result<bool, Error> {
        if self.peek() == Some(tag) {
            self.text()?;
            Ok(true)
        } else {
            Ok(false)
        }
    }
    fn optional(&mut self) -> Result<Option<String>, Error> {
        if self.text()? == CANONICAL_SOME {
            self.owned().map(Some)
        } else {
            Ok(None)
        }
    }
}

fn scalar(name: &str) -> Result<Scalar, Error> {
    super::parser::scalar(name).ok_or_else(|| malformed("unknown scalar"))
}

#[derive(Debug)]
enum RawValue {
    Unit,
    Scalar(Scalar),
    Float(Float),
    Bool,
    Enum(String),
    Address { pointee: Scalar, nullable: bool },
    Handle { name: String, nullable: bool },
    NonNullHandle(String),
    CStr,
    CWStr,
}

#[derive(Debug)]
enum RawPointee {
    Scalar(Scalar),
    Struct(String),
}

#[derive(Debug)]
enum RawParameter {
    Value(RawValue),
    Slice {
        element: RawPointee,
        access: Access,
        nullable: bool,
    },
    Pointer {
        pointee: RawPointee,
        access: PointerAccess,
        nullable: bool,
    },
    Handle {
        name: String,
        access: HandleAccess,
    },
    CStr,
    CWStr,
    CStrList,
    Function {
        callback: String,
        retain: bool,
    },
    Pinned {
        element: Scalar,
        access: Access,
    },
}

struct RawFunction {
    symbol: String,
    parameters: Vec<(String, RawParameter)>,
    result: RawValue,
    mapping_length: Option<usize>,
    errno: bool,
    variadic: Option<usize>,
    link_name: Option<String>,
    indirect: bool,
}

fn access(r: &mut Reader) -> Result<Access, Error> {
    let word = r.text()?;
    [Access::In, Access::Inout]
        .into_iter()
        .find(|a| a.keyword() == word)
        .ok_or_else(|| malformed("unknown access"))
}

fn nullable(r: &mut Reader) -> Result<bool, Error> {
    match r.text()? {
        super::CANONICAL_OPTION => Ok(true),
        super::CANONICAL_NONNULL => Ok(false),
        _ => Err(malformed("unknown nullability")),
    }
}

fn pointee(r: &mut Reader) -> Result<RawPointee, Error> {
    match r.text()? {
        super::CANONICAL_SCALAR => Ok(RawPointee::Scalar(scalar(r.text()?)?)),
        super::CANONICAL_WIRE_STRUCT => Ok(RawPointee::Struct(r.owned()?)),
        _ => Err(malformed("unknown pointee")),
    }
}

fn value(r: &mut Reader) -> Result<RawValue, Error> {
    Ok(match r.text()? {
        CANONICAL_UNIT => RawValue::Unit,
        super::CANONICAL_SCALAR => RawValue::Scalar(scalar(r.text()?)?),
        CANONICAL_FLOAT => RawValue::Float(
            super::parser::float(r.text()?).ok_or_else(|| malformed("unknown float"))?,
        ),
        CANONICAL_BOOL => RawValue::Bool,
        CANONICAL_ENUM => RawValue::Enum(r.owned()?),
        tag @ (CANONICAL_ADDRESS | CANONICAL_NULLABLE_ADDRESS) => RawValue::Address {
            nullable: tag == CANONICAL_NULLABLE_ADDRESS,
            pointee: scalar(r.text()?)?,
        },
        tag @ (CANONICAL_HANDLE | CANONICAL_NULLABLE_HANDLE) => RawValue::Handle {
            nullable: tag == CANONICAL_NULLABLE_HANDLE,
            name: r.owned()?,
        },
        CANONICAL_NONNULL_HANDLE => RawValue::NonNullHandle(r.owned()?),
        CANONICAL_NULLABLE_CSTR => RawValue::CStr,
        CANONICAL_NULLABLE_CWSTR => RawValue::CWStr,
        _ => return Err(malformed("unknown value type")),
    })
}

fn parameter(r: &mut Reader) -> Result<RawParameter, Error> {
    Ok(match r.text()? {
        CANONICAL_VALUE => RawParameter::Value(value(r)?),
        CANONICAL_SLICE => RawParameter::Slice {
            access: access(r)?,
            element: RawPointee::Scalar(scalar(r.text()?)?),
            nullable: false,
        },
        CANONICAL_SLICE_2 => {
            let access = access(r)?;
            let nullable = nullable(r)?;
            RawParameter::Slice {
                element: pointee(r)?,
                access,
                nullable,
            }
        }
        CANONICAL_POINTER => {
            let word = r.text()?;
            let access = [PointerAccess::In, PointerAccess::Out, PointerAccess::Inout]
                .into_iter()
                .find(|a| a.keyword() == word)
                .ok_or_else(|| malformed("unknown pointer access"))?;
            let nullable = nullable(r)?;
            RawParameter::Pointer {
                pointee: pointee(r)?,
                access,
                nullable,
            }
        }
        CANONICAL_EXTERN_HANDLE => {
            let word = r.text()?;
            let access = [HandleAccess::In, HandleAccess::Inout, HandleAccess::Sink]
                .into_iter()
                .find(|a| a.keyword() == word)
                .ok_or_else(|| malformed("unknown handle access"))?;
            RawParameter::Handle {
                access,
                name: r.owned()?,
            }
        }
        CANONICAL_CSTR_PARAM => RawParameter::CStr,
        CANONICAL_CWSTR_PARAM => RawParameter::CWStr,
        CANONICAL_CSTR_LIST => RawParameter::CStrList,
        CANONICAL_CALLBACK_FUNCTION => {
            let retain = r.text()? == CANONICAL_RETAIN;
            RawParameter::Function {
                retain,
                callback: r.owned()?,
            }
        }
        CANONICAL_PINNED => {
            let access = access(r)?;
            RawParameter::Pinned {
                access,
                element: scalar(r.text()?)?,
            }
        }
        _ => return Err(malformed("unknown parameter type")),
    })
}

fn function(r: &mut Reader, indirect: bool) -> Result<RawFunction, Error> {
    let symbol = r.owned()?;
    let mut parameters = vec![];
    for _ in 0..r.count()? {
        let name = r.owned()?;
        parameters.push((name, parameter(r)?));
    }
    let result = value(r)?;
    let mapping_length = if r.eat(CANONICAL_MAPPING_LENGTH)? {
        Some(r.count()?)
    } else {
        None
    };
    let errno = r.eat(CANONICAL_ERRNO)?;
    let variadic = if r.eat(CANONICAL_VARIADIC)? {
        Some(r.count()?)
    } else {
        None
    };
    let link_name = if r.eat(CANONICAL_LINK_NAME)? {
        Some(r.owned()?)
    } else {
        None
    };
    Ok(RawFunction {
        symbol,
        parameters,
        result,
        mapping_length,
        errno,
        variadic,
        link_name,
        indirect,
    })
}

fn wire_type(r: &mut Reader) -> Result<WireType, Error> {
    Ok(match r.text()? {
        CANONICAL_INTEGER => {
            let signed = r.text()? == CANONICAL_SIGNED;
            let bytes: [u8; U16_BYTES] = r
                .field()?
                .try_into()
                .map_err(|_| malformed("bad integer width"))?;
            let endian = match r.text()? {
                CANONICAL_ENDIAN_NATIVE => Endian::Native,
                CANONICAL_ENDIAN_LITTLE => Endian::Little,
                CANONICAL_ENDIAN_BIG => Endian::Big,
                _ => return Err(malformed("unknown endianness")),
            };
            WireType::Integer(Integer {
                bits: u16::from_le_bytes(bytes),
                signed,
                endian,
            })
        }
        CANONICAL_BYTES => WireType::ByteArray(r.count()?),
        CANONICAL_ZERO_PAD => WireType::ZeroPad(r.count()?),
        CANONICAL_STRUCT => WireType::Struct(r.owned()?),
        _ => return Err(malformed("unknown wire field type")),
    })
}

/// The descriptors a resolved name may refer to.
struct Names<'a> {
    enums: &'a [EnumDescriptor],
    externs: &'a [ExternTypeDescriptor],
    structs: &'a [WireStructDescriptor],
}

impl Names<'_> {
    fn enumeration(&self, name: &str) -> Result<EnumDescriptor, Error> {
        self.enums
            .iter()
            .find(|e| e.name() == name)
            .cloned()
            .ok_or_else(|| malformed("unknown enum"))
    }
    fn extern_type(&self, name: &str) -> Result<ExternTypeDescriptor, Error> {
        self.externs
            .iter()
            .find(|t| t.name() == name)
            .cloned()
            .ok_or_else(|| malformed("unknown extern type"))
    }
    fn pointee(&self, raw: RawPointee) -> Result<Pointee, Error> {
        Ok(match raw {
            RawPointee::Scalar(s) => Pointee::Scalar(s),
            RawPointee::Struct(name) => Pointee::Struct(
                self.structs
                    .iter()
                    .find(|w| w.name() == name)
                    .cloned()
                    .ok_or_else(|| malformed("unknown wire struct"))?,
            ),
        })
    }
    fn value(&self, raw: RawValue) -> Result<ValueType, Error> {
        Ok(match raw {
            RawValue::Unit => ValueType::Unit,
            RawValue::Scalar(s) => ValueType::Scalar(s),
            RawValue::Float(f) => ValueType::Float(f),
            RawValue::Bool => ValueType::Bool,
            RawValue::Enum(name) => ValueType::Enum(self.enumeration(&name)?),
            RawValue::Address { pointee, nullable } => ValueType::Address { pointee, nullable },
            RawValue::Handle { name, nullable } => ValueType::Handle {
                handle: self.extern_type(&name)?,
                nullable,
            },
            RawValue::NonNullHandle(name) => ValueType::NonNullHandle {
                handle: self.extern_type(&name)?,
            },
            RawValue::CStr => ValueType::CStr,
            RawValue::CWStr => ValueType::CWStr,
        })
    }
    fn parameter(&self, raw: RawParameter) -> Result<ParameterType, Error> {
        Ok(match raw {
            RawParameter::Value(v) => ParameterType::Value(self.value(v)?),
            RawParameter::Slice {
                element,
                access,
                nullable,
            } => ParameterType::Slice {
                element: self.pointee(element)?,
                access,
                nullable,
            },
            RawParameter::Pointer {
                pointee,
                access,
                nullable,
            } => ParameterType::Pointer {
                pointee: self.pointee(pointee)?,
                access,
                nullable,
            },
            RawParameter::Handle { name, access } => ParameterType::Handle {
                handle: self.extern_type(&name)?,
                access,
            },
            RawParameter::CStr => ParameterType::CStr,
            RawParameter::CWStr => ParameterType::CWStr,
            RawParameter::CStrList => ParameterType::CStrList,
            RawParameter::Function { callback, retain } => ParameterType::Function {
                callback: self.extern_type(&callback)?,
                retain,
            },
            RawParameter::Pinned { element, access } => ParameterType::Pinned { element, access },
        })
    }
}

/// Reads one library from the bytes `canonicalize` wrote.
pub(super) fn library(bytes: &[u8]) -> Result<LibraryDescriptor, Error> {
    let mut r = Reader { bytes, at: 0 };
    if r.text()? != SCHEMA {
        return Err(malformed("unknown schema"));
    }
    let name = r.owned()?;
    let target = match r.text()? {
        super::TRIPLE_LINUX_X86_64 => Target::LinuxX86_64,
        super::TRIPLE_LINUX_AARCH64 => Target::LinuxAarch64,
        super::TRIPLE_DARWIN_AARCH64 => Target::DarwinAarch64,
        super::TRIPLE_WINDOWS_X86_64 => Target::WindowsX86_64,
        super::TRIPLE_LINUX_RISCV64 => Target::LinuxRiscv64,
        _ => return Err(malformed("unknown target")),
    };
    let convention: CallingConvention = target.convention();
    if r.text()? != convention.name() || r.text()? != CANONICAL_DATA_MODEL {
        return Err(malformed("target model mismatch"));
    }
    let mode = match r.text()? {
        CANONICAL_STATIC => LinkMode::Static,
        CANONICAL_DYNAMIC => LinkMode::Dynamic,
        _ => return Err(malformed("unknown link mode")),
    };
    let link_name = r.owned()?;
    let artifact_blake3 = r
        .field()?
        .try_into()
        .map_err(|_| malformed("bad artifact digest"))?;
    let header = r.optional()?;
    let pkg_config = r.optional()?;
    let link = LinkDescriptor {
        mode,
        name: link_name,
        artifact_blake3,
        header,
        pkg_config,
    };
    let mut enums = vec![];
    for _ in 0..r.count()? {
        let name = r.owned()?;
        let scalar = scalar(r.text()?)?;
        let mut variants = vec![];
        for _ in 0..r.count()? {
            let variant = r.owned()?;
            variants.push((variant, r.word()?));
        }
        enums.push(EnumDescriptor::new(name, scalar, variants));
    }
    let mut raw_functions = vec![];
    for _ in 0..r.count()? {
        raw_functions.push(function(&mut r, false)?);
    }
    if r.eat(CANONICAL_CALLBACKS)? {
        for _ in 0..r.count()? {
            raw_functions.push(function(&mut r, true)?);
        }
    }
    let mut declarations = vec![];
    if r.eat(CANONICAL_WIRE_STRUCTS)? {
        for _ in 0..r.count()? {
            let name = r.owned()?;
            // The size and alignment are recomputed by the layout compiler.
            r.word()?;
            r.word()?;
            let mut fields = vec![];
            for _ in 0..r.count()? {
                let field = r.owned()?;
                fields.push(Field::new(field, wire_type(&mut r)?));
            }
            declarations.push(Declaration::new(name, fields));
        }
    }
    let registry = Registry::new(declarations.iter().cloned())
        .map_err(|e| Error::new(ErrorKind::Duplicate, 0..0, e.to_string()))?;
    let mut wire_structs = vec![];
    for declaration in declarations {
        let layout = registry
            .compile(&declaration.name)
            .map_err(|e| Error::new(ErrorKind::Type, 0..0, e.to_string()))?;
        wire_structs.push(WireStructDescriptor {
            shared: Arc::new(WireStructData {
                declaration,
                layout,
            }),
        });
    }
    // Plain extern types come as written; each callback type is spelled by its
    // call, so its extern type is made from the callback's name.
    let mut plain: Vec<(String, Linearity)> = vec![];
    if r.eat(CANONICAL_EXTERN_TYPES)? {
        for _ in 0..r.count()? {
            let name = r.owned()?;
            let word = r.text()?;
            let linearity = [Linearity::Affine, Linearity::Linear]
                .into_iter()
                .find(|l| l.keyword() == word)
                .ok_or_else(|| malformed("unknown linearity"))?;
            plain.push((name, linearity));
        }
    }
    let mut drops: Vec<Option<String>> = vec![None; plain.len()];
    if r.eat(CANONICAL_DROP_IMPORTS)? {
        for slot in &mut drops {
            let symbol = r.owned()?;
            *slot = (!symbol.is_empty()).then_some(symbol);
        }
    }
    let mut extern_types: Vec<ExternTypeDescriptor> = plain
        .into_iter()
        .zip(drops)
        .map(|((name, linearity), drop)| ExternTypeDescriptor {
            name,
            linearity,
            drop,
            mapping: None,
        })
        .collect();
    for f in raw_functions.iter().filter(|f| f.indirect) {
        extern_types.push(ExternTypeDescriptor {
            name: f.symbol.clone(),
            linearity: Linearity::Callback,
            drop: None,
            mapping: None,
        });
    }
    extern_types.sort_by(|a, b| a.name.cmp(&b.name));
    if r.eat(CANONICAL_MAPPINGS)? {
        for t in &mut extern_types {
            let element = r.text()?;
            t.mapping = if element.is_empty() {
                None
            } else {
                Some(scalar(element)?)
            };
        }
    }
    let mut consts = vec![];
    if r.eat(CANONICAL_CONSTS)? {
        for _ in 0..r.count()? {
            let name = r.owned()?;
            let scalar = scalar(r.text()?)?;
            let value = r
                .text()?
                .parse::<i128>()
                .map_err(|_| malformed("bad constant"))?;
            consts.push(ConstDescriptor {
                name,
                scalar,
                value,
            });
        }
    }
    if r.at != bytes.len() {
        return Err(malformed("trailing bytes"));
    }
    let names = Names {
        enums: &enums,
        externs: &extern_types,
        structs: &wire_structs,
    };
    let mut functions = vec![];
    for f in raw_functions {
        let mut parameters = vec![];
        for (name, ty) in f.parameters {
            parameters.push(ParameterDescriptor {
                name,
                ty: names.parameter(ty)?,
            });
        }
        functions.push(FunctionDescriptor {
            symbol: f.symbol,
            parameters,
            result: names.value(f.result)?,
            convention,
            errno: f.errno,
            variadic: f.variadic,
            link_name: f.link_name,
            indirect: f.indirect,
            mapping_length: f.mapping_length,
        });
    }
    functions.sort_by(|a, b| a.symbol.cmp(&b.symbol));
    let identity = super::DescriptorId(crate::blake3_digest(bytes));
    Ok(LibraryDescriptor {
        name,
        target,
        link,
        enums,
        wire_structs,
        extern_types,
        functions,
        consts,
        canonical: bytes.to_vec(),
        identity,
    })
}

/// The `.vsys` libraries the differentials run on: the crate's own corpus
/// (`tests/vsys-corpus`, always present), plus every library in the repository
/// when the whole checkout is visible.
#[cfg(test)]
mod corpus {
    use super::Target;
    use std::path::{Path, PathBuf};

    /// Libraries the crate's corpus must hold.
    pub(super) const MIN_CORPUS: usize = 50;
    const TARGETS: [Target; 5] = [
        Target::LinuxX86_64,
        Target::LinuxAarch64,
        Target::DarwinAarch64,
        Target::WindowsX86_64,
        Target::LinuxRiscv64,
    ];
    /// Directories a search never enters.
    const SKIPPED: [&str; 3] = ["target", ".git", "node_modules"];
    const CORPUS_DIR: &str = "tests/vsys-corpus";
    /// The repository root, two levels above the crate.
    const REPOSITORY: &str = "../..";
    const REPOSITORY_MARKER: &str = "packages";

    fn find(dir: &Path, found: &mut Vec<PathBuf>) {
        let Ok(entries) = std::fs::read_dir(dir) else {
            return;
        };
        let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
        paths.sort();
        for path in paths {
            if path.is_dir() {
                let skipped = path
                    .file_name()
                    .is_some_and(|n| SKIPPED.iter().any(|s| n == *s));
                if !skipped {
                    find(&path, found);
                }
            } else if path.extension().is_some_and(|e| e == "vsys") {
                found.push(path);
            }
        }
    }

    /// Every library of the corpus, as `(name, source)` with each package
    /// template's target left open (`@TARGET@`, `@ABI@`).
    pub(super) fn templates() -> (usize, Vec<(String, String)>) {
        let crate_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut own = vec![];
        find(&crate_dir.join(CORPUS_DIR), &mut own);
        let mut all = own.clone();
        let repository = crate_dir.join(REPOSITORY);
        if repository.join(REPOSITORY_MARKER).is_dir() {
            find(&repository, &mut all);
            // The crate's own copies are already in `all` by path: no repeats.
            all.dedup();
        }
        let libraries = all
            .iter()
            .map(|path| {
                (
                    path.display().to_string(),
                    std::fs::read_to_string(path).expect("a readable library"),
                )
            })
            .collect();
        (own.len(), libraries)
    }

    /// Each template written out for every target.
    pub(super) fn libraries() -> (usize, Vec<(String, String)>) {
        let (own, templates) = templates();
        let mut out = vec![];
        for (name, source) in templates {
            for target in TARGETS {
                out.push((
                    name.clone(),
                    source
                        .replace("@TARGET@", target.triple())
                        .replace("@ABI@", target.convention().name()),
                ));
            }
        }
        (own, out)
    }
}

#[cfg(test)]
mod tests {
    use super::corpus::{MIN_CORPUS, libraries};
    use super::*;
    use crate::sys::{Limits, parse_reference as parse};

    /// Every `.vsys` library of the corpus decodes back to exactly the
    /// descriptor the Rust parser built from it.
    #[test]
    fn canonical_bytes_decode_to_the_parsed_descriptor() {
        let (own, libraries) = libraries();
        assert!(
            own >= MIN_CORPUS,
            "the crate's corpus holds {own} libraries"
        );
        let (mut decoded, mut differences) = (0u64, 0u64);
        for (name, text) in libraries {
            let Ok(reference) = parse(&text, Limits::default()) else {
                continue;
            };
            decoded += 1;
            match library(reference.canonical_bytes()) {
                Ok(ours) if ours == reference => {}
                Ok(_) => {
                    differences += 1;
                    eprintln!("{name}: decoded descriptor differs");
                }
                Err(error) => {
                    differences += 1;
                    eprintln!("{name}: {error}");
                }
            }
        }
        println!("decode differential differences={differences} cases={decoded}");
        assert_eq!(differences, 0);
        assert!(decoded >= MIN_CORPUS as u64);
    }
}

/// The Vesper parser (`@vesper/vsys`) against the Rust parser: the same
/// libraries accepted and each decoding to the same descriptor.
#[cfg(all(test, vesper_port))]
mod port_differential {
    use super::corpus::{MIN_CORPUS, libraries};
    use super::*;
    use crate::port::{self, error_kind};
    use crate::sys::{Limits, parse_reference as parse};

    const LCG_MULTIPLIER: u64 = 6364136223846793005;
    const LCG_INCREMENT: u64 = 1442695040888963407;
    const LCG_SHIFT: u32 = 33;
    const SEED: u64 = 0x5eed;
    /// Damaged libraries tried on top of the corpus.
    const MUTATION_ROUNDS: u32 = 40_000;
    /// Kinds of damage `damage` applies.
    const DAMAGE_KINDS: usize = 6;
    /// Tokens spliced into a library to break it.
    const JUNK: [&str; 10] = [";", ",", "(", ")", "{", "}", "[", "]", "in ", "ForeignVal"];
    /// Words swapped in for a word of the library, so the damage is a
    /// well-formed token in the wrong place.
    const WORDS: [&str; 14] = [
        "u8",
        "u64",
        "i32",
        "usize",
        "Ptr",
        "nocapture",
        "sink",
        "wire",
        "enum",
        "const",
        "linear",
        "Unit",
        "bool",
        "CStr",
    ];
    /// Fields of `Limits`.
    const LIMIT_FIELDS: usize = 10;
    /// Lengths tried for each limit, lowest to highest.
    const LIMIT_STEPS: [usize; 7] = [1, 2, 3, 4, 8, 16, 64];

    struct Rng(u64);
    impl Rng {
        fn next(&mut self) -> u64 {
            self.0 = self
                .0
                .wrapping_mul(LCG_MULTIPLIER)
                .wrapping_add(LCG_INCREMENT);
            self.0 >> LCG_SHIFT
        }
        fn below(&mut self, n: usize) -> usize {
            (self.next() % n as u64) as usize
        }
    }

    /// A damaged copy of `text`: cut short, a character deleted or doubled,
    /// or a stray token spliced in. Every cut falls on a character boundary.
    fn damage(text: &str, rng: &mut Rng) -> String {
        let at = text.floor_char_boundary(rng.below(text.len()));
        let after = at + text[at..].chars().next().map_or(0, char::len_utf8);
        match rng.below(DAMAGE_KINDS) {
            0 => text[..at].to_string(),
            1 => format!("{}{}", &text[..at], &text[after..]),
            2 => format!("{}{}{}", &text[..at], &text[at..after], &text[at..]),
            4 => replace_word(text, at, WORDS[rng.below(WORDS.len())]),
            5 => replace_word(text, at, &rng.below(300).to_string()),
            _ => format!(
                "{}{}{}",
                &text[..at],
                JUNK[rng.below(JUNK.len())],
                &text[at..]
            ),
        }
    }

    /// `text` with the word (or number) at or after byte `at` replaced.
    fn replace_word(text: &str, at: usize, with: &str) -> String {
        let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
        let start = text[at..].find(is_word).map_or(text.len(), |i| at + i);
        let end = text[start..]
            .find(|c: char| !is_word(c))
            .map_or(text.len(), |i| start + i);
        format!("{}{}{}", &text[..start], with, &text[end..])
    }

    /// `limits` with the `field`th limit lowered to `to`.
    fn lowered(limits: Limits, field: usize, to: usize) -> Limits {
        let mut limits = limits;
        let slot = match field {
            0 => &mut limits.source_bytes,
            1 => &mut limits.tokens,
            2 => &mut limits.functions,
            3 => &mut limits.parameters,
            4 => &mut limits.enums,
            5 => &mut limits.variants,
            6 => &mut limits.string_bytes,
            7 => &mut limits.canonical_bytes,
            8 => &mut limits.wire_structs,
            _ => &mut limits.wire_fields,
        };
        *slot = (*slot).min(to);
        limits
    }

    /// The bytes the Vesper lexer takes as predicate punctuation of a refined
    /// scalar, which the Rust lexer refuses as an unsupported token.
    const REFINED_PUNCT: &[u8] = b"|!<>&";
    const UNSUPPORTED_TOKEN: &str = "unsupported token";
    const EXPECTED_IDENTIFIER: &str = "expected identifier";
    /// The brace that opens the predicate of a refined scalar.
    const REFINED_OPEN: u8 = b'{';

    /// Whether Rust refuses `text` at a byte only the refined syntax of
    /// `@vesper/vsys` admits: the Vesper parser is a superset there.
    fn refined_extension(text: &str, reference: &Error) -> bool {
        let at = reference.span.start;
        let byte = text.as_bytes().get(at).copied();
        let unsupported = reference.message.starts_with(UNSUPPORTED_TOKEN)
            && byte.is_some_and(|byte| REFINED_PUNCT.contains(&byte));
        // `ForeignVal[{ v: ... }]`: Rust wants a type name where the brace opens a predicate.
        let predicate = reference.message == EXPECTED_IDENTIFIER
            && byte == Some(REFINED_OPEN)
            && text
                .get(..at)
                .is_some_and(|before| before.trim_end().ends_with('['));
        unsupported || predicate
    }

    /// Compares both parsers on one source under `limits`; returns whether it
    /// was accepted.
    fn compare_with(text: &str, limits: Limits, differences: &mut u64, report: &str) -> bool {
        let reference = parse(text, limits);
        if let Err(reference) = &reference
            && refined_extension(text, reference)
        {
            return false;
        }
        let ours = port::parse_canonical(text, limits);
        match (reference, ours) {
            (Ok(reference), Ok(bytes)) => {
                match library(&bytes) {
                    Ok(decoded) if decoded == reference => {}
                    other => {
                        *differences += 1;
                        eprintln!("{report}: decoded differently: {:?}", other.err());
                    }
                }
                true
            }
            (Err(reference), Err(refusal)) => {
                let same = error_kind(refusal.kind) == Some(reference.kind)
                    && refusal.start == reference.span.start as u64
                    && refusal.end == reference.span.end as u64
                    && refusal.message == reference.message;
                if !same {
                    *differences += 1;
                    eprintln!(
                        "{report}: refused differently\n  rust:   {:?} {}..{} {}\n  vesper: {:?} {}..{} code {} {}",
                        reference.kind,
                        reference.span.start,
                        reference.span.end,
                        reference.message,
                        error_kind(refusal.kind),
                        refusal.start,
                        refusal.end,
                        refusal.code,
                        refusal.message,
                    );
                    if std::env::var("VSYS_GAP").is_ok() {
                        eprintln!(
                            "GAP\tkind={}\tspan={}\tcode={}\t{}\t{}",
                            error_kind(refusal.kind) == Some(reference.kind),
                            refusal.start == reference.span.start as u64
                                && refusal.end == reference.span.end as u64,
                            refusal.code,
                            reference.message,
                            refusal.message,
                        );
                    }
                }
                false
            }
            (Ok(_), Err(refusal)) => {
                *differences += 1;
                eprintln!("{report}: vesper refuses a valid library: {refusal:?}");
                false
            }
            (Err(reference), Ok(_)) => {
                *differences += 1;
                eprintln!("{report}: vesper accepts: {}", reference.message);
                false
            }
        }
    }

    fn compare(text: &str, differences: &mut u64, report: &str) -> bool {
        compare_with(text, Limits::default(), differences, report)
    }

    /// The name Rust gives a cycle in its message, and how many of the cycle cases must show it.
    const CYCLE_NAME: &str = "RecursiveStruct";
    const MIN_CYCLES: u64 = 9;

    /// ABBA windows: calls per window and window groups timed.
    const ABBA_WINDOW_CALLS: usize = 50;
    const ABBA_EPOCHS: usize = 12;

    fn window(f: impl Fn()) -> u64 {
        let start = std::time::Instant::now();
        for _ in 0..ABBA_WINDOW_CALLS {
            f();
        }
        (start.elapsed().as_nanos() as u64).max(1)
    }

    /// Parse time of the largest library the crate's corpus holds: the Rust
    /// parser against the Vesper one, in ABBA order.
    #[test]
    #[ignore = "timing; ABBA benchmark"]
    fn abba_vsys_parse() {
        let (_, libraries) = libraries();
        let text = libraries
            .iter()
            .map(|(_, text)| text)
            .filter(|text| parse(text, Limits::default()).is_ok())
            .max_by_key(|text| text.len())
            .expect("a valid library");
        let rust = || {
            std::hint::black_box(parse(std::hint::black_box(text), Limits::default()).unwrap());
        };
        let vesper = || {
            std::hint::black_box(
                crate::sys::parse(std::hint::black_box(text), Limits::default()).unwrap(),
            );
        };
        rust();
        vesper();
        let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
        for _ in 0..ABBA_EPOCHS {
            let (r1, v1, v2, r2) = (window(rust), window(vesper), window(vesper), window(rust));
            pairs.push(format!("{}:{}", r1 + r2, v1 + v2));
        }
        println!("flip-gate pairs vsys_parse {}", pairs.join(" "));
    }

    /// The digest the test libraries declare.
    const ARTIFACT_DIGEST: &str =
        "0000000000000000000000000000000000000000000000000000000000000000";

    /// A library with the wire structs `wires` and one function taking the
    /// first by pointer.
    fn with_wires(wires: &str, root: &str) -> String {
        format!(
            "sys library L (target = \"x86_64-unknown-linux-gnu\", abi = \"sysv64\", link = \"dynamic\", name = \"l\", artifact = \"blake3:{ARTIFACT_DIGEST}\") {{ {wires} fn f(nocapture out p: {root}) -> ForeignVal[Unit]; }}"
        )
    }

    /// Wire layout refusals: cycles (with and without a prefix leading in),
    /// a chain at the depth limit, unknown structs and oversized nests.
    #[test]
    fn the_vesper_parser_matches_on_wire_layout_cycles() {
        let mut sources = vec![
            with_wires("wire struct A { a: A }", "A"),
            with_wires("wire struct A { b: B } wire struct B { a: A }", "A"),
            with_wires(
                "wire struct R { a: A } wire struct A { b: B } wire struct B { a: A }",
                "R",
            ),
            with_wires(
                "wire struct R { x: u8, s: S, a: A } wire struct S { x: u8 } wire struct A { b: B } wire struct B { c: C } wire struct C { b: B }",
                "R",
            ),
            with_wires("wire struct A { b: Missing }", "A"),
        ];
        // A chain deeper than the layout compiler's depth limit, then the
        // same chain closed into a cycle.
        let chain = |depth: usize, close: bool| {
            let mut wires = String::new();
            for index in 0..depth {
                let next = if index + 1 < depth {
                    format!("W{}", index + 1)
                } else if close {
                    "W0".to_string()
                } else {
                    String::new()
                };
                if next.is_empty() {
                    wires.push_str(&format!("wire struct W{index} {{ x: u8 }} "));
                } else {
                    wires.push_str(&format!("wire struct W{index} {{ n: {next} }} "));
                }
            }
            with_wires(&wires, "W0")
        };
        // Two ownership errors at once: the drop import is refused first.
        sources.push(with_wires(
            "linear extern type A; affine extern type Z drop missing; wire struct B { x: u8 }",
            "B",
        ));
        // A reserved-looking name Rust does not reserve, and a mapping returned plainly.
        sources.push(with_wires(
            "const CWStr: u32 = 1; wire struct A { x: u8 }",
            "A",
        ));
        sources.push(with_wires(
            "linear extern mapping M[u8]; fn make() -> ForeignVal[M]; fn release(sink m: M); wire struct A { x: u8 }",
            "A",
        ));
        // Shared nested structs: each level holds two of the one below, so the
        // expansion outgrows the layout budget while every struct is small.
        for levels in [14, 15, 16, 17] {
            let mut wires = String::new();
            for level in (1..=levels).rev() {
                wires.push_str(&format!(
                    "wire struct W{level} {{ a: W{below}, b: W{below} }} ",
                    below = level - 1
                ));
            }
            wires.push_str("wire struct W0 { x: u8 }");
            sources.push(with_wires(&wires, &format!("W{levels}")));
        }
        for depth in [2, 3, 7, 40, 63] {
            sources.push(chain(depth, true));
            sources.push(chain(depth, false));
        }
        let (mut differences, mut cases, mut cycles) = (0u64, 0u64, 0u64);
        for (index, text) in sources.iter().enumerate() {
            cases += 1;
            compare(text, &mut differences, &format!("layout case {index}"));
            cycles += u64::from(
                parse(text, Limits::default())
                    .is_err_and(|error| error.message.contains(CYCLE_NAME)),
            );
        }
        assert!(cycles >= MIN_CYCLES, "{cycles} cycles refused");
        println!("flip-gate differential differences={differences} cases={cases}");
        assert_eq!(differences, 0, "the layout refusals differ");
    }

    #[test]
    fn the_vesper_parser_matches_the_rust_parser() {
        let (own, originals) = libraries();
        assert!(
            own >= MIN_CORPUS,
            "the crate's corpus holds {own} libraries"
        );
        let (mut cases, mut accepted, mut differences) = (0u64, 0u64, 0u64);
        for (name, text) in &originals {
            cases += 1;
            accepted += u64::from(compare(text, &mut differences, name));
        }
        let mut rng = Rng(SEED);
        let valid: Vec<&String> = originals
            .iter()
            .filter(|(_, t)| parse(t, Limits::default()).is_ok())
            .map(|(_, t)| t)
            .collect();
        assert!(valid.len() >= MIN_CORPUS, "{} valid libraries", valid.len());
        for round in 0..MUTATION_ROUNDS {
            let damaged = damage(valid[rng.below(valid.len())], &mut rng);
            cases += 1;
            let report = format!("mutation {round}");
            accepted += u64::from(compare(&damaged, &mut differences, &report));
        }
        for (name, text) in &originals {
            for field in 0..LIMIT_FIELDS {
                for step in LIMIT_STEPS {
                    cases += 1;
                    let limits = lowered(Limits::default(), field, step);
                    let report = format!("{name} with limit {field} at {step}");
                    accepted += u64::from(compare_with(text, limits, &mut differences, &report));
                }
            }
        }
        println!("flip-gate differential differences={differences} cases={cases}");
        println!("accepted {accepted}");
        assert_eq!(
            differences, 0,
            "the Vesper parser differs from the Rust parser"
        );
    }
}
