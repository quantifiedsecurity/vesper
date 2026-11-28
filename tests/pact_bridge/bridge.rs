//! The checked-source-to-Pact adapter that was the vesper-pact-bridge crate
//! (deleted, #2835): `CheckedPackage` runs the Rust parser and checker,
//! `SessionBuilder` wraps the root-free vesper-pact-binding builder with the
//! checker prelude. Only the tests/pact_bridge_*.rs suites use it; it goes
//! with src/pact_frontend at the retirement (#1397).
#![allow(dead_code, unused_imports)]

#[path = "source.rs"]
pub mod source;

pub use source::CheckedPackage;
pub use vesper_pact_binding::binding::*;
pub use vesper_pact_binding::{
    BUILTIN_PACKAGE, BridgeDiagnostic, BridgeError, BridgeOutcome, Certificate, CoherentSession,
    ConformanceEntry, Consumed, DefKind, DefPath, EffectEntry, Engine, ErrorKind, Evidence,
    IdTables, LoweredProgram, MAX_TUPLE_ARITY, PackageIdentity, Revision, Selection, SourceParam,
    SourceSpan, TraitEntry, TranslatedQuery, TypeEntry, binding, error, identity, modes, session,
    tables,
};

use std::sync::Arc;
use vesper_pact::SolverConfig;

/// Collects checked packages and their declaration bindings. Wraps the
/// root-free builder with the checker prelude.
#[derive(Clone, Debug)]
pub struct SessionBuilder(vesper_pact_binding::SessionBuilder);

impl Default for SessionBuilder {
    fn default() -> Self {
        Self::new()
    }
}

impl SessionBuilder {
    pub fn new() -> Self {
        SessionBuilder(vesper_pact_binding::SessionBuilder::new(Arc::new(
            vesper::pact_frontend::prelude_world(),
        )))
    }

    pub fn package(self, package: CheckedPackage, bindings: BindingsDto) -> Self {
        SessionBuilder(self.0.package(package.source_package().clone(), bindings))
    }

    /// Solver budgets. Raising `max_depth` also needs a larger thread stack
    /// (see the Pact report).
    pub fn solver_config(self, config: SolverConfig) -> Self {
        SessionBuilder(self.0.solver_config(config))
    }

    /// Lowers sources and bindings to Pact without validation or coherence.
    pub fn lower(&self) -> Result<LoweredProgram, BridgeError> {
        self.0.lower()
    }

    /// Lowers, validates (`Program::new`) and runs `check_coherence`. Any
    /// diagnostic blocks the gate.
    pub fn build(&self) -> Result<CoherentSession, BridgeError> {
        self.0.build()
    }
}
