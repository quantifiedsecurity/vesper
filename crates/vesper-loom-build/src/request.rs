//! Versioned build requests and their validation.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::{Deserialize, Serialize};
use vesper_loom_sandbox::transport::PROTOCOL_VERSION;
use vesper_loom_sandbox::{
    Determinism, Invocation, OUTPUT_GUEST_PATH, ResourceLimits, StepKind, TransportLimits, classify,
};

use crate::binding;
use crate::error::RequestError;

/// Version of [`BuildRequest`] (and of the JSON request file).
pub const BUILD_REQUEST_VERSION: u32 = 1;

/// Characters of a rejected value quoted in the error.
const MALFORMED_VALUE_PREVIEW_CHARS: usize = 64;

/// Network authority requested for the step. Only `Denied` exists in the
/// sandbox; `Allowed` is representable so that a request asking for it is
/// rejected explicitly instead of being silently downgraded.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum NetworkPolicy {
    #[default]
    Denied,
    Allowed,
}

/// One declared, read-only input directory.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InputSpec {
    /// Absolute, normalized guest path such as `/in/proto`.
    pub guest_path: String,
    /// Host directory to snapshot. It is never mounted itself.
    pub host_path: PathBuf,
}

/// A build-step request. Every field is part of the derivation key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BuildRequest {
    pub version: u32,
    /// `wasm32-wasip2` component exporting `vesper:sandbox/step@0.1.0`.
    pub component: Vec<u8>,
    /// Must be `StepKind::BuildScript` at the current protocol version.
    pub invocation: Invocation,
    pub inputs: Vec<InputSpec>,
    /// The build target the step is producing for, when it matters.
    pub target: Option<String>,
    /// Builder options passed through to the key (feature sets, profiles).
    pub options: BTreeMap<String, String>,
    pub determinism: Determinism,
    pub limits: ResourceLimits,
    pub network: NetworkPolicy,
}

/// Status codes returned by `binding::build_request_header_check`.
const HEADER_BAD_VERSION: u64 = 1;
const HEADER_BAD_PROTOCOL: u64 = 2;
const HEADER_BAD_STEP: u64 = 3;
const HEADER_BAD_NETWORK: u64 = 4;
const HEADER_NOT_COMPONENT: u64 = 5;

impl BuildRequest {
    /// A `BuildScript` request with default limits and determinism.
    pub fn build_script(component: Vec<u8>, entry: impl Into<String>) -> Self {
        BuildRequest {
            version: BUILD_REQUEST_VERSION,
            component,
            invocation: Invocation::new(StepKind::BuildScript, entry),
            inputs: Vec::new(),
            target: None,
            options: BTreeMap::new(),
            determinism: Determinism::default(),
            limits: ResourceLimits::default(),
            network: NetworkPolicy::Denied,
        }
    }

    pub fn with_args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<String>,
    {
        self.invocation = self.invocation.with_args(args);
        self
    }

    pub fn with_input(
        mut self,
        guest_path: impl Into<String>,
        host_path: impl Into<PathBuf>,
    ) -> Self {
        self.inputs.push(InputSpec {
            guest_path: guest_path.into(),
            host_path: host_path.into(),
        });
        self
    }

    pub fn with_target(mut self, target: impl Into<String>) -> Self {
        self.target = Some(target.into());
        self
    }

    pub fn with_option(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.options.insert(key.into(), value.into());
        self
    }

    /// Checks everything that can be checked without touching input
    /// contents. Called by the runner before any snapshot or execution.
    pub fn validate(&self) -> Result<(), RequestError> {
        match binding::build_request_header_check(
            self.version == BUILD_REQUEST_VERSION,
            self.invocation.protocol_version == PROTOCOL_VERSION,
            self.invocation.step == StepKind::BuildScript,
            self.network == NetworkPolicy::Denied,
            &self.component,
        ) {
            0 => {}
            HEADER_BAD_VERSION => {
                return Err(RequestError::UnsupportedVersion {
                    found: self.version,
                    supported: BUILD_REQUEST_VERSION,
                });
            }
            HEADER_BAD_PROTOCOL => {
                return Err(RequestError::UnsupportedProtocol {
                    found: self.invocation.protocol_version,
                    supported: PROTOCOL_VERSION,
                });
            }
            HEADER_BAD_STEP => return Err(RequestError::UnsupportedStep(self.invocation.step)),
            HEADER_BAD_NETWORK => {
                return Err(RequestError::IncompatiblePolicy(
                    "network access cannot be granted: the sandbox has no network mode".into(),
                ));
            }
            HEADER_NOT_COMPONENT => {
                return Err(RequestError::NotAComponent(classify(&self.component)));
            }
            _ => return Err(RequestError::NotAComponent(classify(&self.component))),
        }
        label("entry", &self.invocation.entry, false)?;
        for arg in &self.invocation.args {
            label("argument", arg, true)?;
        }
        if let Some(t) = &self.target {
            label("target", t, false)?;
        }
        for (k, v) in &self.options {
            label("option key", k, false)?;
            label("option value", v, true)?;
        }
        check_limits(&self.limits)?;
        self.check_mounts()
    }

    fn check_mounts(&self) -> Result<(), RequestError> {
        guest_path(OUTPUT_GUEST_PATH)?;
        let mut seen: Vec<(&str, PathBuf)> = Vec::new();
        for spec in &self.inputs {
            guest_path(&spec.guest_path)?;
            label("guest path", &spec.guest_path, false)?;
            if binding::build_guest_paths_overlap(&spec.guest_path, OUTPUT_GUEST_PATH) {
                return Err(RequestError::MountOverlapsOutput(spec.guest_path.clone()));
            }
            let meta = std::fs::symlink_metadata(&spec.host_path).map_err(|e| {
                RequestError::InputUnavailable {
                    host_path: spec.host_path.clone(),
                    reason: e.to_string(),
                }
            })?;
            if !meta.is_dir() {
                return Err(RequestError::InputNotDirectory(spec.host_path.clone()));
            }
            let canon =
                spec.host_path
                    .canonicalize()
                    .map_err(|e| RequestError::InputUnavailable {
                        host_path: spec.host_path.clone(),
                        reason: e.to_string(),
                    })?;
            for (other, other_canon) in &seen {
                if binding::build_guest_paths_overlap(other, &spec.guest_path) {
                    return Err(RequestError::OverlappingMounts {
                        first: (*other).to_owned(),
                        second: spec.guest_path.clone(),
                    });
                }
                if binding::build_paths_overlap_sym(
                    canon.starts_with(other_canon),
                    other_canon.starts_with(&canon),
                ) {
                    return Err(RequestError::OverlappingHostInputs {
                        first: other_canon.clone(),
                        second: canon,
                    });
                }
            }
            seen.push((&spec.guest_path, canon));
        }
        Ok(())
    }

    /// Canonical host paths of the declared inputs (after `validate`).
    pub(crate) fn canonical_inputs(&self) -> Result<Vec<PathBuf>, RequestError> {
        self.inputs
            .iter()
            .map(|s| {
                s.host_path
                    .canonicalize()
                    .map_err(|e| RequestError::InputUnavailable {
                        host_path: s.host_path.clone(),
                        reason: e.to_string(),
                    })
            })
            .collect()
    }
}

fn label(field: &'static str, value: &str, allow_empty: bool) -> Result<(), RequestError> {
    if !binding::build_label_ok(value, allow_empty) {
        return Err(RequestError::Malformed {
            field,
            value: value.chars().take(MALFORMED_VALUE_PREVIEW_CHARS).collect(),
        });
    }
    Ok(())
}

/// Names of the limits `build_zero_limit` reports, in its 1-based order.
const ZERO_LIMIT_FIELDS: [&str; 6] = [
    "fuel",
    "max_memory_bytes",
    "max_instances",
    "max_stdio_bytes",
    "max_output_entries",
    "wall_clock_backstop",
];

fn check_limits(l: &ResourceLimits) -> Result<(), RequestError> {
    let backstop_ns = u64::try_from(l.wall_clock_backstop.as_nanos()).unwrap_or(u64::MAX);
    let zero = binding::build_zero_limit(
        l.fuel,
        l.max_memory_bytes as u64,
        l.max_instances as u64,
        l.max_stdio_bytes as u64,
        l.max_output_entries as u64,
        backstop_ns,
    );
    match usize::try_from(zero).ok().and_then(|k| k.checked_sub(1)) {
        None => Ok(()),
        Some(index) => Err(RequestError::ZeroLimit(ZERO_LIMIT_FIELDS[index])),
    }
}

fn guest_path(path: &str) -> Result<(), RequestError> {
    if !binding::build_guest_path_ok(path) {
        return Err(RequestError::InvalidGuestPath(path.to_owned()));
    }
    Ok(())
}

// --------------------------------------------------------------------------
// JSON request file
// --------------------------------------------------------------------------

/// Optional overrides of [`ResourceLimits`]; omitted fields keep defaults.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LimitsFile {
    pub fuel: Option<u64>,
    pub max_memory_bytes: Option<usize>,
    pub max_table_elements: Option<usize>,
    pub max_instances: Option<usize>,
    pub max_memories: Option<usize>,
    pub max_tables: Option<usize>,
    pub max_stdio_bytes: Option<usize>,
    pub max_output_bytes: Option<u64>,
    pub max_output_entries: Option<usize>,
    pub wall_clock_backstop_ms: Option<u64>,
    pub transport: Option<TransportLimits>,
}

impl LimitsFile {
    fn apply(&self) -> ResourceLimits {
        let d = ResourceLimits::default();
        ResourceLimits {
            fuel: self.fuel.unwrap_or(d.fuel),
            max_memory_bytes: self.max_memory_bytes.unwrap_or(d.max_memory_bytes),
            max_table_elements: self.max_table_elements.unwrap_or(d.max_table_elements),
            max_instances: self.max_instances.unwrap_or(d.max_instances),
            max_memories: self.max_memories.unwrap_or(d.max_memories),
            max_tables: self.max_tables.unwrap_or(d.max_tables),
            max_stdio_bytes: self.max_stdio_bytes.unwrap_or(d.max_stdio_bytes),
            max_output_bytes: self.max_output_bytes.unwrap_or(d.max_output_bytes),
            max_output_entries: self.max_output_entries.unwrap_or(d.max_output_entries),
            wall_clock_backstop: self
                .wall_clock_backstop_ms
                .map(Duration::from_millis)
                .unwrap_or(d.wall_clock_backstop),
            transport: self.transport.unwrap_or(d.transport),
        }
    }
}

/// On-disk form of a request. Relative paths are resolved against the
/// directory containing the request file.
///
/// ```json
/// { "version": 1, "component": "step.component.wasm", "entry": "codegen",
///   "args": ["/in/proto/schema.txt", "/out/generated.vsp"],
///   "inputs": [{ "guest_path": "/in/proto", "host_path": "proto" }] }
/// ```
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestFile {
    pub version: u32,
    pub component: PathBuf,
    /// `build-script` (default); macro kinds are rejected by validation.
    #[serde(default = "default_step")]
    pub step: StepName,
    pub entry: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub inputs: Vec<InputSpec>,
    #[serde(default)]
    pub target: Option<String>,
    #[serde(default)]
    pub options: BTreeMap<String, String>,
    #[serde(default)]
    pub determinism: Option<Determinism>,
    #[serde(default)]
    pub limits: LimitsFile,
    #[serde(default)]
    pub network: NetworkPolicy,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum StepName {
    BuildScript,
    ProcMacro,
    DeriveMacro,
}

fn default_step() -> StepName {
    StepName::BuildScript
}

impl RequestFile {
    /// Parses a request file. The version is checked before the rest of the
    /// document, so a future format reports `UnsupportedVersion` rather than
    /// an unknown-field error.
    pub fn parse(text: &str) -> Result<Self, RequestError> {
        let value: serde_json::Value =
            serde_json::from_str(text).map_err(|e| RequestError::Json(e.to_string()))?;
        let version = value
            .get("version")
            .ok_or_else(|| RequestError::Json("missing `version`".into()))?
            .as_u64()
            .ok_or_else(|| RequestError::Json("`version` is not an unsigned integer".into()))?;
        if !binding::build_request_version_ok(version) {
            return Err(RequestError::UnsupportedVersion {
                found: binding::build_clamp_u32(version) as u32,
                supported: BUILD_REQUEST_VERSION,
            });
        }
        serde_json::from_value(value).map_err(|e| RequestError::Json(e.to_string()))
    }

    /// Loads a request file and the component it names.
    pub fn load(path: &Path) -> Result<BuildRequest, RequestError> {
        let text = std::fs::read_to_string(path).map_err(|e| RequestError::InputUnavailable {
            host_path: path.to_owned(),
            reason: e.to_string(),
        })?;
        let base = path.parent().unwrap_or(Path::new("."));
        Self::parse(&text)?.into_request(base)
    }

    pub fn into_request(self, base: &Path) -> Result<BuildRequest, RequestError> {
        let resolve = |p: &Path| {
            if p.is_absolute() {
                p.to_owned()
            } else {
                base.join(p)
            }
        };
        let component_path = resolve(&self.component);
        let component =
            std::fs::read(&component_path).map_err(|e| RequestError::InputUnavailable {
                host_path: component_path.clone(),
                reason: e.to_string(),
            })?;
        let step_id = match self.step {
            StepName::BuildScript => 0,
            StepName::ProcMacro => 1,
            StepName::DeriveMacro => 2,
        };
        let step = match crate::binding::build_request_step_kind_id(step_id) {
            0 => StepKind::BuildScript,
            1 => StepKind::ProcMacro,
            2 => StepKind::DeriveMacro,
            _ => unreachable!("unexpected step kind id"),
        };
        Ok(BuildRequest {
            version: self.version,
            component,
            invocation: Invocation::new(step, self.entry).with_args(self.args),
            inputs: self
                .inputs
                .into_iter()
                .map(|i| InputSpec {
                    guest_path: i.guest_path,
                    host_path: resolve(&i.host_path),
                })
                .collect(),
            target: self.target,
            options: self.options,
            determinism: self.determinism.unwrap_or_default(),
            limits: self.limits.apply(),
            network: self.network,
        })
    }
}
