//! The Rust implementations the Vesper port replaced in the package
//! vesper-semver, frozen for the compiler's closure (bug fixes only until
//! self-hosting Stage 2).

pub(crate) mod check;
pub(crate) mod release;

pub(crate) use check::compare;
pub(crate) use release::check_release;

use crate::Projection;

pub(crate) fn is_subset_of(new: &Projection, old: &Projection) -> bool {
    let full = |p: &Projection| {
        matches!(p, Projection::All)
            || matches!(p, Projection::Paths { paths } if paths.is_empty() || paths.iter().any(Vec::is_empty))
    };
    if full(old) {
        return true;
    }
    if full(new) {
        return false;
    }
    match (new, old) {
        (_, Projection::All) => true,
        (Projection::All, _) => false,
        (Projection::Paths { paths: new }, Projection::Paths { paths: old }) => {
            new.iter().all(|n| old.iter().any(|o| n.starts_with(o)))
        }
    }
}
