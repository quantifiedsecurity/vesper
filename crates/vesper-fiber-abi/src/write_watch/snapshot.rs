//! Immutable page-aligned captures. Mach can share the physical pages
//! until either mapping is written. Other platforms copy only dirty shards.
use super::TrackedRegion;
use std::io;

#[derive(Debug)]
pub struct PageSnapshot {
    #[cfg(not(target_os = "macos"))]
    bytes: Box<[u8]>,
    #[cfg(target_os = "macos")]
    mapping: (*mut libc::c_void, usize),
}

impl TrackedRegion {
    /// Capture whole pages. The result remains valid after the source is
    /// changed, re-armed, or unmapped.
    pub fn snapshot_pages(&self, offset: usize, len: usize) -> io::Result<PageSnapshot> {
        self.check(offset, len)?;
        if len == 0 || !offset.is_multiple_of(self.page) || !len.is_multiple_of(self.page) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "expected whole pages",
            ));
        }
        #[cfg(not(target_os = "macos"))]
        {
            let mut bytes = vec![0; len].into_boxed_slice();
            self.read(offset, &mut bytes)?;
            Ok(PageSnapshot { bytes })
        }
        #[cfg(target_os = "macos")]
        {
            unsafe extern "C" {
                static mach_task_self_: libc::mach_port_t;
                fn mach_vm_copy(task: libc::mach_port_t, source: u64, len: u64, dest: u64) -> i32;
            }
            // SAFETY: both mappings are page aligned, distinct and valid
            // for the complete range. The new allocation has a single owner.
            unsafe {
                let dest = libc::mmap(
                    std::ptr::null_mut(),
                    len,
                    libc::PROT_READ | libc::PROT_WRITE,
                    libc::MAP_ANON | libc::MAP_PRIVATE,
                    -1,
                    0,
                );
                if dest == libc::MAP_FAILED {
                    return Err(io::Error::last_os_error());
                }
                let snapshot = PageSnapshot {
                    mapping: (dest, len),
                };
                let status = mach_vm_copy(
                    mach_task_self_,
                    self.base.add(offset) as u64,
                    len as u64,
                    dest as u64,
                );
                if status != 0 {
                    return Err(io::Error::other(format!("mach_vm_copy: {status}")));
                }
                Ok(snapshot)
            }
        }
    }
}

impl PageSnapshot {
    pub fn bytes(&self) -> &[u8] {
        #[cfg(not(target_os = "macos"))]
        {
            &self.bytes
        }
        #[cfg(target_os = "macos")]
        // SAFETY: only the immutable snapshot owns this mapping.
        unsafe {
            std::slice::from_raw_parts(self.mapping.0.cast(), self.mapping.1)
        }
    }
}

#[cfg(target_os = "macos")]
impl Drop for PageSnapshot {
    fn drop(&mut self) {
        // SAFETY: the exact mapping allocated by snapshot_pages.
        unsafe {
            libc::munmap(self.mapping.0, self.mapping.1);
        }
    }
}
