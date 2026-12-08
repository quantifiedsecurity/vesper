//! The ISA an empty triple means: the host's (#6560).
//!
//! Natively that is `cranelift_native`'s ISA, the machine's triple with the
//! CPU features it detects, as the Rust compiler's default (no `--target`)
//! build uses. A Wasm sandbox has no machine to detect, so its embedder names
//! the host: the triple in [`HOST_TRIPLE_ENV`] and that CPU's Cranelift ISA
//! settings in [`HOST_SETTINGS_ENV`], which [`detected_host`] reads on the
//! embedder's machine. With both, a Wasm-hosted Cranelift's host-default
//! object is the native one byte for byte. Without the settings it builds the
//! triple's baseline ISA, so its output does not depend on the machine.

use cranelift_codegen::isa;
use cranelift_codegen::settings::Configurable;

/// Under Wasm, the triple an empty triple means.
pub const HOST_TRIPLE_ENV: &str = "VESPER_CRANELIFT_HOST";
/// Under Wasm, the host CPU's Cranelift ISA settings: `name=value` pairs
/// separated as a module's flags are (`;` or a newline).
pub const HOST_SETTINGS_ENV: &str = "VESPER_CRANELIFT_HOST_SETTINGS";
/// What [`detected_host`] puts between two settings.
#[cfg(not(target_family = "wasm"))]
const SETTING_SEPARATOR: &str = ";";

/// The host an embedder names to a Wasm-hosted Cranelift.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DetectedHost {
    /// The host's target triple.
    pub triple: String,
    /// The ISA settings the host's CPU changes from the triple's baseline.
    pub settings: String,
}

impl DetectedHost {
    /// The environment variables that name this host, as `(name, value)`.
    pub fn env(&self) -> [(&'static str, &str); 2] {
        [
            (HOST_TRIPLE_ENV, &self.triple),
            (HOST_SETTINGS_ENV, &self.settings),
        ]
    }
}

/// This machine as `cranelift_native` sees it: its triple, and each ISA
/// setting whose detected value differs from the triple's baseline ISA.
#[cfg(not(target_family = "wasm"))]
pub fn detected_host() -> Result<DetectedHost, String> {
    let native = cranelift_native::builder()?;
    let triple = native.triple().clone();
    let baseline = isa_settings(&isa::lookup(triple.clone()).map_err(|e| e.to_string())?)?;
    let settings = isa_settings(&native)?
        .into_iter()
        .filter(|setting| !baseline.contains(setting))
        .collect::<Vec<_>>()
        .join(SETTING_SEPARATOR);
    Ok(DetectedHost {
        triple: triple.to_string(),
        settings,
    })
}

/// The ISA settings of what `builder` finishes, as `name=value`.
#[cfg(not(target_family = "wasm"))]
pub(crate) fn isa_settings(builder: &isa::Builder) -> Result<Vec<String>, String> {
    use cranelift_codegen::settings;
    let isa = builder
        .finish(settings::Flags::new(settings::builder()))
        .map_err(|e| e.to_string())?;
    Ok(isa
        .isa_flags()
        .iter()
        .map(|value| format!("{}={}", value.name, value.value_string()))
        .collect())
}

/// The ISA builder of `triple` with the host `settings` (as in
/// [`HOST_SETTINGS_ENV`]) set on it: what a Wasm-hosted Cranelift builds for
/// an empty triple.
pub fn builder_with_settings(triple: &str, settings: &str) -> Result<isa::Builder, String> {
    let t: target_lexicon::Triple = triple.parse().map_err(|e| format!("triple: {e}"))?;
    let mut builder = isa::lookup(t).map_err(|e| e.to_string())?;
    for setting in settings
        .split(crate::FLAG_SEPARATORS)
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        let (name, value) = setting
            .split_once('=')
            .ok_or_else(|| format!("{HOST_SETTINGS_ENV}: '{setting}' is not name=value"))?;
        builder
            .set(name.trim(), value.trim())
            .map_err(|e| format!("{HOST_SETTINGS_ENV} {name}: {e}"))?;
    }
    Ok(builder)
}

#[cfg(not(target_family = "wasm"))]
pub(crate) fn host_isa_builder() -> Result<isa::Builder, String> {
    cranelift_native::builder().map_err(str::to_string)
}

#[cfg(target_family = "wasm")]
pub(crate) fn host_isa_builder() -> Result<isa::Builder, String> {
    let triple = std::env::var(HOST_TRIPLE_ENV)
        .map_err(|_| format!("no host ISA under Wasm: set {HOST_TRIPLE_ENV} or name the triple"))?;
    let settings = std::env::var(HOST_SETTINGS_ENV).unwrap_or_default();
    builder_with_settings(&triple, &settings)
}

#[cfg(all(test, not(target_family = "wasm")))]
mod tests {
    use super::*;

    #[test]
    fn the_detected_settings_rebuild_the_native_isa() {
        let host = detected_host().unwrap();
        let rebuilt = builder_with_settings(&host.triple, &host.settings).unwrap();
        let native = cranelift_native::builder().unwrap();
        assert_eq!(
            isa_settings(&rebuilt).unwrap(),
            isa_settings(&native).unwrap(),
            "settings {:?}",
            host.settings
        );
    }

    #[test]
    fn no_settings_is_the_baseline_isa() {
        let host = detected_host().unwrap();
        let t: target_lexicon::Triple = host.triple.parse().unwrap();
        assert_eq!(
            isa_settings(&builder_with_settings(&host.triple, "").unwrap()).unwrap(),
            isa_settings(&isa::lookup(t).unwrap()).unwrap()
        );
    }

    #[test]
    fn a_bad_setting_names_the_variable() {
        let host = detected_host().unwrap();
        let unknown = builder_with_settings(&host.triple, "no_such_setting=true")
            .err()
            .unwrap();
        assert!(
            unknown.starts_with(&format!("{HOST_SETTINGS_ENV} no_such_setting:")),
            "{unknown}"
        );
        let bare = builder_with_settings(&host.triple, "has_lse")
            .err()
            .unwrap();
        assert!(bare.contains("is not name=value"), "{bare}");
    }
}
