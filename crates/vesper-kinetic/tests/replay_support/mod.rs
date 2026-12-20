//! Recorded answers: the first `kind` answer of each test, as the Rust model
//! it replaced returned it (`test kind Debug`, one per line of a golden).

#![allow(dead_code)]

use std::cell::RefCell;

thread_local!(static ANSWERED: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) });

/// Compares the first answer of `kind` in this test with the recorded one.
pub fn replay(golden: &str, kind: &'static str, got: &str) {
    let first = ANSWERED.with(|seen| {
        let mut seen = seen.borrow_mut();
        let first = !seen.contains(&kind);
        if first {
            seen.push(kind);
        }
        first
    });
    if !first {
        return;
    }
    let name = std::thread::current()
        .name()
        .unwrap_or_default()
        .to_string();
    let prefix = format!("{name} {kind} ");
    let want = golden
        .lines()
        .find_map(|line| line.strip_prefix(prefix.as_str()))
        .unwrap_or_else(|| panic!("no recorded {kind} answer for {name}"));
    assert_eq!(got, want, "{name}: {kind} differs from the recorded answer");
}
