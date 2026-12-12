//! Which machine-code backend built a Stage 2 object, and how the gate
//! judges the object (SH7 switch gate, #6826 of #2216).
//!
//! Until the switch, Stage 2 emits native code through Cranelift, and an
//! object is correct when it is byte-identical with the Rust compiler's
//! (also Cranelift). The SH7 backend (packages/vesper-cranelift-native)
//! can never reproduce Cranelift's bytes, so an SH7 object is judged by
//! behaviour: the port crates' tests and the linked-program differentials
//! run on it, with the Cranelift-built object as the reference. Stage 2 has
//! no per-function Cranelift fallback on the SH7 path, so the gate also
//! needs coverage: every listed library must build, and a library the
//! backend declines is a failure, not a fallback.
//!
//! [`BACKEND_ENV`] picks the policy. SH7 requires inspectable builder
//! components and every port must go through one, including ports only
//! reached by the acceptance suites.
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

mod component;

/// Names the backend the builder under test emits with: [`BACKEND_CRANELIFT`]
/// (the default when unset or empty) or [`BACKEND_SH7`].
pub const BACKEND_ENV: &str = "VESPER_STAGE2_BACKEND";
/// Cranelift: objects must equal the Rust compiler's byte for byte.
pub const BACKEND_CRANELIFT: &str = "cranelift";
/// The Vesper backend: objects are judged by behaviour and coverage.
pub const BACKEND_SH7: &str = "sh7";
/// A path the harness writes the SH7 coverage report to ([`Coverage::report`]),
/// so a run's per-library results can be diffed between pull requests and
/// copied to `.aspect/rust-census.axl`.
pub const COVERAGE_REPORT_ENV: &str = "VESPER_STAGE2_COVERAGE_REPORT";

/// The first line of the coverage report: its columns, tab separated.
pub const COVERAGE_HEADER: &str = "library\tstatus\treference_bytes\tstage2_bytes\treason";
/// A coverage row's status for a built object.
const STATUS_BUILT: &str = "built";
/// A coverage row's status for a declined object.
const STATUS_DECLINED: &str = "declined";

/// The machine-code backend of the builder under test.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backend {
    Cranelift,
    Sh7,
}

impl Backend {
    /// The backend a name spells; an error names the choices.
    pub fn parse(name: &str) -> Result<Self, String> {
        match name.trim() {
            "" | BACKEND_CRANELIFT => Ok(Self::Cranelift),
            BACKEND_SH7 => Ok(Self::Sh7),
            other => Err(format!(
                "{BACKEND_ENV}={other}: expected {BACKEND_CRANELIFT} or {BACKEND_SH7}"
            )),
        }
    }

    /// The backend [`BACKEND_ENV`] names; Cranelift when it is unset.
    pub fn from_environment() -> Result<Self, String> {
        match std::env::var(BACKEND_ENV) {
            Ok(name) => Self::parse(&name),
            Err(std::env::VarError::NotPresent) => Ok(Self::Cranelift),
            Err(e) => Err(format!("{BACKEND_ENV}: {e}")),
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Cranelift => BACKEND_CRANELIFT,
            Self::Sh7 => BACKEND_SH7,
        }
    }

    /// Whether an object must equal the Rust compiler's, byte for byte. An
    /// SH7 object is judged by what the tests run on it and by
    /// [`Coverage`] instead.
    pub fn objects_equal_rust(self) -> bool {
        self == Self::Cranelift
    }

    /// Falling back on any port would let the SH7 gate test a reference
    /// object. The Stage 2 object lists specify minimum coverage only.
    pub fn forbids_fallback(self) -> bool {
        self == Self::Sh7
    }

    /// Check the actual component, including the modules inside a composed
    /// builder. The backend environment variable alone is no provenance.
    pub fn verify_builder(self, builder: &Path) -> Result<(), String> {
        if self == Self::Sh7 {
            let bytes =
                std::fs::read(builder).map_err(|e| format!("{}: {e}", builder.display()))?;
            component::check(&bytes)
                .map_err(|e| format!("SH7 builder {}: {e}", builder.display()))?;
        }
        Ok(())
    }

    /// The builder and the executable it produces must both be independent
    /// of the shim. In particular, check the CLI's static link inputs.
    pub(super) fn verify_link_plan(self, plan: &[super::ExeLinkInput]) -> Result<(), String> {
        if self == Self::Sh7 {
            for input in plan {
                let name = match input {
                    super::ExeLinkInput::Library { name, .. } => name.as_str(),
                    super::ExeLinkInput::Object(path) => path
                        .file_name()
                        .and_then(|file| file.to_str())
                        .ok_or_else(|| format!("invalid link input {}", path.display()))?,
                };
                if name.to_ascii_lowercase().contains(component::CRANELIFT) {
                    return Err(format!("SH7 link plan depends on Cranelift: {name}"));
                }
            }
        }
        Ok(())
    }
}

/// What the builder did with one library's object.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ObjectStatus {
    /// An object was written: the sizes of the reference (Rust compiler,
    /// Cranelift) object and of this one. Recorded, not enforced.
    Built { reference: u64, stage2: u64 },
    /// The builder declined, with the first line of its reason.
    Declined { reason: String },
}

/// The per-library outcome of a run: the SH7 coverage of the objects.
#[derive(Debug, Default)]
pub struct Coverage {
    rows: BTreeMap<String, ObjectStatus>,
}

impl Coverage {
    pub fn record_built(&mut self, library: &str, reference: u64, stage2: u64) {
        self.rows.insert(
            library.to_owned(),
            ObjectStatus::Built { reference, stage2 },
        );
    }

    pub fn record_declined(&mut self, library: &str, reason: &str) {
        let reason = reason.lines().next().unwrap_or("").trim().to_owned();
        self.rows
            .insert(library.to_owned(), ObjectStatus::Declined { reason });
    }

    /// The libraries the run covered.
    pub fn total(&self) -> usize {
        self.rows.len()
    }

    /// The libraries whose object was built.
    pub fn built(&self) -> usize {
        self.rows
            .values()
            .filter(|s| matches!(s, ObjectStatus::Built { .. }))
            .count()
    }

    /// The libraries of `required` that were run and were not built, with
    /// the reason. A required library the run did not cover (a filtered or
    /// sharded run) is not listed: the whole run checks the whole list.
    pub fn unbuilt<'a>(&'a self, required: &[&str]) -> Vec<(&'a str, &'a str)> {
        self.rows
            .iter()
            .filter(|(library, _)| required.contains(&library.as_str()))
            .filter_map(|(library, status)| match status {
                ObjectStatus::Declined { reason } => Some((library.as_str(), reason.as_str())),
                ObjectStatus::Built { .. } => None,
            })
            .collect()
    }

    /// Every declined library with its reason, in name order.
    pub fn declined(&self) -> Vec<(&str, &str)> {
        self.rows
            .iter()
            .filter_map(|(library, status)| match status {
                ObjectStatus::Declined { reason } => Some((library.as_str(), reason.as_str())),
                ObjectStatus::Built { .. } => None,
            })
            .collect()
    }

    /// The declined reasons with how many libraries each one declined, most
    /// frequent first (ties in name order): where to work next.
    pub fn reasons(&self) -> Vec<(&str, usize)> {
        let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
        for (_, reason) in self.declined() {
            *counts.entry(reason).or_default() += 1;
        }
        let mut counts: Vec<_> = counts.into_iter().collect();
        counts.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        counts
    }

    /// The report: [`COVERAGE_HEADER`], then one row per library in name
    /// order. A reason holds no tab or newline.
    pub fn report(&self) -> String {
        let mut out = String::new();
        out.push_str(COVERAGE_HEADER);
        out.push('\n');
        for (library, status) in &self.rows {
            match status {
                ObjectStatus::Built { reference, stage2 } => {
                    let _ = writeln!(out, "{library}\t{STATUS_BUILT}\t{reference}\t{stage2}\t");
                }
                ObjectStatus::Declined { reason } => {
                    let reason = reason.replace(['\t', '\n', '\r'], " ");
                    let _ = writeln!(out, "{library}\t{STATUS_DECLINED}\t\t\t{reason}");
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backend_names_parse_and_unset_means_cranelift() {
        assert_eq!(Backend::parse(""), Ok(Backend::Cranelift));
        assert_eq!(Backend::parse(" cranelift "), Ok(Backend::Cranelift));
        assert_eq!(Backend::parse("sh7"), Ok(Backend::Sh7));
        let err = Backend::parse("llvm").unwrap_err();
        assert!(err.contains(BACKEND_ENV) && err.contains("llvm"), "{err}");
        for backend in [Backend::Cranelift, Backend::Sh7] {
            assert_eq!(Backend::parse(backend.name()), Ok(backend));
        }
    }

    #[test]
    fn only_cranelift_objects_must_equal_rusts() {
        assert!(Backend::Cranelift.objects_equal_rust());
        assert!(!Backend::Sh7.objects_equal_rust());
    }

    #[test]
    fn only_sh7_forbids_all_reference_fallbacks() {
        assert!(Backend::Sh7.forbids_fallback());
        assert!(!Backend::Cranelift.forbids_fallback());
    }

    #[test]
    fn sh7_refuses_linking_the_shim_by_library_name_or_object_path() {
        use super::super::ExeLinkInput;
        let c = ExeLinkInput::Library {
            name: "c".into(),
            statically: false,
        };
        Backend::Sh7.verify_link_plan(&[c]).unwrap();
        for input in [
            ExeLinkInput::Library {
                name: "vesper_cranelift_sys".into(),
                statically: true,
            },
            ExeLinkInput::Object("lib/vesper_cranelift_sys.lib".into()),
        ] {
            let plan = [input];
            assert!(
                Backend::Sh7
                    .verify_link_plan(&plan)
                    .unwrap_err()
                    .contains("vesper_cranelift_sys")
            );
            Backend::Cranelift.verify_link_plan(&plan).unwrap();
        }
    }

    fn sample() -> Coverage {
        let mut coverage = Coverage::default();
        coverage.record_built("semver", 1000, 1400);
        coverage.record_declined("aura", "native-lib: no lowering for `bitcast`\nsecond line");
        coverage.record_declined("quarry", "native-lib: no lowering for `bitcast`");
        coverage.record_declined("flux", "the object step trapped");
        coverage
    }

    #[test]
    fn coverage_counts_built_and_declined() {
        let coverage = sample();
        assert_eq!((coverage.total(), coverage.built()), (4, 1));
        assert_eq!(
            coverage.declined(),
            vec![
                ("aura", "native-lib: no lowering for `bitcast`"),
                ("flux", "the object step trapped"),
                ("quarry", "native-lib: no lowering for `bitcast`"),
            ]
        );
    }

    #[test]
    fn reasons_rank_the_most_declined_first() {
        assert_eq!(
            sample().reasons(),
            vec![
                ("native-lib: no lowering for `bitcast`", 2),
                ("the object step trapped", 1),
            ]
        );
    }

    #[test]
    fn unbuilt_lists_only_required_libraries_the_run_covered() {
        let coverage = sample();
        // `semver` built; `aura` and `flux` were required and declined;
        // `quarry` was not required; `loom` was required but not run.
        assert_eq!(
            coverage.unbuilt(&["semver", "aura", "flux", "loom"]),
            vec![
                ("aura", "native-lib: no lowering for `bitcast`"),
                ("flux", "the object step trapped"),
            ]
        );
        assert!(coverage.unbuilt(&["semver"]).is_empty());
    }

    #[test]
    fn a_later_record_replaces_an_earlier_one() {
        let mut coverage = sample();
        coverage.record_built("aura", 10, 12);
        assert_eq!(coverage.built(), 2);
        assert_eq!(coverage.declined().len(), 2);
    }

    #[test]
    fn the_report_has_a_header_and_one_row_per_library() {
        let mut coverage = sample();
        coverage.record_declined("tabs", "a\treason\twith tabs");
        let report = coverage.report();
        let lines: Vec<_> = report.lines().collect();
        assert_eq!(lines[0], COVERAGE_HEADER);
        assert_eq!(lines.len(), 1 + coverage.total());
        assert!(lines.contains(&"semver\tbuilt\t1000\t1400\t"));
        assert!(lines.contains(&"aura\tdeclined\t\t\tnative-lib: no lowering for `bitcast`"));
        assert!(lines.contains(&"tabs\tdeclined\t\t\ta reason with tabs"));
        for line in &lines {
            assert_eq!(line.split('\t').count(), 5, "{line:?}");
        }
        let names: Vec<_> = lines[1..]
            .iter()
            .map(|l| l.split('\t').next().unwrap())
            .collect();
        let mut sorted = names.clone();
        sorted.sort();
        assert_eq!(names, sorted);
    }
}
