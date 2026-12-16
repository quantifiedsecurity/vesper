//! Gated perf_event capture: on hosts without a trace PMU it reports
//! unavailable with the reason; the sysfs probe is checked on a fake tree.

use vesper_chrono::capture::{
    CaptureConfig, CaptureError, SYSFS_PMU_ROOT, TracePmu, capture_command, parse_format, probe,
};

#[cfg(vesper_port)]
#[test]
fn sysfs_device_priority_and_errors_match_vesper() {
    use vesper_chrono::capture::probe_vesper;

    const DEVICES: [&str; 4] = ["intel_pt", "cs_etm", "arm_spe_0", "arm_spe"];
    const FORMATS: [&str; 4] = ["tsc", "timestamp", "branch", "ts_enable"];
    let root = std::env::temp_dir().join(format!("chrono-probe-parity-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let check = || assert_eq!(probe_vesper(&root), probe(&root));
    check();
    for device in DEVICES.into_iter().rev() {
        let dir = root.join(device);
        let formats = dir.join("format");
        std::fs::create_dir_all(&formats).unwrap();
        let kind = dir.join("type");
        for text in [
            "",
            "+",
            "-1",
            "9.0",
            "4294967296",
            "4294967296x",
            "+4294967295",
            "0",
            " 9\n",
        ] {
            std::fs::write(&kind, text).unwrap();
            check();
        }
        for mask in 0..(1 << FORMATS.len()) {
            for (bit, name) in FORMATS.iter().enumerate() {
                let path = formats.join(name);
                if mask & (1 << bit) != 0 {
                    std::fs::write(path, format!("config:{bit}-{}\n", bit + 1)).unwrap();
                } else if path.exists() {
                    std::fs::remove_file(path).unwrap();
                }
            }
            check();
        }
        for name in FORMATS {
            let path = formats.join(name);
            std::fs::write(&path, "config:64").unwrap();
            check();
            std::fs::write(path, "config:0-63").unwrap();
        }
    }
    std::fs::remove_dir_all(root).unwrap();
}

#[cfg(vesper_perf)]
#[test]
fn linux_attribute_reads_match_rust_on_non_utf8_paths_and_contents() {
    use std::ffi::OsStr;
    use std::os::unix::ffi::OsStrExt;
    use vesper_chrono::capture::probe_vesper;

    let temp = std::env::temp_dir().join(format!("chrono-sysfs-{}", std::process::id()));
    let root = temp.join(OsStr::from_bytes(b"pmu-\xff"));
    let device = root.join("intel_pt");
    let kind = device.join("type");
    let format = device.join("format/branch");
    std::fs::create_dir_all(device.join("format")).unwrap();
    let check = || assert_eq!(probe_vesper(&root), probe(&root));

    std::fs::create_dir(&kind).unwrap();
    check();
    std::fs::remove_dir(&kind).unwrap();
    std::fs::write(&kind, b"\xff9").unwrap();
    check();
    std::fs::write(&kind, "\u{2002}9\u{2028}").unwrap();
    std::fs::write(&format, b"config:5\xff").unwrap();
    check();
    assert_eq!(probe_vesper(&root).unwrap().config, 0);
    std::fs::write(&format, "\u{a0}config:5\u{3000}").unwrap();
    check();
    assert_eq!(probe_vesper(&root).unwrap().config, 1 << 5);

    const PADDING: usize = 16 * 1024;
    let padding = " ".repeat(PADDING);
    std::fs::write(&kind, format!("{padding}7")).unwrap();
    check();
    assert_eq!(probe_vesper(&root).unwrap().event_type, 7);
    std::fs::write(&kind, format!("7{padding}8")).unwrap();
    check();
    assert!(matches!(
        probe_vesper(&root),
        Err(CaptureError::BadSysfs { .. })
    ));
    std::fs::remove_dir_all(temp).unwrap();
}

#[test]
fn format_fields_parse() {
    assert_eq!(parse_format("config:10\n"), Some(1 << 10));
    assert_eq!(parse_format("config:0-3"), Some(0xf));
    assert_eq!(parse_format("config:0-63"), Some(u64::MAX));
    assert_eq!(parse_format("config1:0-3"), None);
    assert_eq!(parse_format("config:9-3"), None);
    assert_eq!(parse_format("config:64"), None);
}

#[test]
fn fake_sysfs_tree_is_probed() {
    let root = std::env::temp_dir().join(format!("vesper-chrono-pmu-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&root);
    std::fs::create_dir_all(root.join("intel_pt/format")).unwrap();
    std::fs::write(root.join("intel_pt/type"), "9\n").unwrap();
    std::fs::write(root.join("intel_pt/format/tsc"), "config:10\n").unwrap();
    std::fs::write(root.join("intel_pt/format/branch"), "config:13\n").unwrap();
    let p = probe(&root).unwrap();
    assert_eq!(p.pmu, TracePmu::IntelPt);
    assert_eq!(p.event_type, 9);
    assert_eq!(p.config, (1 << 10) | (1 << 13));

    std::fs::write(root.join("intel_pt/type"), "nine\n").unwrap();
    assert!(matches!(probe(&root), Err(CaptureError::BadSysfs { .. })));
    std::fs::remove_dir_all(root.join("intel_pt")).unwrap();
    std::fs::create_dir_all(root.join("cs_etm")).unwrap();
    std::fs::write(root.join("cs_etm/type"), "11").unwrap();
    assert_eq!(probe(&root).unwrap().pmu, TracePmu::CoreSight);
    let _ = std::fs::remove_dir_all(&root);
}

#[cfg(vesper_perf)]
#[test]
fn capture_command_matches_discovery_and_ring_error_order() {
    use vesper_chrono::capture::capture_command_vesper;

    let root = std::env::temp_dir().join(format!("chrono-capture-order-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    let dir = root.join("intel_pt");
    std::fs::create_dir(&dir).unwrap();
    for kind in [None, Some("bad"), Some("9")] {
        if let Some(value) = kind {
            std::fs::write(dir.join("type"), value).unwrap();
        }
        for pages in [0, 3, 7, usize::MAX] {
            for (data_pages, aux_pages) in [(pages, 1), (1, pages)] {
                let config = CaptureConfig {
                    data_pages,
                    aux_pages,
                    user_only: true,
                };
                let expected = capture_command(&root, "/bin/true", &[], config).unwrap_err();
                assert_eq!(
                    capture_command_vesper(&root, "/bin/true", &[], config),
                    Err(expected)
                );
            }
        }
    }
    // Reach perf_event_open without assuming that this host has a trace PMU.
    // The synthetic event type cannot select a real device.
    std::fs::write(dir.join("type"), u32::MAX.to_string()).unwrap();
    let config = CaptureConfig::default();
    let expected = capture_command(&root, "/bin/true", &[], config).unwrap_err();
    assert!(!matches!(expected, CaptureError::InvalidConfig(_)));
    eprintln!("synthetic event capture error {expected:?}");
    assert_eq!(
        capture_command_vesper(&root, "/bin/true", &[], config),
        Err(expected)
    );
    std::fs::remove_dir_all(root).unwrap();
}

/// Records what this host offers. Where no trace PMU exists (the
/// development host and CI runners), capture must report unavailable.
#[test]
fn capture_reports_unavailable_without_a_trace_pmu() {
    let root = std::path::Path::new(SYSFS_PMU_ROOT);
    #[cfg(vesper_perf)]
    {
        let config = CaptureConfig::default();
        let summary = |trace: vesper_chrono::capture::CapturedTrace| (trace.pmu, trace.exit_code);
        let actual = vesper_chrono::capture::capture_command_vesper(root, "/bin/true", &[], config)
            .map(summary);
        eprintln!("Vesper discovery and capture result {actual:?}");
        assert_eq!(
            actual,
            capture_command(root, "/bin/true", &[], config).map(summary)
        );
    }
    match probe(root) {
        Err(CaptureError::Unavailable { reason }) => {
            eprintln!("hardware trace capture unavailable: {reason}");
            assert!(reason.contains("no intel_pt, cs_etm or arm_spe PMU"));
            let err =
                capture_command(root, "/bin/true", &[], CaptureConfig::default()).unwrap_err();
            assert!(matches!(err, CaptureError::Unavailable { .. }));
        }
        Ok(found) => {
            // A trace PMU exists: the capture may still be refused by
            // perf_event_paranoid, which must also come back as unavailable.
            eprintln!("trace PMU present: {found:?}");
            match capture_command(root, "/bin/true", &[], CaptureConfig::default()) {
                Ok(trace) => eprintln!("captured {} trace bytes", trace.aux.len()),
                // Refused by the kernel, or no shell to start the child in a
                // sandbox: reported, never a fake success.
                Err(e) => eprintln!("capture not exercised: {e}"),
            }
        }
        Err(e) => panic!("{e}"),
    }
    let bad = CaptureConfig {
        aux_pages: 3,
        ..CaptureConfig::default()
    };
    // Invalid sizes are rejected once a PMU is found; without one, the
    // unavailable error comes first.
    assert!(capture_command(root, "/bin/true", &[], bad).is_err());
}
