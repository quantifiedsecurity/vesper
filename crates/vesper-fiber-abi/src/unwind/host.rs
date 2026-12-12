//! Resolve only PCs in the main executable. All addresses below are link-time
//! virtual addresses until a return address is read from the captured stack.
use super::*;
use object::{Object, ObjectSection, ObjectSymbol};

#[cfg(any(test, target_os = "macos"))]
mod compact;
#[cfg(any(test, windows))]
mod pe;
#[cfg(test)]
mod tests;

struct Section {
    address: u64,
    bytes: Vec<u8>,
}

pub(super) struct Host {
    slide: u64,
    text: std::ops::Range<u64>,
    names: Vec<(u64, String)>,
    #[cfg(unix)]
    eh: Section,
    #[cfg(target_os = "linux")]
    hdr: Section,
    #[cfg(target_os = "macos")]
    compact: Section,
    #[cfg(target_os = "macos")]
    image_base: u64,
    #[cfg(windows)]
    pe: pe::Tables,
}

#[cfg(unix)]
fn runtime_base() -> Result<u64, String> {
    let mut info = std::mem::MaybeUninit::uninit();
    // SAFETY: use an actual function address in this module, never a PC
    // from the image. dladdr initializes the result on success.
    unsafe {
        if libc::dladdr(runtime_base as *const libc::c_void, info.as_mut_ptr()) == 0 {
            return Err("cannot locate executable".into());
        }
        Ok(info.assume_init().dli_fbase as u64)
    }
}

#[cfg(windows)]
fn runtime_base() -> Result<u64, String> {
    // SAFETY: null requests the current executable's module handle.
    let base =
        unsafe { windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null()) };
    if base.is_null() {
        return Err("cannot locate executable".into());
    }
    Ok(base as u64)
}

impl Host {
    pub(super) fn load() -> Result<Self, String> {
        #[cfg(target_os = "linux")]
        let path = std::path::PathBuf::from("/proc/self/exe");
        #[cfg(not(target_os = "linux"))]
        let path = std::env::current_exe().map_err(|e| e.to_string())?;
        let data = std::fs::read(path).map_err(|e| e.to_string())?;
        let file = object::File::parse(data.as_slice()).map_err(|e| e.to_string())?;
        let section = |name: &str| -> Result<Section, String> {
            let s = file
                .section_by_name(name)
                .ok_or_else(|| format!("missing {name}"))?;
            Ok(Section {
                address: s.address(),
                bytes: s.data().map_err(|e| e.to_string())?.to_vec(),
            })
        };
        let text = file
            .section_by_name(".text")
            .ok_or("missing text section")?;
        let text = text.address()
            ..text
                .address()
                .checked_add(text.size())
                .ok_or("invalid text range")?;
        #[cfg(target_os = "linux")]
        let slide = if file.kind() == object::ObjectKind::Dynamic {
            runtime_base()?
        } else {
            0
        };
        #[cfg(target_os = "macos")]
        let image_base = {
            use object::ObjectSegment;
            file.segments()
                .find(|s| s.name().ok().flatten() == Some("__TEXT"))
                .ok_or("missing __TEXT")?
                .address()
        };
        #[cfg(target_os = "macos")]
        let slide = runtime_base()?.wrapping_sub(image_base);
        #[cfg(windows)]
        let slide = runtime_base()?.wrapping_sub(file.relative_address_base());
        let mut names = file
            .symbols()
            .filter(|s| s.kind() == object::SymbolKind::Text && text.contains(&s.address()))
            .filter_map(|s| Some((s.address(), s.name().ok()?.to_owned())))
            .collect::<Vec<_>>();
        names.sort_unstable_by_key(|s| s.0);
        Ok(Self {
            slide,
            text,
            names,
            #[cfg(target_os = "linux")]
            eh: section(".eh_frame")?,
            #[cfg(target_os = "linux")]
            hdr: section(".eh_frame_hdr")?,
            #[cfg(target_os = "macos")]
            eh: section(".eh_frame").unwrap_or(Section {
                address: 0,
                bytes: Vec::new(),
            }),
            #[cfg(target_os = "macos")]
            compact: section("__unwind_info")?,
            #[cfg(target_os = "macos")]
            image_base,
            #[cfg(windows)]
            pe: pe::Tables::new(
                file.relative_address_base(),
                section(".pdata")?,
                section(".rdata")?,
            ),
        })
    }

    pub(super) fn step(
        &self,
        cursor: &Cursor<'_>,
        address: u64,
        _ctx: &mut gimli::UnwindContext<usize>,
    ) -> Result<Option<(String, Caller)>, UnwindError> {
        let pc = address.wrapping_sub(self.slide);
        if !self.text.contains(&pc) {
            return Ok(None);
        }
        let name = || {
            self.names[..self.names.partition_point(|s| s.0 <= pc)]
                .last()
                .map(|(_, name)| name.clone())
                .unwrap_or_else(|| format!("host+{pc:#x}"))
        };
        #[cfg(windows)]
        return self
            .pe
            .step(cursor, pc)
            .map(|step| step.map(|caller| (name(), caller)));
        #[cfg(unix)]
        {
            let eh = EhFrame::new(&self.eh.bytes, LittleEndian);
            let bases = BaseAddresses::default()
                .set_eh_frame(self.eh.address)
                .set_text(self.text.start);
            #[cfg(target_os = "linux")]
            let bases = bases.set_eh_frame_hdr(self.hdr.address);
            #[cfg(target_os = "linux")]
            let fde = {
                let hdr = gimli::EhFrameHdr::new(&self.hdr.bytes, LittleEndian)
                    .parse(&bases, WORD_BYTES as u8)
                    .map_err(|e| cursor.error(e))?;
                if let Some(table) = hdr.table() {
                    table.fde_for_address(&eh, &bases, pc, EhFrame::cie_from_offset)
                } else {
                    eh.fde_for_address(&bases, pc, EhFrame::cie_from_offset)
                }
            };
            #[cfg(target_os = "macos")]
            let fde = {
                if let Some(next) =
                    compact::step(&self.compact.bytes, pc - self.image_base, cursor)?
                {
                    return Ok(Some((name(), next)));
                }
                eh.fde_for_address(&bases, pc, EhFrame::cie_from_offset)
            };
            let fde = match fde {
                Ok(fde) => fde,
                Err(gimli::Error::NoUnwindInfoForAddress) => return Ok(None),
                Err(e) => return Err(cursor.error(e)),
            };
            let row = fde
                .unwind_info_for_address(&eh, &bases, _ctx, pc)
                .map_err(|e| cursor.error(e))?;
            Ok(Some((
                name(),
                cursor.dwarf(&eh, fde.cie().encoding(), row)?,
            )))
        }
    }
}
