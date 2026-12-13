//! Conservative source-interface compatibility for Vesper design §9.
//!
//! Inputs are resolved, trusted compiler exports, not arbitrary source syntax.
//! Unknown schema features, nominal types, or malformed binders never certify
//! compatibility. The checker describes caller witnesses; it does not claim to
//! synthesize and typecheck executable witness programs or prove contextual
//! equivalence of the Rust compiler.
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

mod release;
// `vesper-semver` forwards `compare`, `Projection::is_subset_of` and
// `check_release` to the Vesper port in vesper/ through src/port.rs. The seed
// package `vesper-semver-seed` (the compiler's copy) builds this file without
// the port, over the frozen Rust engine in seed/src/engine.
#[cfg(vesper_port)]
mod port;
// Generated and committed, but kept outside src/ so formatters, which
// check every file under src/, never reflow it (see the porting recipe).
#[cfg(vesper_port)]
#[rustfmt::skip]
#[path = "../port/binding.rs"]
mod port_binding;

/// Which build this is: `"vesper"` for the package `vesper-semver`, and
/// `"rust"` for the seed copy `vesper-semver-seed` that the compiler links.
pub const IMPLEMENTATION: &str = if cfg!(vesper_port) { "vesper" } else { "rust" };

/// Live sequence allocations of the Vesper port (for leak tests); always 0
/// in the Rust build.
#[doc(hidden)]
pub fn port_live_allocations() -> i64 {
    #[cfg(vesper_port)]
    return port_binding::live_allocations();
    #[cfg(not(vesper_port))]
    0
}

pub use release::{
    RELEASE_POLICY_VERSION, ReleaseBump, ReleaseIssue, ReleaseIssueCode, ReleaseReport,
    ReleaseVersionError, ReleaseVersionSide, check_release,
};

fn unique_map<'de, D, V>(deserializer: D) -> Result<BTreeMap<String, V>, D::Error>
where
    D: serde::Deserializer<'de>,
    V: Deserialize<'de>,
{
    struct MapVisitor<V>(std::marker::PhantomData<V>);
    impl<'de, V: Deserialize<'de>> serde::de::Visitor<'de> for MapVisitor<V> {
        type Value = BTreeMap<String, V>;
        fn expecting(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            f.write_str("a map without duplicate identities")
        }
        fn visit_map<M: serde::de::MapAccess<'de>>(
            self,
            mut map: M,
        ) -> Result<Self::Value, M::Error> {
            let mut result = BTreeMap::new();
            while let Some((key, value)) = map.next_entry::<String, V>()? {
                if result.insert(key.clone(), value).is_some() {
                    return Err(serde::de::Error::custom(format!(
                        "duplicate identity: {key}"
                    )));
                }
            }
            Ok(result)
        }
    }
    deserializer.deserialize_map(MapVisitor(std::marker::PhantomData))
}

pub const SCHEMA_VERSION: u32 = 1;
/// Version 2 uses `vesper.arith.checked/1`. Version 1 assumed wrapping integer
/// operators and cannot be certified compatible with a checked-arithmetic export.
pub const SEMANTICS_VERSION: u32 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mode {
    Copy,
    Affine,
    Linear,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Resumption {
    Affine,
    Linear,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Pass {
    In,
    Inout,
    Sink,
    Escrow,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Primitive {
    Unit,
    Never,
    Bool,
    U8,
    U32,
    U64,
    I64,
    F64,
    String,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Type {
    Primitive {
        name: Primitive,
    },
    /// The inclusive subset of i64 values between these constant bounds.
    I64Range {
        min: i64,
        max: i64,
    },
    /// The inclusive subset of u64 values between these constant bounds.
    U64Range {
        min: u64,
        max: u64,
    },
    Parameter {
        index: usize,
    },
    /// Nominal arguments are invariant until their declaration publishes a
    /// separately verified variance contract.
    Named {
        name: String,
        arguments: Vec<Type>,
    },
    Tuple {
        elements: Vec<Type>,
    },
    Function {
        signature: Box<Function>,
    },
    Unsupported {
        description: String,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Generic {
    Type {
        bound: Mode,
    },
    /// The minimum continuation guarantee of every row instantiation.
    Row {
        minimum_resumption: Resumption,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "selection", rename_all = "snake_case", deny_unknown_fields)]
pub enum Projection {
    All,
    /// A path selects its complete subtree. Use All for the full root;
    /// empty sets/paths/components are rejected as ambiguous interface data.
    Paths {
        paths: BTreeSet<Vec<String>>,
    },
}
impl Projection {
    pub fn is_subset_of(&self, old: &Self) -> bool {
        #[cfg(vesper_port)]
        return port::is_subset_of(self, old);
        #[cfg(not(vesper_port))]
        crate::engine::is_subset_of(self, old)
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Parameter {
    pub pass: Pass,
    pub ty: Type,
    pub projection: Projection,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Capability {
    /// Resolved, stable lexical binder identity, not a display-name wildcard.
    pub identity: String,
    pub effect: String,
    pub arguments: Vec<Type>,
    pub resumption: Resumption,
    /// Constant resource grade, when supplied by a resolved interface.
    /// None denotes an ungraded capability, not a zero ceiling.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ceiling: Option<u64>,
    /// Upper bounds are covariant; exact observations (such as timing) are invariant.
    #[serde(default, skip_serializing_if = "GradeRelation::is_upper_bound")]
    pub grade_relation: GradeRelation,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum GradeRelation {
    #[default]
    UpperBound,
    Exact,
}
impl GradeRelation {
    fn is_upper_bound(&self) -> bool {
        *self == Self::UpperBound
    }
}
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Effects {
    pub capabilities: Vec<Capability>,
    pub row_variables: BTreeSet<usize>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Function {
    /// Positional binders make generic names alpha-invariant.
    pub generics: Vec<Generic>,
    pub mode: Mode,
    pub parameters: Vec<Parameter>,
    pub result: Type,
    pub result_mode: Mode,
    pub effects: Effects,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "visibility", rename_all = "snake_case", deny_unknown_fields)]
pub enum Fields {
    Closed,
    Public {
        #[serde(deserialize_with = "unique_map")]
        fields: BTreeMap<String, Type>,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "declaration", rename_all = "snake_case", deny_unknown_fields)]
pub enum Declaration {
    Function {
        signature: Function,
    },
    Struct {
        generics: Vec<Generic>,
        mode: Mode,
        fields: Fields,
    },
    Enum {
        generics: Vec<Generic>,
        mode: Mode,
        open: bool,
        #[serde(deserialize_with = "unique_map")]
        variants: BTreeMap<String, Vec<Type>>,
    },
    Effect {
        generics: Vec<Generic>,
        sealed: bool,
        resumption: Resumption,
        #[serde(deserialize_with = "unique_map")]
        operations: BTreeMap<String, Function>,
    },
    Unsupported {
        description: String,
    },
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ExternalType {
    pub arity: usize,
    /// Conservative kind upper bound, already checked by the exporting compiler.
    pub mode: Mode,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Interface {
    pub schema_version: u32,
    pub semantics_version: u32,
    #[serde(deserialize_with = "unique_map")]
    pub exports: BTreeMap<String, Declaration>,
    #[serde(deserialize_with = "unique_map")]
    pub external_types: BTreeMap<String, ExternalType>,
}
impl Default for Interface {
    fn default() -> Self {
        Self {
            schema_version: SCHEMA_VERSION,
            semantics_version: SEMANTICS_VERSION,
            exports: BTreeMap::new(),
            external_types: BTreeMap::new(),
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Classification {
    Patch,
    Minor,
    Major,
    Unknown,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    Breaking,
    Unsupported,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Issue {
    pub path: String,
    pub rule: String,
    pub kind: IssueKind,
    pub message: String,
    /// Human-readable counterexample scenario, not checked Vesper source.
    pub caller_witness: String,
}
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReborrowAdapter {
    pub function_path: String,
    pub parameter: usize,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Report {
    pub classification: Classification,
    pub issues: Vec<Issue>,
    /// An inout→in change is source-compatible only with these explicit call
    /// adapters. This checker never silently assumes they exist.
    pub required_adapters: Vec<ReborrowAdapter>,
}
impl Report {
    pub fn is_compatible(&self) -> bool {
        matches!(
            self.classification,
            Classification::Patch | Classification::Minor
        ) && self.required_adapters.is_empty()
    }
}

pub fn compare(old: &Interface, new: &Interface) -> Report {
    #[cfg(vesper_port)]
    return port::compare(old, new);
    #[cfg(not(vesper_port))]
    crate::engine::compare(old, new)
}
