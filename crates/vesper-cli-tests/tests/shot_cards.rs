//! `vesper shot` acceptance (§43.1 item 3, §43.2, §43.5): golden SVG bytes and
//! PNG pixel hashes in both themes at 1x and 4x, bit-identical re-rendering,
//! ligature shaping from the bundled font, callout pins, `--verify`
//! rejections and content-addressed cache hits.
//!
//! Set `VESPER_BLESS_SHOT=1` to rewrite the goldens after an intended change
//! (and bump `KEY_CONTEXT` in the shot tool).

mod support;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const MULTILINGUAL: &str = "multilingual";
const CARDS: [&str; 4] = ["wal_txn", "transaction", "counter", MULTILINGUAL];
const THEMES: [&str; 2] = ["vesper-dusk", "vesper-dawn"];
const SCALES: [u32; 2] = [1, 4];
const SVG: u32 = 0;

fn fixture(name: &str) -> PathBuf {
    support::repo_root().join("tests/fixtures/shot").join(name)
}

fn success(output: std::process::Output) {
    assert!(
        output.status.success(),
        "{}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
}

// The original library fixtures use Tier 0 and fixed query strings. Build
// that client of @vesper/shot-core with the same compiler as the CLI.
fn build_renderer(dir: &Path) -> PathBuf {
    let exe = dir.join(format!("shot-goldens{}", std::env::consts::EXE_SUFFIX));
    success(
        support::vesper()
            .arg("build")
            .arg(fixture(""))
            .arg("-o")
            .arg(&exe)
            .output()
            .unwrap(),
    );
    exe
}

fn rendered(exe: &Path, name: &str, theme: &str, scale: u32) -> Vec<u8> {
    let path = exe.with_file_name("card");
    let render = || {
        success(
            support::command(exe)
                .arg(fixture(&format!("{name}.vsp")))
                .arg(theme)
                .arg(scale.to_string())
                .arg(&path)
                .output()
                .unwrap(),
        );
        let bytes = std::fs::read(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        bytes
    };
    let bytes = render();
    assert!(
        bytes == render(),
        "{name} {theme} scale {scale} changed on re-render"
    );
    bytes
}

fn compare_golden(path: &Path, actual: &[u8]) {
    if std::env::var_os("VESPER_BLESS_SHOT").is_some() {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, actual).unwrap();
    } else {
        let expected = std::fs::read(path).unwrap();
        assert_eq!(
            std::str::from_utf8(actual).unwrap(),
            std::str::from_utf8(&expected).unwrap(),
            "{}",
            path.display()
        );
    }
}

#[test]
fn golden_svg_bytes_and_png_pixel_hashes() {
    let dir = temp_dir("golden");
    let exe = build_renderer(&dir);
    // Without arguments the client checks glyph IDs and positions, advances,
    // callout coordinates, malformed fonts and incomplete span coverage.
    success(support::command(&exe).output().unwrap());
    let mut hashes = String::new();
    let mut cases = 0;
    for name in CARDS {
        for theme in THEMES {
            let svg = rendered(&exe, name, theme, SVG);
            compare_golden(&fixture(&format!("golden/{name}-{theme}.svg")), &svg);
            let svg = std::str::from_utf8(&svg).unwrap();
            if name == MULTILINGUAL {
                assert!(
                    svg.contains("direction=\"rtl\" unicode-bidi=\"isolate\" text-anchor=\"end\"")
                );
                assert!(svg.contains("السلام عليكم (12)"));
                assert!(svg.contains("שָׁלוֹם 123"));
                assert!(svg.contains("नमस्ते क्ष"));
                assert!(svg.contains("สวัสดี"));
            }
            if name == "wal_txn" {
                assert!(svg.contains("data-ligature=\"1\">-&gt;</text>"));
                assert!(svg.contains(">tx : (query)</text>"));
                assert!(svg.contains("Discharges linear tx across uncancellable Storage + Fail"));
                assert!(svg.contains("wal_txn.vsp — Disjoint Projections &amp; Linear Exhaustion"));
                assert!(svg.contains("<path "), "callout pointer");
                assert!(svg.matches("<circle ").count() >= 3, "window chrome");
            }
            cases += 1;
            for dpi in SCALES {
                // Independently decode the actual PNG. Compression can
                // change, but the sample layout and every pixel are pinned.
                let png = rendered(&exe, name, theme, dpi);
                let mut reader = png::Decoder::new(png.as_slice()).read_info().unwrap();
                let mut rgba = vec![0; reader.output_buffer_size()];
                let frame = reader.next_frame(&mut rgba).unwrap();
                assert_eq!(frame.color_type, png::ColorType::Rgba);
                assert_eq!(frame.bit_depth, png::BitDepth::Eight);
                let (w, h) = (frame.width, frame.height);
                assert_eq!((w % dpi, h % dpi), (0, 0));
                let dimensions = format!("width=\"{}\" height=\"{}\"", w / dpi, h / dpi);
                assert!(svg.lines().next().unwrap().contains(&dimensions));
                let digest = blake3::hash(&rgba[..frame.buffer_size()]);
                hashes.push_str(&format!("{name} {theme} {dpi}x {w}x{h} {digest}\n"));
                cases += 1;
            }
        }
    }
    compare_golden(&fixture("golden/pixels.txt"), hashes.as_bytes());
    std::fs::remove_dir_all(dir).unwrap();
    eprintln!("flip-gate differential differences=0 cases={cases}");
}

fn temp_dir(tag: &str) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    let dir = std::env::temp_dir().join(format!(
        "vesper-shot-{tag}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn vesper(args: &[&std::ffi::OsStr]) -> std::process::Output {
    support::vesper().arg("shot").args(args).output().unwrap()
}

fn shot_json(input: &Path, output: &Path, extra: &[&str]) -> serde_json::Value {
    let mut args: Vec<&std::ffi::OsStr> = vec![
        input.as_os_str(),
        "-o".as_ref(),
        output.as_os_str(),
        "--json".as_ref(),
    ];
    args.extend(extra.iter().map(|a| std::ffi::OsStr::new(*a)));
    let out = vesper(&args);
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    serde_json::from_slice(&out.stdout).unwrap()
}

#[test]
fn directives_only_apply_in_code() {
    let dir = temp_dir("directives");
    let source = dir.join("card.vsp");
    let output = dir.join("card.svg");
    for code in [
        "let s = \"//^! no\"; // plain\n",
        "fn main() { /* //^! ordinary comment */ }",
        "fn main() {\n    /* nested /* x */\n    //^! still inside */\n}",
        "let s = \"a\n//^! in a string\";",
        "/*\n@shot(dpi = 9)\n*/\nx",
    ] {
        std::fs::write(&source, code).unwrap();
        let report = shot_json(&source, &output, &["--no-cache"]);
        assert_eq!(report["callouts"], 0, "{code}");
    }
    std::fs::write(&source, "/* a */ x //^! note").unwrap();
    assert_eq!(shot_json(&source, &output, &["--no-cache"])["callouts"], 1);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn invalid_pins_and_oversize_cards_produce_no_output() {
    let dir = temp_dir("invalid");
    let source = dir.join("card.vsp");
    let output = dir.join("card.png");
    for (text, reason) in [
        (
            "let  x = 1;\n//  ^?".to_owned(),
            "caret points at whitespace",
        ),
        (
            "let x = 1;\n//  ^?".to_owned(),
            "query has no fallback text",
        ),
        ("x\n".repeat(200), "card size"),
    ] {
        std::fs::write(&source, text).unwrap();
        let out = vesper(&[
            source.as_os_str(),
            "-o".as_ref(),
            output.as_os_str(),
            "--no-cache".as_ref(),
        ]);
        let error = String::from_utf8_lossy(&out.stderr);
        assert!(
            !out.status.success() && error.contains(reason),
            "{reason}: {error}"
        );
        assert!(!output.exists());
    }
    std::fs::remove_dir_all(dir).unwrap();
}

// Measure the renderer in its own process. The test allocator only sees
// the parent process and cannot measure the Vesper tool's heap.
#[test]
#[ignore = "manual rendering measurements"]
fn render_time_per_card() {
    let dir = temp_dir("measure");
    for (file, dpi) in [
        ("card.svg", "1"),
        ("card.png", "1"),
        ("card.png", "2"),
        ("card.png", "4"),
    ] {
        let path = dir.join(file);
        let report = shot_json(
            &fixture("wal_txn.vsp"),
            &path,
            &["--no-cache", "--dpi", dpi],
        );
        eprintln!(
            "{file} {}x{} pixels, {} µs, {} bytes",
            report["width"],
            report["height"],
            report["render_us"],
            path.metadata().unwrap().len()
        );
    }
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
// Refused until the Rust-free engine lands (#2831); remove this mark then.
#[should_panic(expected = "not yet in the Rust-free vesper (#2831)")]
fn verify_rejects_examples_that_fail_to_check_or_to_run() {
    let dir = temp_dir("verify");
    for (name, needle) in [
        ("reject_check", "E0302"),
        ("reject_runtime", "evaluator execution failed"),
    ] {
        let out_path = dir.join(format!("{name}.svg"));
        let out = vesper(&[
            fixture(&format!("{name}.vsp")).as_os_str(),
            "-o".as_ref(),
            out_path.as_os_str(),
            "--verify".as_ref(),
            "--no-cache".as_ref(),
        ]);
        assert!(!out.status.success(), "{name} rendered");
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(
            err.contains("not rendering it") && err.contains(needle),
            "{name}: {err}"
        );
        assert!(!out_path.exists(), "{name}: no card is written");
        // Without --verify the same file renders.
        shot_json(&fixture(&format!("{name}.vsp")), &out_path, &["--no-cache"]);
        assert!(out_path.exists());
    }
    let ok = shot_json(
        &fixture("transaction.vsp"),
        &dir.join("t.svg"),
        &["--verify", "--no-cache"],
    );
    assert_eq!(ok["verified"], true);
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn checker_answers_bare_queries() {
    let dir = temp_dir("query");
    let out = dir.join("t.svg");
    let json = shot_json(&fixture("transaction.vsp"), &out, &["--no-cache"]);
    assert_eq!(json["callouts"], 3);
    let svg = std::fs::read_to_string(&out).unwrap();
    // The query under the `let tx` binding is answered by Tier 1's hover
    // table (it overrides the author's fallback text), and the bare `//  ^?`
    // under `tx.commit()` by the checker's hover at that expression.
    assert!(svg.contains(">tx : WriteTxn (mod linear)</text>"), "{svg}");
    assert!(svg.contains(">WriteTxn : mod linear</text>"), "{svg}");
    assert!(
        svg.contains(">consumes the linear transaction</text>"),
        "{svg}"
    );
    // Tier 1 marks the live linear binding with the wavy obligation underline.
    assert!(svg.contains("class=\"vc-lin-live\""), "{svg}");
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn multilingual_cards_embed_only_the_faces_they_use() {
    let dir = temp_dir("fonts");
    let src = fixture("multilingual.vsp");
    let output = dir.join("mixed.svg");
    let plain = shot_json(&src, &output, &["--no-cache"]);
    assert!(
        !std::fs::read_to_string(&output)
            .unwrap()
            .contains("@font-face")
    );
    let embedded = shot_json(&src, &output, &["--embed-font", "--no-cache"]);
    assert_ne!(plain["key"], embedded["key"]);
    let svg = std::fs::read_to_string(&output).unwrap();
    let faces = [
        "JetBrains Mono",
        "Noto Sans Arabic",
        "Noto Sans Hebrew",
        "Noto Sans Devanagari",
        "Noto Sans Thai",
    ];
    assert_eq!(svg.matches("data:font/ttf;base64,").count(), faces.len());
    for face in faces {
        assert!(svg.contains(&format!("@font-face{{font-family:'{face}'")));
    }
    let single = dir.join("single.vsp");
    std::fs::write(&single, "fn main() {} //^! שלום\n").unwrap();
    shot_json(&single, &output, &["--embed-font", "--no-cache"]);
    let svg = std::fs::read_to_string(output).unwrap();
    assert!(svg.contains("Noto Sans Hebrew"));
    assert!(!svg.contains("Noto Sans Arabic"));
    assert_eq!(svg.matches("@font-face").count(), 2);
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn cache_hits_return_the_stored_bytes() {
    let dir = temp_dir("cache");
    let store = dir.join("store");
    let store_arg = store.to_str().unwrap();
    for ext in ["svg", "png"] {
        let first = dir.join(format!("first.{ext}"));
        let second = dir.join(format!("second.{ext}"));
        let a = shot_json(
            &fixture("transaction.vsp"),
            &first,
            &["--store", store_arg, "--dpi", "1"],
        );
        let b = shot_json(
            &fixture("transaction.vsp"),
            &second,
            &["--store", store_arg, "--dpi", "1"],
        );
        assert_eq!(a["cache"], "miss");
        assert_eq!(b["cache"], "hit");
        assert_eq!(a["key"], b["key"]);
        assert_eq!(
            std::fs::read(&first).unwrap(),
            std::fs::read(&second).unwrap()
        );
        // A different theme is a different key.
        let c = shot_json(
            &fixture("transaction.vsp"),
            &second,
            &["--store", store_arg, "--dpi", "1", "--theme", "dusk"],
        );
        assert_eq!(c["cache"], "miss");
        assert_ne!(a["key"], c["key"]);
    }
    // Different dpi, different key.
    let d = shot_json(
        &fixture("transaction.vsp"),
        &dir.join("x.png"),
        &["--store", store_arg, "--dpi", "2"],
    );
    assert_eq!(d["cache"], "miss");
    assert_eq!(
        (d["width"].as_u64(), d["dpi"].as_u64()),
        (Some(1088), Some(2))
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn cli_rejects_bad_arguments_and_directives() {
    let dir = temp_dir("args");
    let bad = dir.join("bad.vsp");
    std::fs::write(&bad, "@shot(dpi = 9)\nfn main() -> i64 { 1 }\n").unwrap();
    for args in [
        vec![
            bad.as_os_str(),
            "-o".as_ref(),
            dir.join("x.svg").as_os_str(),
        ],
        vec![
            fixture("transaction.vsp").as_os_str(),
            "-o".as_ref(),
            dir.join("x.gif").as_os_str(),
        ],
        vec![
            fixture("transaction.vsp").as_os_str(),
            "-o".as_ref(),
            dir.join("x.png").as_os_str(),
            "--dpi".as_ref(),
            "8".as_ref(),
        ],
    ] {
        let out = vesper(&args);
        assert!(!out.status.success());
    }
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn query_pins_report_only_unambiguous_actual_checker_diagnostics() {
    let dir = temp_dir("diagnostic-query");
    let source = dir.join("diagnostic.vsp");
    let output = dir.join("diagnostic.svg");
    std::fs::write(&source, "linear struct Tx {}\nfn bad(sink tx: Tx) eff [Fail[i64]] {\n    Fail::raise(1);\n  //^? author fallback\n    let Tx {} = tx;\n}\n").unwrap();
    let report = shot_json(&source, &output, &["--no-cache"]);
    assert_eq!(report["callouts"], 1);
    let svg = std::fs::read_to_string(&output).unwrap();
    assert!(svg.contains("E0402:"), "{svg}");
    assert!(svg.contains("live linear binding introduced here"), "{svg}");
    assert!(!svg.contains("author fallback"), "{svg}");

    // `--verify` still refuses to render an invalid program.
    let verify_out = dir.join("verify.svg");
    let result = vesper(&[
        source.as_os_str(),
        "-o".as_ref(),
        verify_out.as_os_str(),
        "--verify".as_ref(),
        "--no-cache".as_ref(),
    ]);
    assert!(!result.status.success());
    assert!(!verify_out.exists());

    // Two linear obligations yield two diagnostics on the same call; the
    // query uses its author's fallback instead of picking one arbitrarily.
    std::fs::write(&source, "linear struct Tx {}\nfn bad(sink tx: Tx, sink ty: Tx) eff [Fail[i64]] {\n    Fail::raise(1);\n  //^? ambiguous fallback\n    let Tx {} = tx;\n    let Tx {} = ty;\n}\n").unwrap();
    shot_json(&source, &output, &["--no-cache"]);
    let svg = std::fs::read_to_string(&output).unwrap();
    assert!(svg.contains("ambiguous fallback"), "{svg}");
    assert!(!svg.contains("E0402:"), "{svg}");

    // A broad enclosing block diagnostic must not be attributed to an
    // unrelated token. Author text still goes through SVG escaping.
    std::fs::write(&source, "linear struct Tx {}\nfn bad(sink tx: Tx) eff [Fail[i64]] {\n    let z = 1;\n  //^? fallback <tag> & text\n    Fail::raise(z);\n    let Tx {} = tx;\n}\n").unwrap();
    shot_json(&source, &output, &["--no-cache"]);
    let svg = std::fs::read_to_string(&output).unwrap();
    assert!(svg.contains("fallback &lt;tag&gt; &amp; text"), "{svg}");
    assert!(!svg.contains("E0402:"), "{svg}");
    assert!(!svg.contains("E0302:"), "{svg}");
    std::fs::remove_dir_all(dir).unwrap();
}
