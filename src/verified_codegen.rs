//! A direct code generator with Lean models for scalar instruction selection
//! and control flow (design §42.1 pillar 3b, §7): checked Place IR to machine code with
//! no Cranelift in the path.
//!
//! The pipeline has three explicit stages:
//!
//! 1. **Lowering** (`lower.rs`): the functions reachable from the entry are
//!    planned, every value of the supported subset is flattened into 64-bit
//!    words, and each Place IR instruction becomes rows of the slot IR
//!    [`Lir`]. Everything outside the subset is a typed
//!    [`VerifiedError::Unsupported`], including a wildcard arm for IR
//!    operations this backend does not know.
//! 2. **Instruction selection** ([`select`]): a total function from one slot
//!    IR row to a fixed sequence of abstract target instructions [`M`]. Every
//!    row kind has a Lean counterpart in `lean/VerifiedCodegen.lean`, which
//!    proves that each data row preserves the modelled state relation
//!    (forward simulation). [`table_listing`] prints the table in the text
//!    format the Lean file prints, so the tests check the two agree.
//!    `lean/CodegenComposition.lean` composes this simulation across finite
//!    straight-line row streams, including aborts, under semantic operand
//!    preconditions for every reachable row. It does not verify Rust lowering
//!    or establish those preconditions for compiler output. `CodegenControlFlow`
//!    additionally checks abstract branches, jumps, halts and loop divergence
//!    under an explicit program invariant and label resolver. Physical control
//!    addresses and calling conventions remain outside those proofs.
//!    `CodegenValidation` and `CodegenFlowValidation` provide executable Lean
//!    validators that establish the operand conditions and invariant for
//!    accepted model programs. [`certificate`] generates a per-row range
//!    certificate for every lowered function and checks it with a Rust
//!    mirror of `validateProgram` (differentially tested against Lean
//!    `#eval`) plus conservative, unproved rules for `Enter`, `Call` and
//!    `Return`. The outcome is [`Artifact::certificate`];
//!    [`Options::require_certificate`] refuses a rejected program before
//!    any code is selected.
//! 3. **Encoding** (`x86_64.rs`, `aarch64.rs`) of each abstract instruction
//!    to fixed bytes, and a container (`container.rs`): a static Linux ELF
//!    executable, or a Mach-O AArch64 object for the system linker.
//!
//! The supported subset is: `u8`, `u32`, `u64`, `i64`, `f64`, `bool` and `Unit`;
//! structs (after generic substitution) and tuples of them, passed as words
//! on the stack; checked `+ - * / %`, negation and compound assignment with
//! the `vesper.arith.checked/1` aborts; `wrapping_*`; comparisons; `!`;
//! `if`; direct calls including recursion, where a self call in tail
//! position is a loop; `inout` arguments (copy-in/copy-out); `let` with
//! irrefutable tuple and struct patterns. Functions may declare
//! `Fail[ArithOverflow]` and `Fail[RuntimeError]`: an abort exits the
//! process with [`EXIT_OVERFLOW`] or [`EXIT_DIVISION_BY_ZERO`]. Non-recursive
//! enums (generic ones after substitution) are a tag word followed by a
//! union payload as wide as the widest variant; `match` is a first-match
//! chain of word tests over tag, integer and `bool` literal, tuple, struct
//! and variant patterns, built only from existing slot-IR rows (`Const`,
//! `Compare`, `BranchZero`, `Jump`), so it needs no new rows in the Lean
//! table. `f64` values are their binary64 bit pattern in one word, with
//! IEEE-754 `+ - * /` (round to nearest, ties to even; no fast-math),
//! negation and ordered comparisons; their Lean rows are proved relative to
//! one shared binary64 semantics (Lean's `Float`), not against the hardware.
//! Abort-only `Fail[E]` (Milestone 7, `fail.rs`): `?`, `Fail::raise` and
//! non-resuming `handle Fail[E]` are structured early exits. A function
//! that may raise returns a status word before its result, callers test it
//! after each call, and implicit `ArithOverflow`/`RuntimeError` failures
//! that a handler catches are redirected by a trap scope ([`Lir::Scope`]).
//! Generic functions are monomorphized per instance (`mono.rs`). Region
//! blocks, `RegionBox[r, T]` handles and region-polymorphic functions
//! (`eff [r: Region]`, a hidden pointer-word parameter per capability) work
//! over a bump-allocated program heap with `vesper.region.accounting/1`
//! bounds (`box`, `get`, `set`, `used`; exhaustion exits with
//! [`EXIT_REGION`]); only the Linux ELF executable maps that heap. A
//! failure leaving a region block closes it.
//! Dynamic indexing of a tuple whose elements have one shape is a
//! first-match chain on the index; out of range raises
//! `RuntimeError::IndexOutOfBounds`. [`coverage`] lists every refusal of a
//! whole program rather than the first.
//! Resuming or stateful handlers and every other effect, `f32`, `f64`
//! remainder, strings, recursive enums, closures, vectors and region
//! watermarks and `take` are rejected.
//!
//! Values live in frame slots, never in registers across slot-IR rows: there
//! is no register allocator, so the code is slow but each row is local, which
//! is what the Lean proof relies on.
use crate::check::World;
use std::fmt;

mod aarch64;
mod asm;
pub mod certificate;
mod cli;
mod container;
mod coverage;
mod evidence;
mod fail;
mod lower;
mod machine;
pub(crate) mod mono;
mod riscv64;
mod x86_64;

pub use aarch64::encoding_listing as a64_encoding_listing;
pub use cli::build_command;
pub use coverage::{Coverage, FunctionCoverage, coverage, install_coverage_listing};
pub use machine::{
    ArithOp, BitOp, Cond, FIRST_FREE_LABEL, FloatOp, Kind, Label, Lir, Loc, M, Reg, Sign, Slot,
    TrapKind, WrapOp, select, table_listing, table_rows,
};
pub use riscv64::encoding_listing as rv64_encoding_listing;
pub use x86_64::encoding_listing as x64_encoding_listing;

/// The value of `vesper build --codegen` that selects this backend.
pub const CODEGEN: &str = "verified";
/// Version of the frame layout, calling convention and result protocol.
pub const ABI: &str = "vesper.verified-codegen/1";
/// Process exit status of an unhandled `Fail[ArithOverflow]`.
pub const EXIT_OVERFLOW: u8 = 101;
/// Process exit status of an unhandled division by zero.
pub const EXIT_DIVISION_BY_ZERO: u8 = 102;
/// Process exit status when an unreachable block is reached.
pub const EXIT_UNREACHABLE: u8 = 103;
/// Process exit status when a region bound or the program heap is exhausted.
pub const EXIT_REGION: u8 = 104;
/// Virtual address of the program heap that holds region payloads (a
/// zero-fill ELF segment, present only when the program uses regions).
pub const HEAP_BASE: u64 = 0x1000_0000;
/// Words of the program heap (512 MiB).
pub const HEAP_WORDS: u64 = 1 << 26;
/// Frame words per function (slots plus the outgoing call area). Keeps every
/// frame offset inside one AArch64 scaled 12-bit immediate.
pub const MAX_FRAME_WORDS: u32 = 4000;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Arch {
    X86_64,
    Aarch64,
    /// RV64I with the M extension (runs on RV64GC).
    Riscv64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Os {
    Linux,
    MacOs,
    Windows,
}
/// A supported target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    pub arch: Arch,
    pub os: Os,
}
impl Target {
    pub const X86_64_LINUX: Target = Target {
        arch: Arch::X86_64,
        os: Os::Linux,
    };
    pub const AARCH64_LINUX: Target = Target {
        arch: Arch::Aarch64,
        os: Os::Linux,
    };
    pub const AARCH64_MACOS: Target = Target {
        arch: Arch::Aarch64,
        os: Os::MacOs,
    };
    pub const RISCV64_LINUX: Target = Target {
        arch: Arch::Riscv64,
        os: Os::Linux,
    };
    pub const X86_64_WINDOWS: Target = Target {
        arch: Arch::X86_64,
        os: Os::Windows,
    };
    /// Parse a target triple.
    pub fn from_triple(triple: &str) -> Result<Self, VerifiedError> {
        let arch = if triple.starts_with("x86_64-") {
            Arch::X86_64
        } else if triple.starts_with("aarch64-") || triple.starts_with("arm64-") {
            Arch::Aarch64
        } else if triple.starts_with("riscv64") {
            Arch::Riscv64
        } else {
            return Err(VerifiedError::Target(format!(
                "unsupported target '{triple}' (x86_64, aarch64 or riscv64 Linux, aarch64 macOS)"
            )));
        };
        let os = if triple.contains("-linux") {
            Os::Linux
        } else if triple.contains("-apple-darwin") || triple.contains("-macos") {
            Os::MacOs
        } else if triple.contains("-windows") {
            Os::Windows
        } else {
            return Err(VerifiedError::Target(format!(
                "unsupported operating system in '{triple}'"
            )));
        };
        if arch != Arch::Aarch64 && os == Os::MacOs {
            return Err(VerifiedError::Target(format!(
                "{arch:?} macOS is not a verified-codegen target"
            )));
        }
        if arch != Arch::X86_64 && os == Os::Windows {
            return Err(VerifiedError::Target(format!(
                "{arch:?} Windows is not a verified-codegen target"
            )));
        }
        Ok(Self { arch, os })
    }
    /// The target of the machine running this code, if supported.
    pub fn host() -> Option<Self> {
        match (std::env::consts::ARCH, std::env::consts::OS) {
            ("x86_64", "linux") => Some(Self::X86_64_LINUX),
            ("aarch64", "linux") => Some(Self::AARCH64_LINUX),
            ("aarch64", "macos") => Some(Self::AARCH64_MACOS),
            ("riscv64", "linux") => Some(Self::RISCV64_LINUX),
            ("x86_64", "windows") => Some(Self::X86_64_WINDOWS),
            _ => None,
        }
    }
}

/// How the executable reports the entry's result.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ResultProtocol {
    /// Exit with the low byte of the first result word (as `vesper build`
    /// executables do); `Unit` exits 0.
    #[default]
    ExitStatus,
    /// Write every result word to stdout as 8 little-endian bytes, then exit
    /// 0. Used by the differential tests.
    Words,
}

#[derive(Clone, Copy, Debug)]
pub struct Options {
    pub target: Target,
    pub protocol: ResultProtocol,
    /// Run the Place IR optimizer first (as `vesper build` does by default).
    pub optimize: bool,
    pub max_functions: usize,
    pub max_rows: usize,
    /// Calls reach ±128 MiB on AArch64 (`bl`) and ±2 GiB elsewhere; a
    /// function's own branches must stay within ±1 MiB.
    pub max_code_bytes: usize,
    /// Refuse a program whose range certificate ([`certificate`]) is
    /// rejected. Off by default until the certificates track enum payload
    /// ranges per variant and non-returning calls; the outcome is always in
    /// [`Artifact::certificate`].
    pub require_certificate: bool,
}
impl Options {
    pub fn new(target: Target) -> Self {
        Self {
            target,
            protocol: ResultProtocol::ExitStatus,
            optimize: true,
            max_functions: 4096,
            max_rows: 1_000_000,
            max_code_bytes: 1 << 26,
            require_certificate: false,
        }
    }
}

/// A construct outside the supported subset.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Unsupported {
    Float,
    String,
    Enum,
    Match,
    Index,
    FunctionValue,
    Generic,
    Effect,
    ExternalFunction,
    StructuralEquality,
    Type,
    /// An IR operation this backend does not know.
    Operation,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum VerifiedError {
    Unsupported {
        construct: Unsupported,
        function: String,
        detail: String,
    },
    Entry(String),
    Target(String),
    Limit(String),
    /// The checked program or IR violates an invariant the backend relies on.
    Invalid(String),
}
impl VerifiedError {
    pub(crate) fn unsupported(
        construct: Unsupported,
        function: &str,
        detail: impl Into<String>,
    ) -> Self {
        Self::Unsupported {
            construct,
            function: function.to_owned(),
            detail: detail.into(),
        }
    }
}
impl fmt::Display for VerifiedError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unsupported {
                construct,
                function,
                detail,
            } => write!(
                f,
                "verified codegen: unsupported {construct:?} in '{function}': {detail}"
            ),
            Self::Entry(e) => write!(f, "verified codegen: entry: {e}"),
            Self::Target(e) => write!(f, "verified codegen: target: {e}"),
            Self::Limit(e) => write!(f, "verified codegen: limit: {e}"),
            Self::Invalid(e) => write!(f, "verified codegen: invalid input: {e}"),
        }
    }
}
impl std::error::Error for VerifiedError {}

/// What the output file is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Container {
    /// A static Linux executable (run it directly).
    ElfExecutable,
    /// A Mach-O object exporting `_main` (link it with `cc`).
    MachOObject,
    /// An x86-64 COFF object exporting the C `main`, with `.pdata`/`.xdata`
    /// unwind tables (link it with `link.exe`, see
    /// `native::windows::link_executable`).
    CoffObject,
}

#[derive(Clone, Debug)]
pub struct Artifact {
    pub target: Target,
    pub container: Container,
    pub bytes: Vec<u8>,
    /// Machine code only.
    pub code_len: usize,
    /// `(path, kind)` of each result word, in output order.
    pub result_words: Vec<(Vec<String>, Kind)>,
    /// The slot IR of every function, for inspection.
    pub lir: Vec<(String, Vec<Lir>)>,
    /// Number of abstract machine instructions emitted.
    pub machine_instructions: usize,
    /// The range certificate of `lir`, or why it was rejected.
    pub certificate: Result<certificate::Certificate, certificate::Rejection>,
}

/// Bytes of code after which the abort exits are repeated after the
/// current function (see `Asm::bind_copy`).
const EXIT_SPACING: usize = 256 * 1024;

/// The program [`compile`] lowers: `entry`'s world after IR lowering, the
/// optional `ir_opt` pass, monomorphization and evidence passing.
/// The entry checks, the Place IR and ir_opt: what monomorphization reads.
fn optimized(
    world: &World,
    entry: &str,
    options: &Options,
) -> Result<crate::ir::Program, VerifiedError> {
    let f = world
        .functions
        .get(entry)
        .ok_or_else(|| VerifiedError::Entry(format!("unknown entry function '{entry}'")))?;
    if !f.params.is_empty() {
        return Err(VerifiedError::Entry(format!(
            "entry '{entry}' must take no parameters"
        )));
    }
    let mut program = crate::ir::lower_world(world);
    if options.optimize {
        crate::ir_opt::optimize(world, &mut program).map_err(VerifiedError::Invalid)?;
    }
    Ok(program)
}

/// The instance limit of monomorphization.
fn max_instances(options: &Options) -> usize {
    options.max_functions.saturating_mul(4)
}

/// The program monomorphization reads and its result, for the Vesper
/// port's differential (#1886, part 4b).
#[doc(hidden)]
#[allow(clippy::type_complexity)]
pub fn mono_for_test(
    world: &World,
    entry: &str,
    options: &Options,
) -> Result<
    (
        crate::ir::Program,
        usize,
        Result<crate::ir::Program, VerifiedError>,
    ),
    VerifiedError,
> {
    let program = optimized(world, entry, options)?;
    let max = max_instances(options);
    let mono = mono::monomorphize(world, &program, entry, max);
    Ok((program, max, mono))
}

/// What the front half of `compile` (monomorphization, evidence passing
/// and lowering) gives for one program, for the Vesper port's
/// differential (#1886, part 4b).
#[doc(hidden)]
pub struct FrontOutcome {
    pub lowered: Result<Lowered, VerifiedError>,
}

/// The program after ir_opt, the instance limit and the front half's
/// outcome (or monomorphization's error; an evidence passing error is an
/// outcome).
#[doc(hidden)]
#[allow(clippy::type_complexity)]
pub fn front_for_test(
    world: &World,
    entry: &str,
    options: &Options,
) -> Result<
    (
        crate::ir::Program,
        usize,
        Result<FrontOutcome, VerifiedError>,
    ),
    VerifiedError,
> {
    let program = optimized(world, entry, options)?;
    let max = max_instances(options);
    let outcome = (|| {
        let mut mono = mono::monomorphize(world, &program, entry, max)?;
        let sites = match evidence::rewrite(world, &mut mono, &[entry.to_owned()], None) {
            Ok(sites) => sites,
            // Evidence passing refused the program.
            Err(e) => return Ok(FrontOutcome { lowered: Err(e) }),
        };
        let lowered = lower_program(world, &mono, entry, options, &sites).map(|(_, lir)| lir);
        Ok(FrontOutcome { lowered })
    })();
    Ok((program, max, outcome))
}

/// Monomorphization, evidence passing and lowering of an optimized
/// program (the timing half of the flip gate).
#[doc(hidden)]
pub fn front_timing_for_test(
    world: &World,
    program: &crate::ir::Program,
    entry: &str,
    options: &Options,
) -> Result<Lowered, VerifiedError> {
    let mut mono = mono::monomorphize(world, program, entry, max_instances(options))?;
    let sites = evidence::rewrite(world, &mut mono, &[entry.to_owned()], None)?;
    lower_program(world, &mono, entry, options, &sites).map(|(_, lir)| lir)
}

fn prepare(
    world: &World,
    entry: &str,
    options: &Options,
) -> Result<(crate::ir::Program, evidence::Sites), VerifiedError> {
    let program = optimized(world, entry, options)?;
    // One copy of every reachable function per instance the checker fixed.
    let mut program = mono::monomorphize(world, &program, entry, max_instances(options))?;
    // Tail-resumptive user-effect handlers by evidence passing.
    let sites = evidence::rewrite(world, &mut program, &[entry.to_owned()], None)?;
    Ok((program, sites))
}

/// The slot IR of every planned function, by name.
pub type Lowered = Vec<(String, Vec<Lir>)>;

/// The plan and the slot IR of every planned function of `program`.
fn lower_program(
    world: &World,
    program: &crate::ir::Program,
    entry: &str,
    options: &Options,
    sites: &evidence::Sites,
) -> Result<(lower::Plan, Lowered), VerifiedError> {
    let plan = lower::plan(world, program, entry, options.max_functions, sites)?;
    let mut next_label = plan
        .functions
        .last()
        .map(|f| f.label + 2)
        .unwrap_or(machine::FIRST_FREE_LABEL);
    let mut lir = vec![];
    let mut rows_total = 0usize;
    for index in 0..plan.functions.len() {
        let lowered = lower::function(
            world,
            program,
            &plan,
            index,
            &mut next_label,
            options.max_rows.saturating_sub(rows_total),
        )?;
        rows_total += lowered.rows.len();
        let _ = (lowered.slots, lowered.out_words);
        lir.push((plan.functions[index].name.clone(), lowered.rows));
    }
    Ok((plan, lir))
}

/// The lowering's input and result, for the Vesper port's differential
/// (tests/self_host_verified_codegen.rs): the program [`compile`] lowers,
/// whether evidence passing left handler sites in it, and the slot IR of
/// every planned function or the lowering's error.
#[doc(hidden)]
#[allow(clippy::type_complexity)]
pub fn lowering_for_test(
    world: &World,
    entry: &str,
    options: &Options,
) -> Result<
    (
        crate::ir::Program,
        bool,
        Result<Vec<(String, Vec<Lir>)>, VerifiedError>,
    ),
    VerifiedError,
> {
    let (program, sites) = prepare(world, entry, options)?;
    let lowered = lower_program(world, &program, entry, options, &sites).map(|(_, lir)| lir);
    let has_sites = !sites.escape.is_empty() || !sites.restore.is_empty();
    Ok((program, has_sites, lowered))
}

/// [`lower_program`] alone, for a program without handler sites (the
/// timing half of the Vesper port's flip gate).
#[doc(hidden)]
pub fn lower_for_test(
    world: &World,
    program: &crate::ir::Program,
    entry: &str,
    options: &Options,
) -> Result<Lowered, VerifiedError> {
    lower_program(world, program, entry, options, &evidence::Sites::default()).map(|(_, lir)| lir)
}

/// What a build writes: the container, its bytes and the machine-code
/// size (the part of [`Artifact`] that [`build_command`] reads).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Built {
    pub container: Container,
    pub bytes: Vec<u8>,
    pub code_len: usize,
}

/// The [`compile`] behind [`build_command`] (`vesper build --codegen
/// verified` and the driver's verified build step). The hybrid Stage 2
/// build installs the Vesper port's (#1886).
#[derive(Clone, Copy)]
pub struct VerifiedBuildTable {
    /// [`build`].
    pub build: fn(&World, &str, &Options) -> Result<Built, VerifiedError>,
}

/// The Rust implementation, the default [`VerifiedBuildTable`].
pub const RUST_VERIFIED_BUILD: VerifiedBuildTable = VerifiedBuildTable { build: rust_build };

static VERIFIED_BUILD: std::sync::OnceLock<VerifiedBuildTable> = std::sync::OnceLock::new();

/// Replace [`RUST_VERIFIED_BUILD`] for the rest of the process. Only the
/// first call takes effect; a later one returns its table back.
pub fn install_verified_build(table: VerifiedBuildTable) -> Result<(), VerifiedBuildTable> {
    VERIFIED_BUILD.set(table)
}

/// [`compile`]'s container, bytes and code size, from whatever is
/// installed.
pub fn build(world: &World, entry: &str, options: &Options) -> Result<Built, VerifiedError> {
    (VERIFIED_BUILD.get().unwrap_or(&RUST_VERIFIED_BUILD).build)(world, entry, options)
}

/// [`build`] in Rust, whatever is installed.
pub fn rust_build(world: &World, entry: &str, options: &Options) -> Result<Built, VerifiedError> {
    compile(world, entry, options).map(|a| Built {
        container: a.container,
        bytes: a.bytes,
        code_len: a.code_len,
    })
}

/// The program [`compile`] monomorphizes (after ir_opt) and its instance
/// limit: the input of the Vesper port.
pub fn optimized_program(
    world: &World,
    entry: &str,
    options: &Options,
) -> Result<(crate::ir::Program, usize), VerifiedError> {
    Ok((optimized(world, entry, options)?, max_instances(options)))
}

/// The container [`compile`] writes for `target`, if it is one.
pub fn container_of(target: Target) -> Option<Container> {
    match (target.arch, target.os) {
        (Arch::X86_64 | Arch::Aarch64 | Arch::Riscv64, Os::Linux) => Some(Container::ElfExecutable),
        (Arch::Aarch64, Os::MacOs) => Some(Container::MachOObject),
        (Arch::X86_64, Os::Windows) => Some(Container::CoffObject),
        _ => None,
    }
}

impl VerifiedError {
    /// The error whose display is `text` (the Vesper port's error text).
    /// Text in no error's form is `Invalid`.
    pub fn from_display(text: &str) -> Self {
        let Some(rest) = text.strip_prefix("verified codegen: ") else {
            return Self::Invalid(text.to_owned());
        };
        for (prefix, make) in [
            ("entry: ", Self::Entry as fn(String) -> Self),
            ("target: ", Self::Target),
            ("limit: ", Self::Limit),
            ("invalid input: ", Self::Invalid),
        ] {
            if let Some(e) = rest.strip_prefix(prefix) {
                return make(e.to_owned());
            }
        }
        if let Some(u) = rest.strip_prefix("unsupported ")
            && let Some((construct, f)) = u.split_once(" in '")
            && let Some((function, detail)) = f.split_once("': ")
            && let Some(construct) = Unsupported::from_debug(construct)
        {
            return Self::Unsupported {
                construct,
                function: function.to_owned(),
                detail: detail.to_owned(),
            };
        }
        Self::Invalid(text.to_owned())
    }
}

impl Unsupported {
    fn from_debug(name: &str) -> Option<Self> {
        use Unsupported::*;
        [
            Float,
            String,
            Enum,
            Match,
            Index,
            FunctionValue,
            Generic,
            Effect,
            ExternalFunction,
            StructuralEquality,
            Type,
            Operation,
        ]
        .into_iter()
        .find(|u| format!("{u:?}") == name)
    }
}

/// Compile `entry` (no parameters) and everything it reaches.
pub fn compile(world: &World, entry: &str, options: &Options) -> Result<Artifact, VerifiedError> {
    let (program, sites) = prepare(world, entry, options)?;
    compile_prepared(world, &program, &sites, entry, options)
}

fn compile_prepared(
    world: &World,
    program: &crate::ir::Program,
    sites: &evidence::Sites,
    entry: &str,
    options: &Options,
) -> Result<Artifact, VerifiedError> {
    let (plan, lir) = lower_program(world, program, entry, options, sites)?;
    let certificate = certificate::check(&lir);
    if let (true, Err(r)) = (options.require_certificate, &certificate) {
        return Err(VerifiedError::Invalid(r.to_string()));
    }
    let entry_plan = &plan.functions[0];
    // Region payloads live in the program heap, which only the ELF
    // container maps (a zero-fill segment at `HEAP_BASE`).
    let heap = lir
        .iter()
        .flat_map(|(_, rows)| rows)
        .any(|r| matches!(r, Lir::LoadPtr { .. } | Lir::StorePtr { .. }));
    if heap && options.target.os != Os::Linux {
        return Err(VerifiedError::Target(format!(
            "regions need the program heap, which only the Linux ELF executable maps (not {:?})",
            options.target.os
        )));
    }
    let result_words = entry_plan.result.0.clone();
    let mut a = asm::Asm::default();
    a.windows = options.target.os == Os::Windows;
    let mut windows_main = 0;
    if options.target.arch == Arch::Riscv64 && options.target.os != Os::Linux {
        return Err(VerifiedError::Target(
            "riscv64 is a Linux-only verified-codegen target".into(),
        ));
    }
    match options.target.arch {
        Arch::X86_64 if options.target.os == Os::Windows => {
            windows_main = x86_64::start_windows(
                &mut a,
                options.protocol,
                entry_plan.result.len(),
                entry_plan.label,
            )?;
        }
        Arch::X86_64 => x86_64::start(
            &mut a,
            options.target.os,
            options.protocol,
            entry_plan.result.len(),
            entry_plan.label,
        )?,
        Arch::Aarch64 => aarch64::start(
            &mut a,
            options.target.os,
            options.protocol,
            entry_plan.result.len(),
            entry_plan.label,
        )?,
        Arch::Riscv64 => riscv64::start(
            &mut a,
            options.protocol,
            entry_plan.result.len(),
            entry_plan.label,
        )?,
    }
    let mut machine_instructions = 0;
    for (_, rows) in &lir {
        let mut previous = None;
        for row in rows {
            for m in select(row) {
                // An adjacent frame-slot store leaves this register holding the
                // value the load would read. Labels and every other instruction
                // break adjacency.
                if matches!(
                    (previous, m),
                    (Some(M::St(Loc::Slot(dst), stored)), M::Ld(loaded, Loc::Slot(src)))
                        if src == dst && loaded == stored
                ) {
                    continue;
                }
                previous = Some(m);
                machine_instructions += 1;
                match options.target.arch {
                    Arch::X86_64 => x86_64::emit(&mut a, &m)?,
                    Arch::Aarch64 => aarch64::emit(&mut a, &m)?,
                    Arch::Riscv64 => riscv64::emit(&mut a, &m)?,
                }
            }
            if a.here() > options.max_code_bytes {
                return Err(VerifiedError::Limit(format!(
                    "more than {} bytes of code",
                    options.max_code_bytes
                )));
            }
        }
        // AArch64 conditional branches and RV64 `jal` reach ±1 MiB: repeat
        // the abort exits after a function that ends far from the last
        // copy. Every function then starts at most `EXIT_SPACING` past a
        // copy and, if it ends further than that, is followed by one, so a
        // trap branch in a function of `n` bytes travels at most
        // `max(EXIT_SPACING, (EXIT_SPACING + n) / 2)`: under 1 MiB for any
        // function the branches themselves can span.
        if a.here() - a.last_exits() > EXIT_SPACING {
            match options.target.arch {
                Arch::X86_64 => {}
                Arch::Aarch64 => aarch64::exits(&mut a, options.target.os),
                Arch::Riscv64 => riscv64::exits(&mut a),
            }
        }
    }
    let prologues = std::mem::take(&mut a.prologues);
    let externals = std::mem::take(&mut a.externals);
    let code = a.finish()?;
    let (container, bytes) = match options.target {
        Target {
            arch: Arch::X86_64,
            os: Os::Linux,
        } => (
            Container::ElfExecutable,
            container::elf_executable(container::EM_X86_64, &code, heap),
        ),
        Target {
            arch: Arch::Aarch64,
            os: Os::Linux,
        } => (
            Container::ElfExecutable,
            container::elf_executable(container::EM_AARCH64, &code, heap),
        ),
        Target {
            arch: Arch::Aarch64,
            os: Os::MacOs,
        } => (Container::MachOObject, container::macho_object(&code)),
        Target {
            arch: Arch::Riscv64,
            os: Os::Linux,
        } => (
            Container::ElfExecutable,
            container::elf_executable(container::EM_RISCV, &code, heap),
        ),
        Target {
            arch: Arch::X86_64,
            os: Os::Windows,
        } => (
            Container::CoffObject,
            container::coff_object(&code, windows_main, &prologues, &externals),
        ),
        Target {
            arch: Arch::X86_64 | Arch::Riscv64,
            os: Os::MacOs,
        }
        | Target {
            arch: Arch::Aarch64 | Arch::Riscv64,
            os: Os::Windows,
        } => {
            return Err(VerifiedError::Target(format!(
                "{:?} macOS is not a verified-codegen target",
                options.target.arch
            )));
        }
    };
    Ok(Artifact {
        target: options.target,
        container,
        bytes,
        code_len: code.len(),
        result_words,
        lir,
        machine_instructions,
        certificate,
    })
}

/// How an executable built with [`ResultProtocol::Words`] finished.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The result words.
    Words(Vec<u64>),
    Overflow,
    DivisionByZero,
    Unreachable,
    /// A region bound or the heap was exhausted.
    Region,
    /// Any other exit (a bug or a signal).
    Other(String),
}
impl Outcome {
    /// Interpret an exit status and stdout.
    pub fn from_exit(code: Option<i32>, stdout: &[u8]) -> Self {
        match code {
            Some(0) if stdout.len().is_multiple_of(8) => Self::Words(
                stdout
                    .as_chunks::<8>()
                    .0
                    .iter()
                    .map(|c| u64::from_le_bytes(*c))
                    .collect(),
            ),
            Some(c) if c == i32::from(EXIT_OVERFLOW) => Self::Overflow,
            Some(c) if c == i32::from(EXIT_DIVISION_BY_ZERO) => Self::DivisionByZero,
            Some(c) if c == i32::from(EXIT_UNREACHABLE) => Self::Unreachable,
            Some(c) if c == i32::from(EXIT_REGION) => Self::Region,
            other => Self::Other(format!("exit {other:?}, {} stdout bytes", stdout.len())),
        }
    }
}

/// Rebuild the evaluator's value of type `ty` from result words, so it can
/// be compared with `runtime::Value`'s rendering.
pub fn decode(
    world: &World,
    ty: &crate::ast::Type,
    words: &[u64],
) -> Result<crate::runtime::Value, VerifiedError> {
    let mut at = 0;
    let v = decode_at(world, ty, words, &mut at, 0)?;
    if at != words.len() {
        return Err(VerifiedError::Invalid(format!(
            "{} result words, type has {at}",
            words.len()
        )));
    }
    Ok(v)
}
fn decode_at(
    world: &World,
    ty: &crate::ast::Type,
    words: &[u64],
    at: &mut usize,
    depth: usize,
) -> Result<crate::runtime::Value, VerifiedError> {
    use crate::ast::Type;
    use crate::runtime::Value;
    if depth > 32 {
        return Err(VerifiedError::Limit("type nesting".into()));
    }
    let ty = crate::numeric::default_type(ty);
    let mut word = || {
        let w = words
            .get(*at)
            .copied()
            .ok_or_else(|| VerifiedError::Invalid("too few result words".into()))?;
        *at += 1;
        Ok::<u64, VerifiedError>(w)
    };
    Ok(match ty.name() {
        "i64" => Value::Int(word()? as i64),
        "u64" => Value::UInt(word()?, 64),
        "u32" => Value::UInt(word()?, 32),
        "u8" => Value::UInt(word()?, 8),
        "bool" => Value::Bool(word()? != 0),
        "f64" => Value::Float(f64::from_bits(word()?)),
        "Unit" => Value::Tuple(vec![]),
        _ => match &ty {
            Type::Tuple(ts) => Value::Tuple(
                ts.iter()
                    .map(|t| decode_at(world, t, words, at, depth + 1))
                    .collect::<Result<_, _>>()?,
            ),
            Type::Named(n, _) if world.adts.get(n).is_some_and(|a| a.is_enum) => {
                let adt = &world.adts[n];
                let start = *at;
                let total = lower::shape(world, &ty, "<result>")?.len() as usize;
                let tag = words
                    .get(start)
                    .copied()
                    .ok_or_else(|| VerifiedError::Invalid("too few result words".into()))?;
                let variant = usize::try_from(tag)
                    .ok()
                    .and_then(|t| adt.variants.get(t))
                    .ok_or_else(|| VerifiedError::Invalid(format!("tag {tag} of {ty}")))?;
                let layout = lower::variant_layout(world, &ty, &variant.name, "<result>")
                    .ok_or_else(|| VerifiedError::Invalid(format!("cannot decode {ty}")))??;
                let mut fields = std::collections::BTreeMap::new();
                for (name, offset, t) in &layout.fields {
                    *at = start + *offset as usize;
                    fields.insert(name.clone(), decode_at(world, t, words, at, depth + 1)?);
                }
                *at = start + total;
                if *at > words.len() {
                    return Err(VerifiedError::Invalid("too few result words".into()));
                }
                Value::Data {
                    ty: n.clone(),
                    constructor: variant.name.clone(),
                    fields,
                    resource_identity: None,
                }
            }
            Type::Named(n, args) => {
                let adt = world
                    .adts
                    .get(n)
                    .filter(|a| !a.is_enum)
                    .ok_or_else(|| VerifiedError::Invalid(format!("cannot decode {ty}")))?;
                let vars = adt
                    .generics
                    .iter()
                    .zip(args)
                    .map(|(g, t)| (g.name.clone(), t.clone()))
                    .collect();
                let mut fields = std::collections::BTreeMap::new();
                for f in &adt.variants[0].fields {
                    let t = crate::ast::substitute(&f.ty, &vars);
                    fields.insert(f.name.clone(), decode_at(world, &t, words, at, depth + 1)?);
                }
                Value::Data {
                    ty: n.clone(),
                    constructor: adt.variants[0].name.clone(),
                    fields,
                    resource_identity: None,
                }
            }
            _ => return Err(VerifiedError::Invalid(format!("cannot decode {ty}"))),
        },
    })
}
