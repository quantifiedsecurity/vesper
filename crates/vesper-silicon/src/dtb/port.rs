//! The port-backed build of [`DeviceTree::parse`]: the Vesper port
//! (vesper/src/dtb.ves) checks the whole blob and returns a tape of
//! offsets, which this wrapper turns into the same nodes, properties,
//! reservations and phandle table, and the same errors, as the Rust build.

use std::collections::BTreeMap;

use super::{DeviceTree, DtbError, MemRange, Node, Prop};
use crate::binding;

const TRUNCATED: [&str; 7] = [
    "header",
    "totalsize",
    "memory reservation",
    "structure token",
    "node name",
    "property header",
    "property value",
];
const BLOCKS: [&str; 4] = [
    "structure",
    "strings",
    "memory reservation",
    "property name",
];
const MISALIGNED: [&str; 2] = ["structure block", "memory reservation block"];
const STRUCTURE: [&str; 6] = [
    "second root node",
    "root node has a name",
    "unbalanced end node",
    "property outside a node",
    "FDT_END inside a node",
    "no root node",
];
const PHANDLE_PROPS: [&str; 2] = ["phandle", "linux,phandle"];

// Words per record of the port's tapes, and the field positions within one.
/// Reservation: base, size.
const RSV_WORDS: usize = 2;
/// Node: name offset, name length, parent + 1 (0 for the root).
const NODE_WORDS: usize = 3;
const NODE_NAME_AT: usize = 0;
const NODE_NAME_LEN: usize = 1;
const NODE_PARENT: usize = 2;
/// Property: node, name offset, name length, value offset, value length.
const PROP_WORDS: usize = 5;
const PROP_NODE: usize = 0;
const PROP_NAME_AT: usize = 1;
const PROP_NAME_LEN: usize = 2;
const PROP_VALUE_AT: usize = 3;
const PROP_VALUE_LEN: usize = 4;
/// Phandle: phandle, node.
const PHANDLE_WORDS: usize = 2;
/// `ph_fault` codes: none, a malformed phandle property, a duplicate.
const PH_FAULT_NONE: u64 = 0;
const PH_FAULT_BAD_PROPERTY: u64 = 1;
/// Bytes per devicetree cell.
const CELL_BYTES: u64 = 4;

fn fault(f: binding::DtbFault) -> DtbError {
    use binding::DtbFault as F;
    match f {
        F::Truncated(w) => DtbError::Truncated {
            what: TRUNCATED[w as usize],
        },
        F::BadMagic(m) => DtbError::BadMagic(m as u32),
        F::UnsupportedVersion {
            version,
            last_compatible,
        } => DtbError::UnsupportedVersion {
            version: version as u32,
            last_compatible: last_compatible as u32,
        },
        F::BlockOutOfBounds(b) => DtbError::BlockOutOfBounds {
            block: BLOCKS[b as usize],
        },
        F::Misaligned(w) => DtbError::Misaligned {
            what: MISALIGNED[w as usize],
        },
        F::BadToken { offset, token } => DtbError::BadToken {
            offset: offset as usize,
            token: token as u32,
        },
        F::UnterminatedString(offset) => DtbError::UnterminatedString {
            offset: offset as usize,
        },
        F::NotUtf8(offset) => DtbError::NotUtf8 {
            offset: offset as usize,
        },
        F::TooDeep => DtbError::TooDeep,
        F::TooManyNodes => DtbError::TooManyNodes,
        F::TooManyReservations => DtbError::TooManyReservations,
        F::BadStructure(w) => DtbError::BadStructure(STRUCTURE[w as usize]),
    }
}

/// Bytes the port checked as UTF-8.
fn text(blob: &[u8], at: u64, len: u64) -> String {
    let bytes = &blob[at as usize..(at + len) as usize];
    std::str::from_utf8(bytes)
        .expect("the port checked this name as UTF-8")
        .to_string()
}

pub(super) fn parse(blob: &[u8]) -> Result<DeviceTree, DtbError> {
    let fdt = binding::dtb_parse(blob).map_err(fault)?;
    let v = fdt.as_ref();
    let reservations = v
        .rsv()
        .as_slice()
        .as_chunks::<RSV_WORDS>()
        .0
        .iter()
        .map(|r| MemRange {
            base: r[0],
            size: r[1],
        })
        .collect();
    let words = v.nodes();
    let words = words.as_slice();
    let mut nodes: Vec<Node> = Vec::with_capacity(words.len() / NODE_WORDS);
    for (id, n) in words.as_chunks::<NODE_WORDS>().0.iter().enumerate() {
        let parent = n[NODE_PARENT].checked_sub(1).map(|p| p as usize);
        nodes.push(Node {
            name: text(blob, n[NODE_NAME_AT], n[NODE_NAME_LEN]),
            parent,
            children: Vec::new(),
            props: Vec::new(),
        });
        if let Some(p) = parent {
            nodes[p].children.push(id);
        }
    }
    for p in v.props().as_slice().as_chunks::<PROP_WORDS>().0 {
        let value =
            &blob[p[PROP_VALUE_AT] as usize..(p[PROP_VALUE_AT] + p[PROP_VALUE_LEN]) as usize];
        nodes[p[PROP_NODE] as usize].props.push(Prop {
            name: text(blob, p[PROP_NAME_AT], p[PROP_NAME_LEN]),
            value: value.to_vec(),
        });
    }
    let phandles: BTreeMap<u32, usize> = v
        .phandles()
        .as_slice()
        .as_chunks::<PHANDLE_WORDS>()
        .0
        .iter()
        .map(|e| (e[0] as u32, e[1] as usize))
        .collect();
    let tree = DeviceTree {
        version: v.version() as u32,
        boot_cpuid: v.boot_cpuid() as u32,
        reservations,
        nodes,
        phandles,
    };
    match v.ph_fault() {
        PH_FAULT_NONE => Ok(tree),
        PH_FAULT_BAD_PROPERTY => {
            let node = v.ph_a() as usize;
            let len = v.ph_c();
            let detail = if len % CELL_BYTES != 0 {
                format!("{len} bytes is not whole cells")
            } else {
                format!("{} cells, expected 1", len / CELL_BYTES)
            };
            Err(DtbError::BadProperty {
                node: tree.path(node),
                prop: PHANDLE_PROPS[v.ph_b() as usize].to_string(),
                detail,
            })
        }
        _ => Err(DtbError::DuplicatePhandle(v.ph_a() as u32)),
    }
}
