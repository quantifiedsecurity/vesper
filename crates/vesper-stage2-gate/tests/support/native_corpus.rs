//! Coverage of the same executable corpus on all hosted native targets.

use super::support::{
    Compiler, Ctx, read_stage2_sidecar_notes, remove_stage2_sidecars, repo, sidecar_path,
};
use object::{Architecture, BinaryFormat, Object, ObjectSymbol};
use std::collections::BTreeSet;
use std::path::Path;

#[path = "native_corpus_cases.rs"]
mod cases;

const PACKAGE: &str = "native-corpus";
const GUEST_OBJECT: &str = "corpus.o";
const ENTRY: &str = "main";
const MACH_O_ENTRY: &str = "_main";
pub(super) const TARGETS: &[(&str, Architecture, BinaryFormat)] = &[
    (
        "x86_64-unknown-linux-gnu",
        Architecture::X86_64,
        BinaryFormat::Elf,
    ),
    (
        "aarch64-unknown-linux-gnu",
        Architecture::Aarch64,
        BinaryFormat::Elf,
    ),
    (
        "x86_64-apple-darwin",
        Architecture::X86_64,
        BinaryFormat::MachO,
    ),
    (
        "aarch64-apple-darwin",
        Architecture::Aarch64,
        BinaryFormat::MachO,
    ),
    (
        "x86_64-pc-windows-msvc",
        Architecture::X86_64,
        BinaryFormat::Coff,
    ),
];

pub(super) fn check_native_corpus(native: &Compiler, dir: &Path) {
    let package = dir.join(PACKAGE);
    let source = package.join("src/lib.ves");
    let output = dir.join(GUEST_OBJECT);
    std::fs::create_dir_all(source.parent().unwrap()).unwrap();
    std::fs::write(
        package.join("Loom.toml"),
        "[package]\nname = \"@vesper-test/native-scalar\"\nversion = \"0.1.0\"\nedition = \"2026\"\n",
    )
    .unwrap();

    let mut fully_supported = 0;
    let mut supported_by_target = [0; TARGETS.len()];
    let mut fixtures_seen = BTreeSet::new();
    for (fixtures, required) in [(cases::REQUIRED, true), (cases::PENDING, false)] {
        for fixture in fixtures {
            assert!(
                fixtures_seen.insert(fixture),
                "duplicate native corpus fixture {fixture}"
            );
            std::fs::copy(repo().join(fixture), &source)
                .unwrap_or_else(|error| panic!("copy {fixture}: {error}"));
            let mut supported = true;
            for (target, &(triple, arch, format)) in TARGETS.iter().enumerate() {
                remove_stage2_sidecars(&output);
                let status = native
                    .prepared
                    .run(&Ctx {
                        args: vec![
                            "stage2-native",
                            PACKAGE,
                            GUEST_OBJECT,
                            ENTRY,
                            "--target",
                            triple,
                        ],
                        dirs: vec![(dir.into(), ".".into())],
                        fuel: Some(u64::MAX),
                        diag_base: Some(output.clone()),
                        ..Ctx::default()
                    })
                    .unwrap_or_else(|error| panic!("{fixture} on {triple} trapped: {error}"));
                if status != 0 {
                    assert!(
                        !output.exists(),
                        "{fixture} on {triple} wrote a failed object"
                    );
                    let diagnostic = read_stage2_sidecar_notes(&output);
                    let recorded_error = std::fs::read_to_string(sidecar_path(&output, ".err.txt"))
                        .is_ok_and(|error| !error.trim().is_empty());
                    assert!(
                        !required && recorded_error,
                        "{fixture} on {triple} returned {status}{diagnostic}"
                    );
                    supported = false;
                    continue;
                }

                let bytes = std::fs::read(&output).unwrap_or_else(|error| {
                    panic!("{fixture} on {triple} wrote no object: {error}")
                });
                let file = object::File::parse(bytes.as_slice())
                    .unwrap_or_else(|error| panic!("{fixture} on {triple}: {error}"));
                assert_eq!(file.architecture(), arch, "{fixture} on {triple}");
                assert_eq!(file.format(), format, "{fixture} on {triple}");
                assert_eq!(
                    file.kind(),
                    object::ObjectKind::Relocatable,
                    "{fixture} on {triple}"
                );
                let symbol = if format == BinaryFormat::MachO {
                    MACH_O_ENTRY
                } else {
                    ENTRY
                };
                assert!(
                    file.symbols().any(|entry| {
                        entry.is_definition() && entry.is_global() && entry.name() == Ok(symbol)
                    }),
                    "{fixture} on {triple} has no exported {symbol}"
                );
                supported_by_target[target] += 1;
            }
            if supported {
                fully_supported += 1;
            }
        }
    }
    let total = fixtures_seen.len();
    eprintln!(
        "Standalone Stage 2 native corpus: {fully_supported}/{total} on all {} targets",
        TARGETS.len()
    );
    for ((triple, _, _), supported) in TARGETS.iter().zip(supported_by_target) {
        eprintln!("  {triple}: {supported}/{total}");
    }
}
