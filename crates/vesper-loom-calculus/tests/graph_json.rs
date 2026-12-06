//! The Vesper graph JSON writer (`graph_json.ves`, through
//! `PackageGraph::canonical_json`) against `serde_json::to_string` of the
//! same graph (#965): generated graphs whose strings need every kind of JSON
//! escape and whose versions and requirements use every SemVer form, and
//! the graphs `validate_solution` builds.
#![cfg(vesper_port)]

use semver::{Version, VersionReq};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use vesper_loom_calculus::*;

/// Generated graphs per seed.
const CASES: usize = 300;

/// The leak check counts the port's live allocations process-wide, so the
/// tests of this file run one at a time.
static SERIAL: Mutex<()> = Mutex::new(());

struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.0 = x;
        x
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn chance(&mut self, percent: u64) -> bool {
        self.next() % 100 < percent
    }
    fn pick<'a>(&mut self, xs: &[&'a str]) -> &'a str {
        xs[self.below(xs.len())]
    }
    fn some(&mut self, xs: &[&str], max: usize) -> BTreeSet<String> {
        let n = self.below(max + 1);
        (0..n).map(|_| self.pick(xs).to_owned()).collect()
    }
}

const NAMES: &[&str] = &["@org/app", "@org/core", "@b/x", "@z/y-1", "std/bytes"];
/// Strings whose JSON needs each escape serde_json writes (quote,
/// backslash, the short control escapes, `\u00XX`) and some it does not
/// (DEL, `/`, non-ASCII, U+2028).
const TEXT: &[&str] = &[
    "",
    "Net",
    "Ffi[codec]",
    "quote\"d",
    "back\\slash",
    "line\nfeed",
    "\r\t\u{8}\u{c}",
    "\u{0}\u{1}\u{1f}",
    "del\u{7f}",
    "a/b",
    "caf\u{e9}",
    "\u{2028}\u{2029}",
    "\u{1F980} crab",
];
const VERSIONS: &[&str] = &[
    "0.0.0",
    "1.2.3",
    "18446744073709551615.0.1",
    "1.0.0-alpha.1",
    "1.0.0-0.3.7",
    "1.0.0-x-y-z.--",
    "1.0.0+build.5",
    "1.0.0-rc.1+sha.5114f85",
    "2.0.0+00",
];
const REQS: &[&str] = &[
    "*",
    "1.*",
    "1.2.*",
    "1.x",
    "1.2.X",
    "=1.2.3",
    "=1.2.3-alpha.1",
    ">1",
    ">=1.2",
    "<2.0.0",
    "<=1.2.3-rc.1",
    "~1",
    "~1.2",
    "~1.2.3-beta",
    "^0.9.2",
    "^0.0",
    "1",
    "1.2",
    "1.2.3",
    ">=1.2.3, <2",
    ">1.0, <1.5",
    "  >= 1.2 ,  < 3  ",
];

fn version(rng: &mut Rng) -> Version {
    Version::parse(rng.pick(VERSIONS)).unwrap()
}

fn req(rng: &mut Rng) -> VersionReq {
    VersionReq::parse(rng.pick(REQS)).unwrap()
}

fn name(s: &str) -> PackageName {
    PackageName::parse(s).unwrap()
}

fn node(rng: &mut Rng) -> PackageNode {
    let dependencies = (0..rng.below(4))
        .map(|_| DependencyEdge {
            package: name(rng.pick(NAMES)),
            requirement: req(rng),
            allowed_capabilities: rng.some(TEXT, 3),
            requested_features: rng.some(TEXT, 2),
        })
        .collect();
    let system_dependencies = (0..rng.below(3))
        .map(|_| SystemEdge {
            name: rng.pick(TEXT).to_owned(),
            requirement: rng.pick(TEXT).to_owned(),
        })
        .collect();
    PackageNode {
        version: version(rng),
        features: rng.some(TEXT, 3),
        capability_ceiling: rng.some(TEXT, 3),
        required_capabilities: rng.some(TEXT, 3),
        forbid_unsafe_ffi: rng.chance(50),
        dependencies,
        system_dependencies,
    }
}

fn graph(rng: &mut Rng) -> PackageGraph {
    let packages: BTreeMap<PackageName, PackageNode> = (0..rng.below(5))
        .map(|_| (name(rng.pick(NAMES)), node(rng)))
        .collect();
    let roots = (0..rng.below(3)).map(|_| name(rng.pick(NAMES))).collect();
    let system_packages = (0..rng.below(3))
        .map(|_| (rng.pick(TEXT).to_owned(), version(rng)))
        .collect();
    PackageGraph {
        schema_version: if rng.chance(90) {
            SCHEMA_VERSION
        } else {
            u32::MAX
        },
        roots,
        packages,
        system_packages,
    }
}

/// The graphs whose JSON differs, with both texts.
fn diffs(graphs: &[PackageGraph]) -> Vec<String> {
    let mut out = vec![];
    for g in graphs {
        let want = serde_json::to_string(g).unwrap();
        let got = g.canonical_json().unwrap();
        if got != want {
            out.push(format!("on {g:?}\n  vesper {got}\n  rust   {want}"));
        }
    }
    out
}

fn assert_same(what: &str, graphs: &[PackageGraph]) {
    let d = diffs(graphs);
    assert!(
        d.is_empty(),
        "{what}: {} of {} graphs differ; first:\n{}",
        d.len(),
        graphs.len(),
        d[0]
    );
}

#[test]
fn every_requirement_and_version_form_prints_like_semver() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut packages = BTreeMap::new();
    for (i, v) in VERSIONS.iter().enumerate() {
        let dependencies = REQS
            .iter()
            .map(|r| DependencyEdge {
                package: name("@org/core"),
                requirement: VersionReq::parse(r).unwrap(),
                allowed_capabilities: BTreeSet::new(),
                requested_features: BTreeSet::new(),
            })
            .collect();
        packages.insert(
            name(&format!("@org/p{i}")),
            PackageNode {
                version: Version::parse(v).unwrap(),
                features: BTreeSet::new(),
                capability_ceiling: BTreeSet::new(),
                required_capabilities: BTreeSet::new(),
                forbid_unsafe_ffi: true,
                dependencies,
                system_dependencies: vec![],
            },
        );
    }
    let g = PackageGraph {
        schema_version: SCHEMA_VERSION,
        roots: BTreeSet::new(),
        packages,
        system_packages: BTreeMap::new(),
    };
    assert_same("forms", &[g]);
}

#[test]
fn an_empty_graph_matches_serde_json() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let g = PackageGraph {
        schema_version: SCHEMA_VERSION,
        roots: BTreeSet::new(),
        packages: BTreeMap::new(),
        system_packages: BTreeMap::new(),
    };
    assert_same("empty", &[g]);
}

#[test]
fn graph_json_matches_serde_json() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let graphs: Vec<PackageGraph> = (0..CASES).map(|_| graph(&mut rng)).collect();
    assert!(
        graphs.iter().any(|g| g
            .packages
            .values()
            .any(|n| !n.dependencies.is_empty() && !n.system_dependencies.is_empty())),
        "no graph has both kinds of edge"
    );
    assert_same("generated", &graphs);
}

#[test]
fn validated_graphs_match_serde_json() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let text = r#"
[package]
name = "@robot-head/krabka-wal"
version = "0.4.0-rc.1+b7"
edition = "2026"
capability_ceiling = ["Storage", "Net", "Clock", "Fail"]
forbid_unsafe_ffi = false
[features]
io_uring = { enables_effects = ["Storage"], sys_deps = ["liburing ^2.6.0"] }
[dependencies]
"@vesper-io/uring-reactor" = { version = ">=0.9.2, <1", effects = ["Storage", "Fail"] }
"#;
    let root = parse_manifest(text).unwrap();
    let dep = parse_manifest(
        r#"
[package]
name = "@vesper-io/uring-reactor"
version = "0.9.4"
edition = "2026"
capability_ceiling = ["Storage", "Fail"]
"#,
    )
    .unwrap();
    let solution = Solution {
        schema_version: SCHEMA_VERSION,
        roots: vec![RootRequirement {
            name: name("@robot-head/krabka-wal"),
            version: VersionReq::parse("^0.4.0-rc.1").unwrap(),
            features: ["io_uring".to_owned()].into(),
        }],
        packages: vec![
            Selection {
                manifest: root,
                features: BTreeSet::new(),
            },
            Selection {
                manifest: dep,
                features: BTreeSet::new(),
            },
        ],
        system_packages: vec![SystemSelection {
            name: "liburing".into(),
            version: Version::parse("2.6.1").unwrap(),
        }],
    };
    let v = validate_solution(&solution);
    assert!(v.diagnostics.is_empty(), "{:?}", v.diagnostics);
    let g = v.graph.unwrap();
    assert!(!g.system_packages.is_empty());
    assert_same("validated", &[g]);
}

#[test]
fn canonical_json_frees_what_it_allocates() {
    let _serial = SERIAL.lock().unwrap_or_else(|e| e.into_inner());
    let mut rng = Rng(11);
    let graphs: Vec<PackageGraph> = (0..20).map(|_| graph(&mut rng)).collect();
    let before = port_live_allocations();
    for g in &graphs {
        let _ = g.canonical_json();
    }
    assert_eq!(port_live_allocations(), before);
}
