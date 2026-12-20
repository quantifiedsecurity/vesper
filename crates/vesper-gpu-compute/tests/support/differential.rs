//! The WGSL acceptance task compares the raw dispatches from both builds.
//! Keep the CPU checks independent of this optional output directory.
use std::{fs, io::Write, path::PathBuf};

const DIRECTORY: &str = "VESPER_GPU_DIFFERENTIAL_DIR";
const ARM: &str = if cfg!(feature = "vesper-wgsl") {
    "vesper"
} else {
    "naga"
};

pub fn capture(case: &str, bytes: impl Iterator<Item = u8>) {
    let Some(directory) = std::env::var_os(DIRECTORY) else {
        return;
    };
    // A duplicate case or accidentally running the same feature twice fails.
    let path = PathBuf::from(directory).join(ARM).join(case);
    let mut file = fs::File::create_new(&path).unwrap_or_else(|e| panic!("{path:?}: {e}"));
    file.write_all(&bytes.collect::<Vec<_>>()).unwrap();
}
