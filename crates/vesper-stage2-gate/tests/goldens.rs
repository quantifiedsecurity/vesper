//! The answers-file kit of tests/support/goldens.rs (#6801): the text format,
//! check, bless and record.
#[path = "support/goldens.rs"]
mod goldens;
mod support;

use goldens::*;
use support::cli::Answer;

fn answer(code: u64, stdout: &[u8], stderr: &[u8]) -> Answer {
    Answer {
        code,
        stdout: stdout.to_vec(),
        stderr: stderr.to_vec(),
    }
}

fn file(tag: &str) -> std::path::PathBuf {
    support::fresh(tag).join("family.answers")
}

#[test]
fn escapes_round_trip() {
    for text in [
        "",
        "plain",
        "a\tb\nc\r\\d",
        "bell\x07 del\x7f nel\u{85} é ✓",
        "\\x41",
    ] {
        assert_eq!(unescape(&escape(text)).unwrap(), text, "{text:?}");
        assert!(!escape(text).contains(['\t', '\n', '\r']));
    }
    assert!(unescape("\\q").is_err());
    assert!(unescape("\\x4").is_err());
    assert!(unescape("trailing\\").is_err());
}

#[test]
fn a_stream_is_text_up_to_the_limit_and_a_digest_beyond() {
    let short = Stream::of(b"error: x\n");
    assert_eq!(short.encode(), "=error: x\\n");
    assert_eq!(Stream::parse(&short.encode()).unwrap(), short);
    let long = vec![b'a'; INLINE_MAX + 1];
    let digest = Stream::of(&long);
    assert!(digest.encode().starts_with("blake3:"));
    assert!(digest.encode().ends_with(&format!(":{}", INLINE_MAX + 1)));
    assert_eq!(Stream::parse(&digest.encode()).unwrap(), digest);
    assert!(digest.matches(&long));
    let mut other = long.clone();
    other[7] = b'b';
    assert!(!digest.matches(&other));
    assert!(!digest.matches(&long[1..]));
    // Bytes that are not text are hashed however short.
    assert!(matches!(Stream::of(&[0xff, 0xfe]), Stream::Digest { .. }));
    assert!(Stream::parse("nope").is_err());
    assert!(Stream::parse("blake3:abc").is_err());
}

#[test]
fn rows_render_sorted_and_parse_back() {
    let mut rows = std::collections::BTreeMap::new();
    rows.insert("b case".to_string(), Row::of(&answer(1, b"", b"bad\n")));
    rows.insert("a\tcase".to_string(), Row::of(&answer(0, b"ok\n", b"")));
    let header = vec![
        "#vesper-answers v1".to_string(),
        "#recorded-by rust abc 2026-12-09".to_string(),
    ];
    let text = render(&header, &rows);
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines[2], "a\\tcase\t0\t=ok\\n\t=");
    assert_eq!(lines[3], "b case\t1\t=\t=bad\\n");
    assert_eq!(parse(&text).unwrap(), (header, rows));
    assert!(parse("no header\n").is_err());
    assert!(parse("#vesper-answers v1\nonly\ttwo\n").is_err());
    assert!(parse("#vesper-answers v1\nc\t0\t=\t=\nc\t0\t=\t=\n").is_err());
}

#[test]
fn check_reports_a_missing_row_and_a_difference() {
    let path = file("goldens-check");
    let mut recording = Goldens::open_at(path.clone(), Mode::Record, Some("rust t 1".into()));
    recording.record("known", &answer(0, b"one\n", b""));
    recording.finish();

    let mut check = Goldens::open_at(path, Mode::Check, None);
    assert_eq!(check.len(), 1);
    assert!(check.expect("known", &answer(0, b"one\n", b"")).is_none());
    let differs = check.expect("known", &answer(1, b"two\n", b"")).unwrap();
    assert!(
        differs.contains("recorded: exit 0, stdout one"),
        "{differs}"
    );
    assert!(
        differs.contains("answered: exit 1, stdout two"),
        "{differs}"
    );
    let missing = check.expect("new", &answer(0, b"", b"")).unwrap();
    assert!(missing.contains("VESPER_GOLDEN_BLESS=1"), "{missing}");
    check.finish();
}

#[test]
#[should_panic(expected = "no longer exist")]
fn check_fails_on_a_row_no_case_names() {
    let path = file("goldens-stale");
    let mut recording = Goldens::open_at(path.clone(), Mode::Record, Some("rust t 1".into()));
    recording.record("gone", &answer(0, b"", b""));
    recording.finish();
    Goldens::open_at(path, Mode::Check, None).finish();
}

#[test]
fn a_declined_case_keeps_its_row() {
    let path = file("goldens-declined");
    let mut recording = Goldens::open_at(path.clone(), Mode::Record, Some("rust t 1".into()));
    recording.record("later", &answer(0, b"", b""));
    recording.finish();
    let mut check = Goldens::open_at(path, Mode::Check, None);
    check.declined("later");
    check.finish();
}

#[test]
fn bless_rewrites_adds_and_drops_rows_and_keeps_the_provenance() {
    let path = file("goldens-bless");
    let mut recording = Goldens::open_at(path.clone(), Mode::Record, Some("rust t 1".into()));
    recording.record("changes", &answer(0, b"old\n", b""));
    recording.record("same", &answer(0, b"same\n", b""));
    recording.record("removed", &answer(0, b"", b""));
    recording.finish();

    let mut bless = Goldens::open_at(path.clone(), Mode::Bless, None);
    assert!(bless.expect("changes", &answer(0, b"new\n", b"")).is_none());
    assert!(bless.expect("same", &answer(0, b"same\n", b"")).is_none());
    assert!(bless.expect("added", &answer(2, b"", b"e\n")).is_none());
    bless.finish();

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("#recorded-by rust t 1\n"));
    assert!(text.contains("changes\t0\t=new\\n\t="));
    assert!(text.contains("added\t2\t=\t=e\\n"));
    assert!(!text.contains("removed"));
    let mut check = Goldens::open_at(path, Mode::Check, None);
    for (case, a) in [
        ("changes", answer(0, b"new\n", b"")),
        ("same", answer(0, b"same\n", b"")),
        ("added", answer(2, b"", b"e\n")),
    ] {
        assert!(check.expect(case, &a).is_none(), "{case}");
    }
    check.finish();
}

#[test]
#[should_panic(expected = "recorded twice")]
fn record_refuses_a_duplicate_case() {
    let mut recording =
        Goldens::open_at(file("goldens-dup"), Mode::Record, Some("rust t 1".into()));
    recording.record("c", &answer(0, b"", b""));
    recording.record("c", &answer(0, b"", b""));
}
