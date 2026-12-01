use vesper::{check, native, parser, runtime::Runtime};

fn checked(source: &str) -> check::Checked {
    let parsed = parser::parse(source);
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    check::check(&parsed.module)
}

const ORDERED: &str = r#"
copy struct Cell[T: copy] { first: T, second: T }
fn take_next(inout tick: u8) -> u8 {
    tick = tick +% 1;
    tick
}
fn make(inout tick: u8) -> Cell[u8] {
    let second = take_next(inout tick);
    Cell { first: 0, second }
}
fn main() -> u64 {
    let mut tick = 39u8;
    let result = Cell { first: take_next(inout tick), ..make(inout tick) };
    if result.first == 40 && result.second == 41 && tick == 41 { 42 } else { 0 }
}
"#;

const ARBITRARY_BASES: &str = r#"
copy struct Cell[T: copy] { first: T, second: T }
copy struct Holder { cell: Cell[u8] }
fn main() -> u64 {
    let base = Holder { cell: Cell { first: 0u8, second: 2 } };
    let from_field = Cell { first: 20, ..base.cell };
    let from_block = Cell {
        first: 40,
        ..{ let saved: Cell[u8] = from_field; saved },
    };
    if from_block.first == 40 && from_block.second == 2 { 42 } else { 0 }
}
"#;

const LINEAR: &str = r#"
linear struct Ticket { value: u64 }
linear struct Bundle { ticket: Ticket, extra: u64 }
fn consume(sink ticket: Ticket) -> u64 {
    let Ticket { value } = ticket;
    value
}
fn main() -> u64 {
    let base = Bundle { ticket: Ticket { value: 20 }, extra: 0 };
    let updated = Bundle { extra: 22, ..base };
    let Bundle { ticket, extra } = updated;
    consume(sink ticket) +% extra
}
"#;

#[test]
fn update_preserves_operand_order_and_moves_retained_fields() {
    for source in [ORDERED, ARBITRARY_BASES, LINEAR] {
        let checked = checked(source);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        for optimize in [false, true] {
            let mut runtime = Runtime::new(&checked.world);
            runtime.optimize = optimize;
            assert_eq!(runtime.run("main", vec![]).unwrap().to_string(), "42");
            assert_eq!(
                native::jit_with_options(&checked.world, "main", optimize)
                    .unwrap()
                    .to_string(),
                "42"
            );
        }
    }
}

#[test]
fn nested_update_replacements_share_the_probe_budget() {
    let mut replacement = "42u64".to_owned();
    for _ in 0..18 {
        replacement =
            format!("Cell {{ value: {replacement}, ..{{ Cell {{ value: 0u64 }} }} }}.value");
    }
    let source =
        format!("copy struct Cell[T: copy] {{ value: T }}\nfn main() -> u64 {{ {replacement} }}");
    let checked = checked(&source);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    assert_eq!(
        Runtime::new(&checked.world)
            .run("main", vec![])
            .unwrap()
            .to_string(),
        "42"
    );
}

#[test]
fn nested_updates_infer_arithmetic_from_the_base() {
    let mut base = "Cell { value: 42u8 }".to_owned();
    for _ in 0..8 {
        base = format!("Cell {{ value: 1 +% 2, ..{{ {base} }} }}");
    }
    let source = format!(
        "copy struct Cell[T: copy] {{ value: T }}\n\
         fn main() -> u64 {{\n\
             let value = Cell {{ ..{{ {base} }} }}.value;\n\
             let replaced = Cell {{ value: 1 +% 2, ..{{ {base} }} }}.value;\n\
             widen_u64(value) +% widen_u64(replaced) +% 36\n\
         }}"
    );
    let checked = checked(&source);
    assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
    assert_eq!(
        Runtime::new(&checked.world)
            .run("main", vec![])
            .unwrap()
            .to_string(),
        "42"
    );
}

#[test]
fn update_rejects_incompatible_bases_and_linear_replacements() {
    let replaced = LINEAR.replace("extra: 22, ..base", "ticket: Ticket { value: 22 }, ..base");
    for (source, code) in [
        (replaced.as_str(), "E0302"),
        (
            "copy struct Cell { value: u64 }
             fn main() -> Cell { Cell { ..42u64 } }",
            "E0200",
        ),
        (
            "copy struct Cell { value: u64 }
             fn main() -> Cell { Cell { other: 42, ..Cell { value: 0 } } }",
            "E0202",
        ),
    ] {
        let checked = checked(source);
        assert!(
            checked
                .diagnostics
                .iter()
                .any(|diagnostic| diagnostic.code == code),
            "{source}: {:?}",
            checked.diagnostics
        );
    }
}
