//! Layout checks of `.vsys` wire structs against a C header.
//!
//! A `.vsys` `wire struct` restates a C struct. Nothing in the descriptor ties
//! the two together, so a reordered field or a changed width in the header
//! would silently corrupt every slice of that struct. This module renders a
//! tiny C program that prints the compiler's view of the struct (`sizeof`,
//! `_Alignof`, and `offsetof`/`sizeof` of every field, nested fields
//! included), and checks that output against the compiled wire layout.
//!
//! The library never runs a compiler; the caller compiles and runs the probe
//! with the target's C compiler and passes the output back. Output is
//! untrusted text: malformed output is a typed mismatch, never a panic.
use super::*;

/// First line of every probe's output.
pub const C_LAYOUT_SCHEMA: &str = "vesper-c-layout/1";
/// Largest accepted probe output.
pub const MAX_PROBE_OUTPUT: usize = 64 * 1024;
/// Keys of the probe output lines after the schema line.
const PROBE_SIZE: &str = "size";
const PROBE_ALIGN: &str = "align";
const PROBE_FIELD: &str = "field";
/// `Malformed` line number for the output as a whole.
#[cfg(any(not(vesper_port), test))]
const WHOLE_OUTPUT: usize = 0;
/// Line number of the schema line, the first line of the output.
#[cfg(any(not(vesper_port), test))]
const SCHEMA_LINE: usize = 1;

/// One way the C compiler's layout differs from the wire layout.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CLayoutMismatch {
    /// The probe output is not what the probe prints (line is 1-based; 0
    /// means the output as a whole, for example over budget or truncated).
    Malformed { line: usize },
    /// `sizeof` differs: slice strides would disagree.
    Size { wire: usize, c: usize },
    /// C requires a stronger alignment than the wire layout checks for, so a
    /// slice the Bridge accepts could be misaligned for C.
    Alignment { wire: usize, c: usize },
    FieldOffset {
        field: String,
        wire: usize,
        c: usize,
    },
    FieldSize {
        field: String,
        wire: usize,
        c: usize,
    },
    /// A wire field the probe did not report.
    MissingField { field: String },
}

#[cfg(any(not(vesper_port), test))]
fn c_ident_reference(s: &str) -> bool {
    s.as_bytes()
        .first()
        .is_some_and(|b| b.is_ascii_alphabetic() || *b == b'_')
        && s.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

fn c_ident(s: &str) -> bool {
    #[cfg(vesper_port)]
    {
        crate::port::c_ident(s)
    }
    #[cfg(not(vesper_port))]
    {
        c_ident_reference(s)
    }
}

/// Every field path of a layout with its offset and size, nested first-level
/// struct fields expanded as `outer.inner`.
fn paths(
    layout: &crate::WireLayout,
    prefix: &str,
    base: usize,
    out: &mut Vec<(String, usize, usize)>,
) {
    for f in layout.fields() {
        let path = if prefix.is_empty() {
            f.name().to_owned()
        } else {
            format!("{prefix}.{}", f.name())
        };
        out.push((path.clone(), base + f.offset(), f.size()));
        if let crate::FieldKind::Struct(nested) = f.kind() {
            paths(nested, &path, base + f.offset(), out);
        }
    }
}

impl WireStructDescriptor {
    /// C11 source of a program that prints how the C compiler lays out
    /// `c_type` (`name` or `struct name`) declared in `include` (a normalized
    /// relative path, included with quotes).
    pub fn c_layout_probe(&self, c_type: &str, include: &str) -> Result<String, Error> {
        let ty_ok = match c_type.strip_prefix("struct ") {
            Some(tag) => c_ident(tag),
            None => c_ident(c_type),
        };
        if !ty_ok {
            return Err(Error::new(
                ErrorKind::Syntax,
                0..0,
                "C type must be an identifier or `struct identifier`",
            ));
        }
        if !parser::header(include) {
            return Err(Error::new(
                ErrorKind::Link,
                0..0,
                "include must be a normalized relative path",
            ));
        }
        let mut fields = vec![];
        paths(self.layout(), "", 0, &mut fields);
        let mut src = format!(
            "#include <stddef.h>\n#include <stdio.h>\n#include \"{include}\"\nint main(void) {{\n    printf(\"{C_LAYOUT_SCHEMA}\\n\");\n    printf(\"{PROBE_SIZE} %zu\\n\", sizeof({c_type}));\n    printf(\"{PROBE_ALIGN} %zu\\n\", (size_t)_Alignof({c_type}));\n"
        );
        for (path, _, _) in &fields {
            if !path.split('.').all(c_ident) {
                return Err(Error::new(
                    ErrorKind::Syntax,
                    0..0,
                    format!("field `{path}` is not a C identifier"),
                ));
            }
            src.push_str(&format!(
                "    printf(\"{PROBE_FIELD} {path} %zu %zu\\n\", offsetof({c_type}, {path}), sizeof((({c_type} *)0)->{path}));\n"
            ));
        }
        src.push_str("    return 0;\n}\n");
        Ok(src)
    }

    /// Compare probe output with the wire layout. Every mismatch is returned.
    pub fn check_c_layout(&self, output: &str) -> Result<(), Vec<CLayoutMismatch>> {
        #[cfg(vesper_port)]
        {
            let mut wire = vec![];
            paths(self.layout(), "", 0, &mut wire);
            crate::port::check_c_layout(self.layout(), &wire, output)
        }
        #[cfg(not(vesper_port))]
        {
            self.check_c_layout_reference(output)
        }
    }

    #[cfg(any(not(vesper_port), test))]
    fn check_c_layout_reference(&self, output: &str) -> Result<(), Vec<CLayoutMismatch>> {
        use CLayoutMismatch::*;
        if output.len() > MAX_PROBE_OUTPUT {
            return Err(vec![Malformed { line: WHOLE_OUTPUT }]);
        }
        let mut lines = output.lines().enumerate();
        if lines.next().map(|(_, l)| l) != Some(C_LAYOUT_SCHEMA) {
            return Err(vec![Malformed { line: SCHEMA_LINE }]);
        }
        let mut size = None;
        let mut align = None;
        let mut c_fields: Vec<(String, usize, usize)> = vec![];
        for (n, line) in lines {
            let words: Vec<&str> = line.split(' ').collect();
            let num = |w: &str| w.parse::<usize>().ok();
            match words.as_slice() {
                [PROBE_SIZE, v] if size.is_none() => {
                    size = Some(num(v).ok_or(vec![Malformed { line: n + 1 }])?)
                }
                [PROBE_ALIGN, v] if align.is_none() => {
                    align = Some(num(v).ok_or(vec![Malformed { line: n + 1 }])?)
                }
                [PROBE_FIELD, name, off, sz] if !c_fields.iter().any(|f| f.0 == *name) => {
                    match (num(off), num(sz)) {
                        (Some(o), Some(s)) => c_fields.push(((*name).to_owned(), o, s)),
                        _ => return Err(vec![Malformed { line: n + 1 }]),
                    }
                }
                [""] => {}
                _ => return Err(vec![Malformed { line: n + 1 }]),
            }
        }
        let (Some(c_size), Some(c_align)) = (size, align) else {
            return Err(vec![Malformed { line: WHOLE_OUTPUT }]);
        };
        let layout = self.layout();
        let mut problems = vec![];
        if c_size != layout.size() {
            problems.push(Size {
                wire: layout.size(),
                c: c_size,
            });
        }
        if c_align > layout.alignment() {
            problems.push(Alignment {
                wire: layout.alignment(),
                c: c_align,
            });
        }
        let mut wire = vec![];
        paths(layout, "", 0, &mut wire);
        for (path, offset, size) in wire {
            match c_fields.iter().find(|f| f.0 == path) {
                None => problems.push(MissingField { field: path }),
                Some((_, o, s)) => {
                    if *o != offset {
                        problems.push(FieldOffset {
                            field: path.clone(),
                            wire: offset,
                            c: *o,
                        });
                    }
                    if *s != size {
                        problems.push(FieldSize {
                            field: path,
                            wire: size,
                            c: *s,
                        });
                    }
                }
            }
        }
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems)
        }
    }
}

#[cfg(all(test, vesper_port))]
mod port_differential {
    use super::*;
    use crate::{Declaration, Endian, Field, Integer, Registry, WireType};

    fn test_descriptor() -> WireStructDescriptor {
        let decl = Declaration {
            name: "Pair".into(),
            fields: vec![
                Field::new(
                    "a",
                    WireType::Integer(Integer::unsigned(64, Endian::Native)),
                ),
                Field::new(
                    "b",
                    WireType::Integer(Integer::unsigned(64, Endian::Native)),
                ),
            ],
        };
        let reg = Registry::new([decl.clone()]).unwrap();
        let layout = reg.compile("Pair").unwrap();
        WireStructDescriptor {
            shared: Arc::new(WireStructData {
                declaration: decl,
                layout,
            }),
        }
    }

    #[test]
    fn c_ident_and_header_match_rust_reference() {
        let cases = [
            "",
            "_",
            "a",
            "Z",
            "foo_bar_123",
            "0abc",
            "a-b",
            "a/b.h",
            "include/sub_dir/header-1.h",
            "./foo.h",
            "../foo.h",
            "a/../b.h",
            "a//b.h",
            "/abs.h",
            "trailing/",
            "bad space.h",
            "ok_name",
            "_123",
        ];
        let mut differences = 0u64;
        for s in cases {
            differences += u64::from(c_ident(s) != c_ident_reference(s));
            differences += u64::from(parser::header(s) != parser::header_reference(s));
        }
        // Every one- and two-byte string over the bytes that decide the verdicts.
        let alphabet = [b'a', b'Z', b'0', b'_', b'-', b'.', b'/', b' ', 0x80];
        let mut exhaustive = 0u64;
        for first in alphabet {
            for second in alphabet {
                for bytes in [vec![first], vec![first, second]] {
                    let Ok(s) = std::str::from_utf8(&bytes) else {
                        continue;
                    };
                    exhaustive += 1;
                    differences += u64::from(c_ident(s) != c_ident_reference(s));
                    differences += u64::from(parser::header(s) != parser::header_reference(s));
                }
            }
        }
        println!(
            "flip-gate differential differences={differences} cases={}",
            cases.len() as u64 + exhaustive
        );
        assert_eq!(
            differences, 0,
            "c_ident or header differ from the Rust reference"
        );
    }

    #[test]
    fn check_c_layout_matches_rust_reference() {
        let desc = test_descriptor();

        let mut huge = String::from("vesper-c-layout/1\n");
        huge.push_str(&"a".repeat(MAX_PROBE_OUTPUT + 10));

        let outputs = [
            "".to_owned(),
            "wrong\n".to_owned(),
            "vesper-c-layout/1\r\nsize 16\r\nalign 8\r\nfield a 0 8\r\nfield b 8 8\r\n".to_owned(),
            "vesper-c-layout/1\nsize 16\nalign 8\nfield a 0 8\nfield b 8 8\n\n".to_owned(),
            "vesper-c-layout/1\nsize 24\nalign 16\nfield a 4 4\n".to_owned(),
            "vesper-c-layout/1\nsize 16\n".to_owned(),
            "vesper-c-layout/1\nsize 16\nalign 8\nsize 16\n".to_owned(),
            "vesper-c-layout/1\nsize 16\nalign 8\nfield a 0 8\nfield a 0 8\n".to_owned(),
            "vesper-c-layout/1\nsize 16\nalign 8\nfield a 0 notnum\n".to_owned(),
            "vesper-c-layout/1\nsize 16\nalign 8\nunknown 1 2\n".to_owned(),
            "vesper-c-layout/1\nsize 16\nalign 8\nfield a 0 8 extra\n".to_owned(),
            huge,
        ];
        let mut differences = 0u64;
        for out in &outputs {
            differences +=
                u64::from(desc.check_c_layout(out) != desc.check_c_layout_reference(out));
        }
        println!(
            "flip-gate differential differences={differences} cases={}",
            outputs.len()
        );
        assert_eq!(
            differences, 0,
            "check_c_layout differs from the Rust reference"
        );
    }

    /// Epochs of the ABBA schedule (the flip gate wants at least six).
    const ABBA_EPOCHS: usize = 12;
    /// Calls in one timed window.
    const ABBA_WINDOW_CALLS: usize = 1000;

    fn window(f: impl Fn()) -> u64 {
        let start = std::time::Instant::now();
        for _ in 0..ABBA_WINDOW_CALLS {
            f();
        }
        (start.elapsed().as_nanos() as u64).max(1)
    }

    #[test]
    #[ignore = "timing; ABBA benchmark"]
    fn abba_check_c_layout() {
        let desc = test_descriptor();
        let probe = "vesper-c-layout/1\nsize 16\nalign 8\nfield a 0 8\nfield b 8 8\n";
        let rust = || {
            let _ = std::hint::black_box(desc.check_c_layout_reference(probe));
        };
        let vesper = || {
            let _ = std::hint::black_box(desc.check_c_layout(probe));
        };
        rust();
        vesper();
        let mut pairs = Vec::with_capacity(ABBA_EPOCHS);
        for _ in 0..ABBA_EPOCHS {
            // Rust, Vesper, Vesper, Rust: each side's two windows are summed.
            let (r1, v1, v2, r2) = (window(rust), window(vesper), window(vesper), window(rust));
            pairs.push(format!("{}:{}", r1 + r2, v1 + v2));
        }
        println!("flip-gate pairs check_c_layout {}", pairs.join(" "));
    }
}
