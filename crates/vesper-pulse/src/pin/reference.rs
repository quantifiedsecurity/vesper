//! Pinning through the `core_affinity` crate: the seed copy and the
//! differential reference.

pub(crate) fn pin_current_thread(i: usize) -> Option<usize> {
    let cores = core_affinity::get_core_ids()?;
    let core = *cores.get(i % cores.len().max(1))?;
    core_affinity::set_for_current(core).then_some(core.id)
}
