//! SH7 native CLI and independent reference shared by the executable and
//! export ABI differentials. A renamed copy of the reference is not a candidate.
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

const SH7_COMPILER_ENV: &str = "VESPER_SH7_COMPILER";

pub(super) fn qualified_compilers() -> &'static (PathBuf, PathBuf) {
    static PAIR: OnceLock<(PathBuf, PathBuf)> = OnceLock::new();
    PAIR.get_or_init(|| {
        let required = |name: &str| {
            let path = std::env::var_os(name)
                .filter(|v| !v.is_empty())
                .unwrap_or_else(|| panic!("SH7 qualification requires {name}"));
            let path = std::fs::canonicalize(path).unwrap_or_else(|e| panic!("{name}: {e}"));
            assert!(path.is_file(), "{name} is not a file: {}", path.display());
            path
        };
        let candidate = required(SH7_COMPILER_ENV);
        let reference = required(vesper_port_harness::COMPILER_ENV);
        let digest = |path: &Path| {
            let mut hasher = blake3::Hasher::new();
            hasher
                .update_reader(std::fs::File::open(path).unwrap())
                .unwrap();
            hasher.finalize()
        };
        assert_ne!(
            digest(&candidate),
            digest(&reference),
            "SH7 needs an independent reference compiler"
        );
        (candidate, reference)
    })
}
