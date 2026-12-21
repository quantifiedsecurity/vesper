//! Classification of WebAssembly binaries before compilation.
//!
//! The sandbox executes only `wasm32-wasip2` components. A preview1
//! (`wasm32-wasip1`) core module is a different artifact with a different
//! import surface (`wasi_snapshot_preview1`), so it is rejected with a
//! precise classification rather than an opaque compile error. Adapting
//! preview1 modules (`wasi_snapshot_preview1.reactor.wasm`) is out of scope.

use serde::{Deserialize, Serialize};
#[cfg(any(not(vesper_port), test))]
use wasmparser::{Encoding, Parser, Payload};

/// Import namespace of WASI preview1 (`wasm32-wasip1`) core modules.
#[cfg(any(not(vesper_port), test))]
const WASI_PREVIEW1_MODULE: &str = "wasi_snapshot_preview1";
/// Import namespace of the pre-preview1 WASI snapshot.
#[cfg(any(not(vesper_port), test))]
const WASI_UNSTABLE_MODULE: &str = "wasi_unstable";

#[cfg(vesper_port)]
const ARTIFACT_CODE_COMPONENT: u8 = 0;
#[cfg(vesper_port)]
const ARTIFACT_CODE_PREVIEW1: u8 = 1;
#[cfg(vesper_port)]
const ARTIFACT_CODE_CORE_MODULE: u8 = 2;
#[cfg(vesper_port)]
const ARTIFACT_CODE_NOT_WASM: u8 = 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum ArtifactKind {
    /// A component-model binary (the only kind this host runs).
    Component,
    /// A core module importing `wasi_snapshot_preview1` (or the older
    /// `wasi_unstable`), i.e. a `wasm32-wasip1` build.
    Preview1Module,
    /// A core module with no WASI preview1 imports.
    CoreModule,
    /// Not a parseable WebAssembly binary header.
    NotWasm,
}

/// Classifies `bytes` by header and, for core modules, by import namespaces.
pub fn classify(bytes: &[u8]) -> ArtifactKind {
    #[cfg(vesper_port)]
    {
        match crate::binding::artifact_classify(bytes) {
            ARTIFACT_CODE_COMPONENT => ArtifactKind::Component,
            ARTIFACT_CODE_PREVIEW1 => ArtifactKind::Preview1Module,
            ARTIFACT_CODE_CORE_MODULE => ArtifactKind::CoreModule,
            ARTIFACT_CODE_NOT_WASM => ArtifactKind::NotWasm,
            other => unreachable!("unexpected artifact_classify code {other}"),
        }
    }
    #[cfg(not(vesper_port))]
    {
        classify_ref(bytes)
    }
}

#[cfg(any(not(vesper_port), test))]
fn classify_ref(bytes: &[u8]) -> ArtifactKind {
    let mut encoding = None;
    for payload in Parser::new(0).parse_all(bytes) {
        let Ok(payload) = payload else {
            return encoding.map_or(ArtifactKind::NotWasm, |e| match e {
                Encoding::Component => ArtifactKind::Component,
                Encoding::Module => ArtifactKind::CoreModule,
            });
        };
        match payload {
            Payload::Version { encoding: e, .. } => {
                if encoding.is_some() {
                    // Nested module/component inside a component.
                    continue;
                }
                encoding = Some(e);
                if e == Encoding::Component {
                    return ArtifactKind::Component;
                }
            }
            Payload::ImportSection(reader) => {
                for import in reader.into_imports() {
                    let Ok(import) = import else { break };
                    if import.module == WASI_PREVIEW1_MODULE
                        || import.module == WASI_UNSTABLE_MODULE
                    {
                        return ArtifactKind::Preview1Module;
                    }
                }
            }
            Payload::End(_) => break,
            _ => {}
        }
    }
    match encoding {
        Some(Encoding::Module) => ArtifactKind::CoreModule,
        Some(Encoding::Component) => ArtifactKind::Component,
        None => ArtifactKind::NotWasm,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_garbage_are_not_wasm() {
        assert_eq!(classify(b""), ArtifactKind::NotWasm);
        assert_eq!(classify(b"\x7fELF\x02\x01\x01"), ArtifactKind::NotWasm);
    }

    #[test]
    fn bare_core_module_header() {
        assert_eq!(classify(b"\0asm\x01\0\0\0"), ArtifactKind::CoreModule);
    }

    #[test]
    fn bare_component_header() {
        assert_eq!(classify(b"\0asm\x0d\0\x01\0"), ArtifactKind::Component);
    }

    #[cfg(vesper_port)]
    #[test]
    fn artifact_classify_matches_rust_reference() {
        let core_hdr = b"\0asm\x01\0\0\0";
        let comp_hdr = b"\0asm\x0d\0\x01\0";
        let mut cases: Vec<(&str, Vec<u8>)> = vec![
            ("empty", Vec::new()),
            ("elf", b"\x7fELF\x02\x01\x01".to_vec()),
            ("bad_core_ver", b"\0asm\x02\0\0\0".to_vec()),
            ("bad_comp_ver", b"\0asm\x0d\0\x02\0".to_vec()),
            ("core_bare", core_hdr.to_vec()),
            ("comp_bare", comp_hdr.to_vec()),
            (
                "invalid_sec_id",
                [core_hdr.as_slice(), &[0x0e, 0x00]].concat(),
            ),
            (
                "truncated_sec_size",
                [core_hdr.as_slice(), &[0x02, 0x80]].concat(),
            ),
            (
                "oversized_sec_size",
                [core_hdr.as_slice(), &[0x02, 0x7f, 0x00]].concat(),
            ),
            (
                "bad_leb_u32_overflow",
                [core_hdr.as_slice(), &[0x02, 0x80, 0x80, 0x80, 0x80, 0x10]].concat(),
            ),
            (
                "invalid_import_kind",
                [
                    core_hdr.as_slice(),
                    &[0x02, 0x06, 0x01, 0x01, b'a', 0x01, b'b', 0x09],
                ]
                .concat(),
            ),
            (
                "invalid_global_mut",
                [
                    core_hdr.as_slice(),
                    &[0x02, 0x08, 0x01, 0x01, b'a', 0x01, b'b', 0x03, 0x7f, 0x02],
                ]
                .concat(),
            ),
            (
                "invalid_utf8_mod",
                [
                    core_hdr.as_slice(),
                    &[0x02, 0x07, 0x01, 0x01, 0xff, 0x01, b'b', 0x00, 0x00],
                ]
                .concat(),
            ),
        ];

        for len in 0..=core_hdr.len() {
            cases.push(("core_prefix", core_hdr[..len].to_vec()));
            cases.push(("comp_prefix", comp_hdr[..len].to_vec()));
        }

        // Committed binary fixtures.
        let fixtures_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("fixtures/bin");
        let step_comp = std::fs::read(fixtures_dir.join("step.component.wasm")).unwrap();
        let step_p1 = std::fs::read(fixtures_dir.join("step.preview1.wasm")).unwrap();
        assert_eq!(classify(&step_comp), ArtifactKind::Component);
        assert_eq!(classify(&step_p1), ArtifactKind::Preview1Module);
        cases.push(("fixture_step_component", step_comp));
        cases.push(("fixture_step_preview1", step_p1));

        // WAT-compiled core modules covering all import kinds and namespaces.
        let wat_cases = [
            ("empty_module", "(module)"),
            ("non_wasi_import", r#"(module (import "env" "f" (func)))"#),
            (
                "preview1_func",
                r#"(module (import "wasi_snapshot_preview1" "fd_write" (func)))"#,
            ),
            (
                "wasi_unstable_func",
                r#"(module (import "wasi_unstable" "proc_exit" (func (param i32))))"#,
            ),
            (
                "mixed_imports_before_preview1",
                r#"(module
                    (import "env" "tbl" (table 1 funcref))
                    (import "env" "mem" (memory 1 2))
                    (import "env" "glob" (global i32))
                    (import "env" "mut_glob" (global (mut i64)))
                    (import "env" "fn" (func (param i32)))
                    (import "wasi_snapshot_preview1" "args_get" (func (param i32 i32) (result i32)))
                )"#,
            ),
            (
                "custom_section_and_preview1",
                r#"(module
                    (@custom "name" "hello world")
                    (import "wasi_snapshot_preview1" "environ_get" (func))
                )"#,
            ),
            (
                "mem64_before_preview1",
                r#"(module
                    (import "env" "m64" (memory i64 1 4))
                    (import "wasi_snapshot_preview1" "clock_time_get" (func))
                )"#,
            ),
        ];
        for (name, src) in wat_cases {
            let wasm = wat::parse_str(src).unwrap();
            cases.push((name, wasm));
        }

        // Truncated preview1 module at every byte offset.
        let p1_small =
            wat::parse_str(r#"(module (import "wasi_snapshot_preview1" "fd_write" (func)))"#)
                .unwrap();
        for len in 0..=p1_small.len() {
            cases.push(("p1_truncated", p1_small[..len].to_vec()));
        }

        for (name, bytes) in &cases {
            assert_eq!(
                classify(bytes),
                classify_ref(bytes),
                "artifact_classify mismatch on case `{name}` (len={})",
                bytes.len()
            );
        }
    }
}
