//! Link the Vesper port in vesper/ and set cfg(vesper_port); see "Crates
//! the compiler links" in docs/maintenance/porting-a-crate.md. The seed
//! package (seed/) has no build script, so it builds the Rust code.
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    let port = vesper_port_harness::Port::new("loom_calculus", "vesper").binding("port/binding.rs");
    #[cfg(feature = "vesper-port-divergent")]
    let port = DIVERGENT
        .iter()
        .fold(port, |port, (_, from, to)| port.edit(from, to));
    port.build();
}

/// The divergence checks, one per ported module (mirrored in BUILD.bazel
/// and asserted by scripts/test-port-harness.sh), with the test that
/// catches each.
#[cfg(feature = "vesper-port-divergent")]
const DIVERGENT: &[(&str, &str, &str)] = &[
    // check.ves: a `:` no longer rejects a build input path
    // (differential manifest_corpus_matches_the_rust_build).
    (
        "check",
        "if c == Ascii::Backslash || c == Ascii::Colon || c == Ascii::Nul {",
        "if c == Ascii::Backslash || c == Ascii::Nul {",
    ),
    // semver.ves: `^1.2` stops matching 1.2.x
    // (differential semver_matrix_matches_the_rust_build).
    (
        "semver",
        "return v.minor >= c.minor;",
        "return v.minor > c.minor;",
    ),
    // solve.ves: authority makes one backwards pass only (calculus
    // authority_reaches_ancestors_that_sort_before_their_dependencies).
    (
        "solve",
        "if grew && !sbool(in l.queued, parent) {",
        "if false && grew {",
    ),
    // upgrade.ves: relaxing forbid_unsafe_ffi is allowed (upgrade
    // unsafe_ffi_policy_relaxation_is_rejected_for_existing_and_new_packages).
    (
        "upgrade",
        "let relaxed = !new_forbid;",
        "let relaxed = false;",
    ),
    // manifest_toml.ves: a missing field is reported under another name
    // (manifest_toml manifest_cases_match_the_toml_crate).
    (
        "manifest_toml",
        "put(inout d.msg, \"missing field `\");",
        "put(inout d.msg, \"missing key `\");",
    ),
    // semver_text.ves: build metadata errors name the wrong part
    // (semver_text semver_cases_match_the_semver_crate).
    (
        "semver_text",
        "put(inout m, \"build metadata\");",
        "put(inout m, \"build\");",
    ),
    // lock_json.ves: an empty lockfile is reported in other words
    // (lock_json edge_cases_match_serde_json).
    (
        "lock_json",
        "const E_EOF_VALUE: Str = \"EOF while parsing a value\";",
        "const E_EOF_VALUE: Str = \"EOF while parsing value\";",
    ),
    // lock_words.ves: U+3000 no longer splits a native requirement
    // (lock_graph graphs_match_the_rust_graph_command).
    ("lock_words", "|| cp == Space::Ideographic", "|| false"),
    // lock_graph.ves: the unreachable packages line is reworded
    // (lock_graph graphs_match_the_rust_graph_command).
    (
        "lock_graph",
        "put(inout r#out, \"Unreachable packages excluded: \");",
        "put(inout r#out, \"Unreachable packages: \");",
    ),
    // graph_json.ves: a dependency edge's requested features key is renamed
    // (graph_json graph_json_matches_serde_json).
    (
        "graph_json",
        "    key(inout r#out, \"requested_features\", false);",
        "    key(inout r#out, \"requested\", false);",
    ),
];
