//! Check the operational premises of ParserSparse.syntax_run_store.
//! Each directory has the same read and write equations, parameterized by
//! the child type, the divisor, and the functions for the next level.
//! Compare the complete bodies and argument bindings after type checking.
use serde_json::Value;
use vesper::{ast::Item, check::World, parser};

const RADIX: usize = 16;
const ROOT_LEVEL: usize = 4;
const REGION_BYTES: usize = 268_435_456;

// Ignore source coordinates only. Types, binding names, argument modes,
// branch order, effects, early exits and all statements remain observable.
fn remove_spans(tree: &mut Value) {
    match tree {
        Value::Object(fields) => {
            fields.remove("span");
            fields.values_mut().for_each(remove_spans);
        }
        Value::Array(items) => items.iter_mut().for_each(remove_spans),
        _ => {}
    }
}

pub(super) fn check_body(world: &World, name: &str, params: &[&str], body: &str) {
    let parsed = parser::parse(&format!("fn expected() -> Unit {{ {body} }}"));
    assert!(parsed.diagnostics.is_empty(), "{:?}", parsed.diagnostics);
    let [Item::Function(expected)] = parsed.module.items.as_slice() else {
        panic!("missing reference equation")
    };
    let actual = &world.functions[name];
    let arguments: Vec<_> = actual.params.iter().map(|p| p.name.as_str()).collect();
    assert_eq!(arguments, params, "{name} arguments");
    let normalized = |body| {
        let mut tree = serde_json::to_value(body).unwrap();
        remove_spans(&mut tree);
        tree
    };
    assert_eq!(
        normalized(&actual.body),
        normalized(&expected.body),
        "{name}"
    );
}

fn page_type(level: usize) -> String {
    let mut page = "SyntaxSlots[RegionBox[r, i64]]".to_owned();
    for _ in 0..level {
        page = format!("SyntaxSlots[RegionBox[r, Option[{page}]]]");
    }
    page
}

fn check_sparse_table(world: &World) {
    check_body(
        world,
        "syntax_cell",
        &["index"],
        "if index < 0 || index >= syntax_buffer_cells() { fail_i(Diag::Limit(0)) }
         else { SyntaxMemory::read(index) }",
    );
    check_body(
        world,
        "syntax_put",
        &["index", "value"],
        "if index < 0 || index >= syntax_buffer_cells() || value < 0 {
             let ignored = fail_i(Diag::Limit(0)); ()
         } else { SyntaxMemory::write(index, value) }",
    );
    // These must be RADIX independent allocations, since repeating a
    // reference would alias distinct logical addresses.
    for (name, init, initial_value) in [
        ("syntax_words", "", "0"),
        (
            "syntax_directory",
            "let empty: Option[T] = Option::None;",
            "empty",
        ),
    ] {
        let cells = vec![format!("r.box({initial_value})"); RADIX].join(", ");
        check_body(
            world,
            name,
            &[],
            &format!("{init} SyntaxSlots {{ slots: ({cells}) }}"),
        );
    }
    check_body(
        world,
        "syntax_read_0",
        &["page", "index"],
        "r.get(syntax_slot(page, index))",
    );
    check_body(
        world,
        "syntax_write_0",
        &["page", "index", "value"],
        "r.set(syntax_slot(page, index), value)",
    );
    for level in 1..=ROOT_LEVEL {
        let below = level - 1;
        let size = format!("syntax_level_{level}_slot_cells()");
        let slot = format!("syntax_slot(page, index / {size})");
        let rest = format!("index % {size}");
        check_body(
            world,
            &format!("syntax_read_{level}"),
            &["page", "index"],
            &format!(
                "match r.get({slot}) {{
                Option::None => 0, Option::Some(next) => syntax_read_{below}(next, {rest}),
            }}"
            ),
        );
        let new_page = if below == 0 {
            "syntax_words"
        } else {
            "syntax_directory"
        };
        let child = page_type(below);
        check_body(
            world,
            &format!("syntax_write_{level}"),
            &["page", "index", "value"],
            &format!(
                "let slot = {slot};
                let next = match r.get(slot) {{
                    Option::Some(existing) => existing,
                    Option::None => {{
                        let fresh: {child} = {new_page}();
                        r.set(slot, Option::Some(fresh));
                        fresh
                    }},
                }};
                syntax_write_{below}(next, {rest}, value)"
            ),
        );
    }
    let root = page_type(ROOT_LEVEL);
    check_body(world, "syntax_run", &["consume"], &format!(
        "region r({REGION_BYTES}) {{
             let root: {root} = syntax_directory();
             handle SyntaxMemory in {{ consume() }} with {{
                 return value => value,
                 read(i, resume) => resume(syntax_read_{ROOT_LEVEL}(root, i)),
                 write(i, value, resume) => {{ syntax_write_{ROOT_LEVEL}(root, i, value); resume(()) }},
             }}
         }}"
    ));
}

#[test]
fn production_handler_implements_the_sparse_table() {
    super::on_big_stack(|| {
        let program = super::program(&super::read_front_end(), &[]);
        check_sparse_table(&program.world);
    });
}
