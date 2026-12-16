//! Isolation of a directed heap graph (§3.3). References inside the
//! reachable component (including cycles) do not count as external aliases.
//! Edges from a different owner into *any* reachable object do.
use crate::mode_vec::{CapsuleEvidence, ModeVec};

/// An object or an abstract allocation site in the ownership graph.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Node {
    pub mode: ModeVec,
    pub edges: Vec<usize>,
    pub outer_capability: bool,
    pub thread_affine: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IsolationError {
    InvalidNode(usize),
    MissingOwner,
    ExternalAlias,
    OuterCapability,
    ThreadAffine,
    Contended,
    Ordered,
}

/// The root owner is the one place the transfer consumes. All other live
/// roots are external references, including borrows into the interior.
/// Check all endpoints before relying on the completeness of the edge set.
pub fn seal(
    heap: &[Node],
    root: usize,
    unique_owner: bool,
    other_roots: &[usize],
) -> Result<ModeVec, IsolationError> {
    use IsolationError::*;
    if !unique_owner {
        return Err(MissingOwner);
    }
    for &id in std::iter::once(&root)
        .chain(other_roots)
        .chain(heap.iter().flat_map(|n| &n.edges))
    {
        if id >= heap.len() {
            return Err(InvalidNode(id));
        }
    }
    let mut reached = vec![false; heap.len()];
    let mut pending = vec![root];
    let mut mode = ModeVec::BOTTOM;
    let mut facts = CapsuleEvidence {
        uniquely_owned: unique_owner,
        external_aliases: 0,
        free_outer_caps: 0,
        thread_affine_handles: 0,
    };
    while let Some(id) = pending.pop() {
        if std::mem::replace(&mut reached[id], true) {
            continue;
        }
        let node = &heap[id];
        mode = mode.join(node.mode);
        facts.free_outer_caps += usize::from(node.outer_capability);
        facts.thread_affine_handles += usize::from(node.thread_affine);
        pending.extend(&node.edges);
    }
    facts.external_aliases = other_roots.iter().filter(|&&id| reached[id]).count()
        + heap
            .iter()
            .enumerate()
            .filter(|(id, _)| !reached[*id])
            .flat_map(|(_, n)| &n.edges)
            .filter(|&&id| reached[id])
            .count();
    mode.try_seal_capsule(facts).ok_or_else(|| {
        if facts.external_aliases != 0 {
            ExternalAlias
        } else if facts.free_outer_caps != 0 {
            OuterCapability
        } else if facts.thread_affine_handles != 0 {
            ThreadAffine
        } else if mode.is_lifo() {
            Ordered
        } else {
            Contended
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mode_vec::{Contention, Order, Portability, Usage};

    #[test]
    fn isolation_is_closed_under_reachability() {
        use IsolationError::*;
        let node = Node {
            mode: ModeVec::new(
                Usage::Affine,
                Portability::Pinned,
                Contention::Uncontended,
                Order::Unordered,
            ),
            edges: vec![],
            outer_capability: false,
            thread_affine: false,
        };
        let mut heap = vec![node; 3];
        heap[0].edges = vec![1, 1];
        heap[1].edges = vec![0];
        heap[2].thread_affine = true;
        assert_eq!(seal(&heap, 0, true, &[2]), Ok(ModeVec::NOMINAL_DEFAULT));
        assert_eq!(seal(&heap, 0, false, &[]), Err(MissingOwner));
        assert_eq!(seal(&heap, 0, true, &[1]), Err(ExternalAlias));
        heap[2].edges.push(1);
        assert_eq!(seal(&heap, 0, true, &[]), Err(ExternalAlias));
        heap[2].edges.clear();
        heap[1].outer_capability = true;
        assert_eq!(seal(&heap, 0, true, &[]), Err(OuterCapability));
        heap[1].outer_capability = false;
        heap[1].edges.push(2);
        assert_eq!(seal(&heap, 0, true, &[]), Err(ThreadAffine));
        heap[2].thread_affine = false;
        heap[1].mode = ModeVec::BOTTOM.as_contended();
        assert_eq!(seal(&heap, 0, true, &[]), Err(Contended));
        heap[1].mode = ModeVec::TOP;
        assert_eq!(seal(&heap, 0, true, &[]), Err(Ordered));
        let invalid = heap.len();
        heap[1].edges.push(invalid);
        assert_eq!(seal(&heap, 0, true, &[]), Err(InvalidNode(heap.len())));
    }

    #[test]
    fn seals_uniquely_owned_copy_and_linear_pinned_graphs() {
        let copy_pinned = Node {
            mode: ModeVec::new(
                Usage::Copy,
                Portability::Pinned,
                Contention::Uncontended,
                Order::Unordered,
            ),
            edges: vec![],
            outer_capability: false,
            thread_affine: false,
        };
        assert_eq!(
            seal(std::slice::from_ref(&copy_pinned), 0, true, &[]),
            Ok(ModeVec::BOTTOM)
        );
        assert_eq!(
            seal(&[copy_pinned], 0, false, &[]),
            Err(IsolationError::MissingOwner)
        );

        let linear_pinned = Node {
            mode: ModeVec::new(
                Usage::Linear,
                Portability::Pinned,
                Contention::Uncontended,
                Order::Unordered,
            ),
            edges: vec![],
            outer_capability: false,
            thread_affine: false,
        };
        assert_eq!(
            seal(&[linear_pinned], 0, true, &[]),
            Ok(ModeVec::new(
                Usage::Linear,
                Portability::Portable,
                Contention::Uncontended,
                Order::Unordered,
            ))
        );
    }
}
