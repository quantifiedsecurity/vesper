use super::*;

fn package(root: &Path, name: &str, dependency: Option<&str>, source: &str) -> PathBuf {
    let path = root.join(name);
    fs::create_dir_all(path.join("src")).unwrap();
    let mut manifest = format!("[package]\nname='@test/{name}'\nversion='1.0.0'\nedition='2026'\n");
    if let Some(dep) = dependency {
        manifest.push_str(&format!(
            "[dependencies.'@test/{dep}']\nversion='1'\npath='../{dep}'\n"
        ));
    }
    fs::write(path.join("Loom.toml"), manifest).unwrap();
    let source_path = path.join("src/lib.ves");
    fs::write(&source_path, source).unwrap();
    source_path
}

#[test]
fn recheck_changed_scalar_leaf_reuses_caller_and_downstream_library() {
    let scratch = Scratch::new(&env::temp_dir()).unwrap();
    let leaf = package(
        &scratch.0,
        "leaf",
        None,
        "fn private() -> i64 { 1 } pub fn value() -> i64 { private() }",
    );
    package(
        &scratch.0,
        "middle",
        Some("leaf"),
        "use @test/leaf::value; pub fn compute() -> i64 { value() +% 1 }",
    );
    package(
        &scratch.0,
        "app",
        Some("middle"),
        "use @test/middle::compute; fn main() -> i64 { compute() }",
    );
    let cache_path = scratch.0.join("cache");
    let load = || {
        let loading =
            vesper::packages::read_for_target(&scratch.0.join("app"), None, false, false).unwrap();
        let deps = loading.native_dependencies();
        let pkg = loading.assemble();
        assert!(pkg.ok(), "{:?}", pkg.diagnostics);
        let cache = ArtifactCache::open(cache_path.clone()).unwrap();
        let build = PackageBuild::with_cache(&pkg.module, &pkg, &deps, cache).unwrap();
        (pkg, deps, build)
    };
    let (pkg, deps, build) = load();
    assert!(build.load_rechecked(&pkg.module, &pkg, &deps).is_none());
    let checked = vesper::check::check(&pkg.module);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    let partition = deps
        .aot_partition(
            &pkg.module,
            &pkg.sources,
            &checked.world,
            &Default::default(),
        )
        .unwrap();
    let original = package_link_objects(&partition, &checked.world, Some(&build)).unwrap();
    let before = build.cache.cas.verify_all().unwrap().verified_derivations;

    fs::write(
        &leaf,
        "fn private() -> i64 { 3000 } pub fn value() -> i64 { private() }",
    )
    .unwrap();
    let (pkg, deps, build) = load();
    assert!(build.load().is_none());
    let updated = build.load_rechecked(&pkg.module, &pkg, &deps).unwrap();
    assert_eq!(updated.paths.len(), original.paths.len());
    let read =
        |objects: &PackageLinkObjects, index: usize| fs::read(&objects.paths[index]).unwrap();
    const CALLER: usize = 0;
    const LEAF: usize = 1;
    const MIDDLE: usize = 2;
    assert_eq!(read(&original, CALLER), read(&updated, CALLER));
    assert_ne!(read(&original, LEAF), read(&updated, LEAF));
    assert_eq!(read(&original, MIDDLE), read(&updated, MIDDLE));
    const REBUILT_LEAF_AND_LINK: u64 = 2;
    assert_eq!(
        build.cache.cas.verify_all().unwrap().verified_derivations,
        before + REBUILT_LEAF_AND_LINK
    );

    // Even though this body still fits the direct scalar grammar, the changed
    // library does not produce a positive receipt for an invalid return type.
    fs::write(
        &leaf,
        "\n\nfn private() -> i64 { true } pub fn value() -> i64 { private() }",
    )
    .unwrap();
    let (pkg, deps, build) = load();
    assert!(deps.recheck_plan(&pkg.module, &pkg.sources).is_some());
    assert!(build.load_rechecked(&pkg.module, &pkg, &deps).is_none());
    assert!(build.load().is_none());
    assert!(!vesper::check::check(&pkg.module).diagnostics.is_empty());
}
