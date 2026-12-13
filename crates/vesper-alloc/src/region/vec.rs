//! Region-backed contiguous vectors.
//!
//! A [`RegionVec<T>`] is a unique, move-only handle to an element buffer that
//! is a tracked allocation of its region. The region records the buffer's
//! capacity and how many leading elements are initialized, so finalization by
//! rewind, reset, release or region drop never depends on a handle surviving.
//! Every element byte lives in region chunks; there is no fallback to a host
//! `Vec`.
//!
//! [`Region::vec_freeze`] turns a vector into a copyable, read-only
//! [`RegionSlice<T>`]. Copies of a slice handle name the same buffer and can
//! only produce shared views.
use super::RegionId;
#[cfg(not(vesper_port))]
use super::{Elems, Region, SlotKind, SlotState};
#[cfg(not(vesper_port))]
use crate::backing::ChunkBacking;
#[cfg(not(vesper_port))]
use crate::error::{AllocError, HandleError, InsertError, OwnerError, RegionError};
use std::fmt;
use std::marker::PhantomData;
#[cfg(not(vesper_port))]
use std::mem;
use std::ptr;

// The port-backed build's vector methods (cfg(vesper_port)).
#[cfg(vesper_port)]
mod port;

/// Unique owning handle to a region-backed growable vector
/// (`RegionVec[r, T]`).
///
/// The handle is neither `Clone` nor `Copy`; mutation additionally requires
/// `&mut Region`, so at most one mutable view of the elements exists. Growth
/// may relocate the buffer, in which case the method updates the handle in
/// place. Dropping or forgetting the handle does not drop the elements: they
/// are finalized by [`Region::vec_release`], rewind, reset or region drop.
///
/// The handle is invariant in `T`, so a stored borrowed type cannot be
/// reinterpreted at a shorter lifetime:
///
/// ```compile_fail
/// use vesper_alloc::RegionVec;
/// fn shorten<'a, 'h>(v: &'h RegionVec<&'static str>) -> &'h RegionVec<&'a str> {
///     v
/// }
/// ```
///
/// A shared view cannot outlive a mutation of the region, so growth can
/// never leave a dangling view:
///
/// ```compile_fail
/// use vesper_alloc::{Region, RegionConfig};
/// let mut r = Region::new(RegionConfig::default()).unwrap();
/// let mut v = r.vec_new::<u32>().unwrap();
/// let view = r.vec_as_slice(&v).unwrap();
/// r.vec_push(&mut v, 1).unwrap();
/// assert!(view.is_empty());
/// ```
///
/// Two mutable views cannot coexist, even through the same handle:
///
/// ```compile_fail
/// use vesper_alloc::{Region, RegionConfig};
/// let mut r = Region::new(RegionConfig::default()).unwrap();
/// let v = r.vec_new::<u32>().unwrap();
/// let a = r.vec_as_mut_slice(&v).unwrap();
/// let b = r.vec_as_mut_slice(&v).unwrap();
/// a.swap_with_slice(b);
/// ```
///
/// The handle is unique: it cannot be cloned into an alias.
///
/// ```compile_fail
/// use vesper_alloc::{Region, RegionConfig};
/// let mut r = Region::new(RegionConfig::default()).unwrap();
/// let v = r.vec_new::<u32>().unwrap();
/// let alias = v.clone();
/// ```
///
/// Elements must be `'static`, because the region may finalize them after any
/// borrow they hold has ended:
///
/// ```compile_fail
/// use vesper_alloc::{Region, RegionConfig};
/// let mut r = Region::new(RegionConfig::default()).unwrap();
/// let local = String::from("short-lived");
/// let mut v = r.vec_new::<&str>().unwrap();
/// r.vec_push(&mut v, local.as_str()).unwrap();
/// drop(local);
/// ```
pub struct RegionVec<T> {
    region: RegionId,
    slot: u32,
    serial: u64,
    _payload: PhantomData<fn(T) -> T>,
}

/// Copyable, read-only handle to a frozen element buffer
/// (`RegionSlice[r, T]`). Copies alias the same elements; no API yields a
/// mutable view through it. Releasing any copy, or a covering rewind or reset,
/// makes every copy stale. Invariant in `T` like [`RegionVec`]:
///
/// ```compile_fail
/// use vesper_alloc::RegionSlice;
/// fn shorten<'a>(s: RegionSlice<&'static str>) -> RegionSlice<&'a str> {
///     s
/// }
/// ```
pub struct RegionSlice<T> {
    region: RegionId,
    slot: u32,
    serial: u64,
    _payload: PhantomData<fn(T) -> T>,
}

impl<T> RegionVec<T> {
    pub fn region(&self) -> RegionId {
        self.region
    }
}

impl<T> RegionSlice<T> {
    pub fn region(&self) -> RegionId {
        self.region
    }
}

impl<T> Clone for RegionSlice<T> {
    fn clone(&self) -> Self {
        *self
    }
}
impl<T> Copy for RegionSlice<T> {}

impl<T> PartialEq for RegionSlice<T> {
    fn eq(&self, other: &Self) -> bool {
        (self.region, self.slot, self.serial) == (other.region, other.slot, other.serial)
    }
}
impl<T> Eq for RegionSlice<T> {}

impl<T> fmt::Debug for RegionVec<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegionVec")
            .field("region", &self.region)
            .field("slot", &self.slot)
            .field("serial", &self.serial)
            .finish()
    }
}

impl<T> fmt::Debug for RegionSlice<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("RegionSlice")
            .field("region", &self.region)
            .field("slot", &self.slot)
            .field("serial", &self.serial)
            .finish()
    }
}

/// Drops `base[from..to]` highest index first. If a destructor panics, the
/// remaining lower elements are still dropped while unwinding (a second panic
/// aborts, as for `Vec`).
///
/// # Safety
///
/// `base[from..to]` must be initialized, aligned `T`s that nothing else will
/// read or drop afterwards.
pub(crate) unsafe fn drop_range<T>(base: *mut T, from: usize, to: usize) {
    struct Rest<T> {
        base: *mut T,
        from: usize,
        next: usize,
    }
    impl<T> Drop for Rest<T> {
        fn drop(&mut self) {
            while self.next > self.from {
                self.next -= 1;
                // SAFETY: by the caller contract of `drop_range`; `next`
                // only decreases, so each element is dropped once.
                unsafe { ptr::drop_in_place(self.base.add(self.next)) };
            }
        }
    }
    let mut rest = Rest {
        base,
        from,
        next: to,
    };
    while rest.next > rest.from {
        rest.next -= 1;
        // SAFETY: as above. `next` is decremented before the drop, so an
        // unwinding `Rest` continues with the element below this one.
        unsafe { ptr::drop_in_place(base.add(rest.next)) };
    }
}

/// Element finalizer registered for a buffer of `T`.
pub(crate) unsafe fn drop_elems<T>(base: *mut u8, len: usize) {
    // SAFETY: the region registers this only for a live buffer of `T` whose
    // first `len` elements are initialized, and removes the slot first.
    unsafe { drop_range(base.cast::<T>(), 0, len) }
}

#[cfg(not(vesper_port))]
include!("../../seed/src/vec.rs");
