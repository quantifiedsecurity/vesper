//! In addition to the mandatory recording-linker checks, run both objects
//! where cross toolchains are available. VESPER_CROSS_RUNNERS is a JSON
//! object keyed by target triple. Each value contains two argument arrays,
//! e.g. {"link":["riscv64-linux-gnu-gcc","-static"],"run":["qemu-riscv64"]}.
//! Commands are executed directly, without a shell or generated scripts.
use super::{CROSS_TARGETS, ExeLinkInput, LINK_MATH, OUTPUT_FLAG, checked, run, stage2};
use std::collections::BTreeMap;
use std::path::Path;
use std::process::{Command, Output};

const ENV: &str = "VESPER_CROSS_RUNNERS";
const LINK: &str = "link";
const RUN: &str = "run";

pub(super) struct Tools {
    link: Vec<String>,
    run: Vec<String>,
}

pub(super) fn configured() -> Result<BTreeMap<String, Tools>, String> {
    match std::env::var(ENV) {
        Ok(config) => parse(&config),
        Err(std::env::VarError::NotPresent) => Ok(BTreeMap::new()),
        Err(error) => Err(format!("{ENV}: {error}")),
    }
}

fn parse(config: &str) -> Result<BTreeMap<String, Tools>, String> {
    let config: BTreeMap<String, BTreeMap<String, Vec<String>>> =
        serde_json::from_str(config).map_err(|e| format!("{ENV}: {e}"))?;
    if config.is_empty() {
        return Err(format!("{ENV}: no targets requested"));
    }
    let mut tools = BTreeMap::new();
    for (target, mut commands) in config {
        if !CROSS_TARGETS.iter().any(|(name, _)| *name == target) {
            return Err(format!("{ENV}: unknown target {target}"));
        }
        let mut required = |key| {
            commands
                .remove(key)
                .filter(|args| args.first().is_some_and(|s| !s.is_empty()))
                .ok_or_else(|| format!("{ENV}: missing {key} command for {target}"))
        };
        let pair = Tools {
            link: required(LINK)?,
            run: required(RUN)?,
        };
        if !commands.is_empty() {
            return Err(format!("{ENV}: unrecognized commands for {target}"));
        }
        tools.insert(target, pair);
    }
    Ok(tools)
}

impl Tools {
    pub(super) fn linker(&self) -> Command {
        let mut command = Command::new(&self.link[0]);
        command.args(&self.link[1..]);
        command
    }

    pub(super) fn run_program(&self, exe: &Path) -> Result<Output, String> {
        run(Command::new(&self.run[0]).args(&self.run[1..]).arg(exe))
    }

    fn execute(&self, object: &Path, plan: &[ExeLinkInput], exe: &Path) -> Result<Output, String> {
        let mut command = self.linker();
        command.arg("-O2").arg(object);
        for input in plan {
            if let ExeLinkInput::Object(path) = input {
                command.arg(path);
            }
        }
        command.arg(OUTPUT_FLAG).arg(exe);
        stage2::unix_libraries(&mut command, plan, &[], false);
        checked(command.arg(LINK_MATH))?;
        if !exe.is_file() {
            return Err(format!("cross linker did not write {}", exe.display()));
        }
        self.run_program(exe)
    }

    pub(super) fn compare(
        &self,
        dir: &Path,
        object: &Path,
        reference: &Path,
        plan: &[ExeLinkInput],
    ) -> Result<(), String> {
        let oracle = self.execute(reference, plan, &dir.join("reference-cross"))?;
        let candidate = self.execute(object, plan, &dir.join("stage2-cross"))?;
        if oracle.status.code().is_none() || oracle != candidate || !oracle.stderr.is_empty() {
            return Err(format!(
                "cross execution: reference {oracle:?}, candidate {candidate:?}"
            ));
        }
        eprintln!("{}: both cross executables matched", dir.display());
        Ok(())
    }
}

#[test]
fn configured_cross_execution_requires_both_tools_and_a_known_target() {
    let target = CROSS_TARGETS[0].0;
    let valid = serde_json::json!({target: {"link": ["cc", "-static"], "run": ["runner"]}});
    assert!(parse(&valid.to_string()).unwrap().contains_key(target));
    for bad in [
        serde_json::json!({}),
        serde_json::json!({"other": {"link":["cc"], "run":["runner"]}}),
        serde_json::json!({target: {"run": ["runner"]}}),
        serde_json::json!({target: {"link": ["cc"], "run": []}}),
    ] {
        assert!(parse(&bad.to_string()).is_err());
    }
}
