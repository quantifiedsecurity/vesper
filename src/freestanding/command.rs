//! `vesper build --target riscv64imac-unknown-none-elf|aarch64-unknown-none`
//! (#592): the command around [`build_image`], shared by the CLI
//! (`src/main.rs`) and the hybrid's driver step
//! (`crates/vesper-hybrid/src/driver/backends.rs`) so both print and write
//! the same thing.

use std::path::{Path, PathBuf};

use super::{FreestandingTarget, ImageOptions, build_image};
use crate::check::World;

/// Where the image goes without `-o`, as for a hosted executable.
pub const DEFAULT_OUTPUT: &str = "a.out";

/// Options of `vesper build` that a freestanding image has no use for: it
/// is linked by [`super::link`], not a C driver, and its ISA settings are
/// the ones Silicon's stack analysis measures with.
pub const UNUSED_FLAGS: &str = "--verify, --verify-policy, --tee, --target-features, --linker and --link-search do not apply to freestanding targets";

/// Whether `triple` names a freestanding target ([`FreestandingTarget`]).
pub fn is_target(triple: &str) -> bool {
    FreestandingTarget::parse(triple).is_ok()
}

/// Build the image of `entry` for `triple` on its QEMU `virt` board, write
/// the ELF executable to `output` (default [`DEFAULT_OUTPUT`]) and return
/// the line `vesper build` prints.
pub fn build_command(
    world: &World,
    entry: &str,
    triple: &str,
    optimize: bool,
    output: Option<&Path>,
) -> Result<String, String> {
    let target = FreestandingTarget::parse(triple).map_err(|e| e.to_string())?;
    let options = ImageOptions {
        optimize,
        ..ImageOptions::new(target)
    };
    let image = build_image(world, entry, &options).map_err(|e| e.to_string())?;
    let path = output.map_or_else(|| PathBuf::from(DEFAULT_OUTPUT), Path::to_path_buf);
    crate::atomic_file::atomic_write(&path, &image.elf)?;
    Ok(format!(
        "built {} ({target} image for {}, entry {:#x})",
        path.display(),
        image.board.name,
        image.entry_address
    ))
}
