//! Cross-format tests of the standalone native backend's text and data API.
use super::support::{Compiler, Ctx};
use object::{
    Architecture, BinaryFormat, Object, ObjectKind, ObjectSection, ObjectSymbol, RelocationFlags,
    RelocationTarget, SectionKind, elf, macho, pe,
};
use std::path::Path;
use std::process::Command;

const FIXTURE: &str = "tests/fixtures/native_backend_readonly";
const FIXTURE_WASM: &str = "/out/native-readonly.wasm";
const OBJECT_PATH: &str = "/out/native-readonly.o";
const CONSTANT_ALIGNMENT: usize = 64;
const CONSTANT_BYTES: &[u8] = b"ABCDEFGH";

struct Case {
    target: &'static str,
    format: BinaryFormat,
    arch: Architecture,
    text: &'static str,
    readonly: &'static str,
    relocations: &'static [RelocationFlags],
}

const CASES: &[Case] = &[
    Case {
        target: "x86_64-unknown-linux-gnu",
        format: BinaryFormat::Elf,
        arch: Architecture::X86_64,
        text: ".text",
        readonly: ".rodata",
        relocations: &[RelocationFlags::Elf {
            r_type: elf::R_X86_64_GOTPCREL,
        }],
    },
    Case {
        target: "aarch64-unknown-linux-gnu",
        format: BinaryFormat::Elf,
        arch: Architecture::Aarch64,
        text: ".text",
        readonly: ".rodata",
        relocations: &[
            RelocationFlags::Elf {
                r_type: elf::R_AARCH64_ADR_GOT_PAGE,
            },
            RelocationFlags::Elf {
                r_type: elf::R_AARCH64_LD64_GOT_LO12_NC,
            },
        ],
    },
    Case {
        target: "x86_64-apple-darwin",
        format: BinaryFormat::MachO,
        arch: Architecture::X86_64,
        text: "__text",
        readonly: "__const",
        relocations: &[RelocationFlags::MachO {
            r_type: macho::X86_64_RELOC_GOT_LOAD,
            r_pcrel: true,
            r_length: 2,
        }],
    },
    Case {
        target: "aarch64-apple-darwin",
        format: BinaryFormat::MachO,
        arch: Architecture::Aarch64,
        text: "__text",
        readonly: "__const",
        relocations: &[
            RelocationFlags::MachO {
                r_type: macho::ARM64_RELOC_GOT_LOAD_PAGE21,
                r_pcrel: true,
                r_length: 2,
            },
            RelocationFlags::MachO {
                r_type: macho::ARM64_RELOC_GOT_LOAD_PAGEOFF12,
                r_pcrel: false,
                r_length: 2,
            },
        ],
    },
    Case {
        target: "x86_64-pc-windows-msvc",
        format: BinaryFormat::Coff,
        arch: Architecture::X86_64,
        text: ".text",
        readonly: ".rdata",
        relocations: &[RelocationFlags::Coff {
            typ: pe::IMAGE_REL_AMD64_REL32,
        }],
    },
];

pub fn check_readonly_objects(stage2: &Compiler, dir: &Path) {
    let output = dir.join("native-readonly.wasm");
    let bytes = stage2
        .build(dir, &[FIXTURE, FIXTURE_WASM], &output)
        .unwrap_or_else(|error| panic!("build native read-only object fixture: {error}"));
    let fixture = Compiler::new("native-readonly", bytes, None);
    let artifact = dir.join("native-readonly.o");
    for case in CASES {
        if artifact.exists() {
            std::fs::remove_file(&artifact).unwrap();
        }
        let status = fixture
            .prepared
            .run(&Ctx {
                args: vec!["native-readonly", case.target, OBJECT_PATH],
                dirs: vec![(dir.to_path_buf(), "/out".into())],
                ..Ctx::default()
            })
            .unwrap_or_else(|error| panic!("emit {}: {error}", case.target));
        assert_eq!(status, 0, "emit {}", case.target);
        check_object(&std::fs::read(&artifact).unwrap(), case);
        if case.format == BinaryFormat::Elf && case.arch == Architecture::X86_64 {
            check_live_load(dir, &artifact);
        }
    }
}

fn check_object(bytes: &[u8], case: &Case) {
    let object = object::File::parse(bytes).unwrap();
    assert_eq!(object.kind(), ObjectKind::Relocatable, "{}", case.target);
    assert_eq!(object.format(), case.format, "{}", case.target);
    assert_eq!(object.architecture(), case.arch, "{}", case.target);

    let readonly = object.section_by_name(case.readonly).unwrap();
    assert_eq!(
        readonly.kind(),
        SectionKind::ReadOnlyData,
        "{}",
        case.target
    );
    assert_eq!(readonly.align(), CONSTANT_ALIGNMENT as u64);
    let data = readonly.data().unwrap();
    assert_eq!(data.len(), CONSTANT_ALIGNMENT + CONSTANT_BYTES.len());
    assert_eq!(&data[..3], b"pad");
    assert!(data[3..CONSTANT_ALIGNMENT].iter().all(|&byte| byte == 0));
    assert_eq!(&data[CONSTANT_ALIGNMENT..], CONSTANT_BYTES);

    let prefixed = case.format == BinaryFormat::MachO;
    let symbol = object
        .symbol_by_name(if prefixed {
            "_constant_value"
        } else {
            "constant_value"
        })
        .unwrap();
    assert!(symbol.is_local());
    assert_eq!(symbol.section_index(), Some(readonly.index()));
    assert_eq!(
        symbol.address() - readonly.address(),
        CONSTANT_ALIGNMENT as u64
    );

    let text = object.section_by_name(case.text).unwrap();
    let mut kinds = Vec::new();
    for (_, relocation) in text.relocations() {
        assert_eq!(
            relocation.target(),
            RelocationTarget::Symbol(symbol.index())
        );
        kinds.push(relocation.flags());
    }
    assert_eq!(kinds, case.relocations, "{}", case.target);
    if case.format == BinaryFormat::Coff {
        let pdata = object.section_by_name(".pdata").unwrap();
        assert!(object.section_by_name(".xdata").is_some());
        assert_eq!(pdata.relocations().count(), 3);
    }
}

fn check_live_load(dir: &Path, artifact: &Path) {
    let source = dir.join("read-constant.c");
    let executable = dir.join("read-constant");
    std::fs::write(
        &source,
        "#include <stdint.h>\n\
         extern uint64_t constant_probe(void);\n\
         int main(void) { return constant_probe() != UINT64_C(0x4847464544434241); }\n",
    )
    .unwrap();
    let link = Command::new("cc")
        .arg(&source)
        .arg(artifact)
        .arg("-o")
        .arg(&executable)
        .output()
        .unwrap();
    assert!(
        link.status.success(),
        "link read-only fixture: {}",
        String::from_utf8_lossy(&link.stderr)
    );
    assert!(Command::new(executable).status().unwrap().success());
}
