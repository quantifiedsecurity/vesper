//! SH7 qualification checks the builder's interface, including any nested
//! components linked by `wac plug`. A byte search would also match data
//! such as the compiler's table of names for generating WIT.
use wasmparser::{ComponentAlias, ComponentExternalKind, ExternalKind, Parser, Payload};

pub(super) const CRANELIFT: &str = "cranelift";
const VCL_WIT: &str = "vcl-";
const VCL_C: &str = "vcl_";
const COMMAND: &str = "wasi:cli/run@0.2.0";
const RUN: &str = "wasi:cli/run@0.2.0#run";
const ROOT: usize = 0;
type Check = Result<(), Box<dyn std::error::Error>>;

fn check_name(name: &str) -> Check {
    if name.contains(CRANELIFT) || name.starts_with(VCL_WIT) || name.starts_with(VCL_C) {
        return Err(format!("uses Cranelift interface {name:?}").into());
    }
    Ok(())
}

/// Wasmtime validates and executes the command. Inspect the original Wasm
/// before that happens, since precompiled native artifacts hide the imports.
pub(super) fn check(bytes: &[u8]) -> Check {
    if !Parser::is_component(bytes) {
        return Err("expected a raw WebAssembly component for SH7 qualification".into());
    }
    let mut depth = ROOT;
    let mut command = false;
    let mut run = false;
    for payload in Parser::new(0).parse_all(bytes) {
        match payload? {
            Payload::ModuleSection { .. } | Payload::ComponentSection { .. } => depth += 1,
            Payload::End(_) if depth > ROOT => depth -= 1,
            Payload::ImportSection(imports) => {
                for import in imports.into_imports() {
                    let import = import?;
                    check_name(import.module)?;
                    check_name(import.name)?;
                }
            }
            Payload::ExportSection(exports) => {
                for export in exports {
                    let export = export?;
                    check_name(export.name)?;
                    run |= export.name == RUN && export.kind == ExternalKind::Func;
                }
            }
            Payload::ComponentImportSection(imports) => {
                for import in imports {
                    let name = import?.name;
                    check_name(name.name)?;
                    if let Some(interface) = name.implements {
                        check_name(interface)?;
                    }
                }
            }
            Payload::ComponentExportSection(exports) => {
                for export in exports {
                    let export = export?;
                    check_name(export.name.name)?;
                    if let Some(interface) = export.name.implements {
                        check_name(interface)?;
                    }
                    command |= depth == ROOT
                        && export.kind == ComponentExternalKind::Instance
                        && export.name.full_name() == COMMAND;
                }
            }
            Payload::ComponentAliasSection(aliases) => {
                for alias in aliases {
                    match alias? {
                        ComponentAlias::InstanceExport { name, .. }
                        | ComponentAlias::CoreInstanceExport { name, .. } => check_name(name)?,
                        ComponentAlias::Outer { .. } => {}
                    }
                }
            }
            _ => {}
        }
    }
    if !command || !run {
        return Err(
            format!("expected a Stage 2 command exporting {COMMAND} with core {RUN}").into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn command_with(extra: &str) -> Vec<u8> {
        wat::parse_str(format!(
            r#"(component
                {extra}
                (core module (func (export "{RUN}")))
                (instance (export "{COMMAND}")))"#
        ))
        .unwrap()
    }

    #[test]
    fn inspects_interfaces_instead_of_compiler_data() {
        let builder = command_with(
            r#"(core module (memory 1) (data (i32.const 0) "vesper:cranelift/vcl@0.1.0"))"#,
        );
        check(&builder).unwrap();
        assert!(check(&builder[..builder.len() - 1]).is_err());
    }

    #[test]
    fn rejects_vcl_even_when_composed() {
        for extra in [
            r#"(import "vesper:cranelift/vcl@0.1.0" (instance))"#,
            r#"(component (instance (export "vesper:cranelift/vcl@0.1.0")))"#,
            r#"(component (core module (import "env" "vcl_module_new" (func))))"#,
            r#"(core module (func (export "vcl-module-new")))"#,
        ] {
            let error = check(&command_with(extra)).unwrap_err().to_string();
            assert!(error.contains("Cranelift interface"), "{extra}: {error}");
        }
    }

    #[test]
    fn rejects_native_artifacts_and_missing_command_exports() {
        assert!(check(b"\x7fELF").is_err());
        assert!(check(&wat::parse_str("(module)").unwrap()).is_err());
        let nested = format!(
            r#"(component
                (component (instance (export "{COMMAND}")))
                (core module (func (export "{RUN}"))))"#
        );
        assert!(check(&wat::parse_str(nested).unwrap()).is_err());
        let no_run = format!("(component (instance (export \"{COMMAND}\")))");
        assert!(check(&wat::parse_str(no_run).unwrap()).is_err());
    }
}
