//! Cranelift twins of the checks in `@vesper/backend-checks` and
//! [`vesper_silicon`]: worst-case stack depth ([`stack`]), atomic-context
//! rules ([`atomic`]) and MMIO access hazards ([`hazard`]) over real
//! Cranelift functions.

pub mod atomic;
pub mod hazard;
pub mod stack;
