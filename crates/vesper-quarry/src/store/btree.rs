//! B+Tree over store pages: internal nodes route by key, PAX leaves hold
//! the entries and are chained left to right through the §24.2 header's
//! right-sibling field. Splits propagate to the root. After a removal an
//! underfull leaf merges with its neighbour under the same parent when the
//! two fit one page, and otherwise borrows from it (rebalancing); underfull
//! internal nodes merge or redistribute the same way, and a root with one
//! child collapses.
//!
//! Every mutation runs inside one commit group's private page staging, so
//! this code never sees a concurrent change; concurrent readers traverse
//! installed pages with latch coupling (see `super::latched`).
use super::error::{corrupt, StoreError, StoreErrorKind, StoreResult};
use super::pages::{
    child, count, entry_bytes, internal_build, internal_insert, internal_key, internal_parts,
    internal_remove, internal_set_key, kind, layout_of, leaf_build, leaf_decode, leaf_insert,
    leaf_remove, leaf_search, level, max_capacity, new_page, route, set_sibling, sibling, Entry,
    Key, Page, KIND_INTERNAL, KIND_LEAF,
};
use crate::ScalarType;

/// Page access for tree code: staged (writable) or read-only.
pub(crate) trait Pager {
    fn page(&mut self, id: u64) -> StoreResult<&Page>;
    fn page_mut(&mut self, id: u64) -> StoreResult<&mut Page>;
    /// A fresh page (from the free-space map or by extending the file).
    fn alloc(&mut self) -> StoreResult<u64>;
    fn free(&mut self, id: u64) -> StoreResult<()>;
}

/// Node size limits. The hard capacities come from the page formats; lower
/// values make deep trees with few rows (used by tests).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TreeCfg {
    /// Separator keys per internal node.
    pub fanout: usize,
    /// Versions per leaf.
    pub leaf_max: usize,
}

const MAX_DEPTH: usize = 32;
/// Pages a tree may have before `pages` reports it as corrupt.
#[cfg(test)]
const MAX_TREE_PAGES: usize = 1 << 20;
/// A leaf holding at least 1/3 of its capacity is not underfull.
#[cfg(test)]
const LEAF_MIN_FILL_DIVISOR: usize = 3;
/// An internal node holding at least half the fan-out is not underfull.
#[cfg(test)]
const INTERNAL_MIN_FILL_DIVISOR: usize = 2;

fn leaf_sufficient_fill(n: usize, cap: usize) -> bool {
    crate::port::binding::btree_leaf_sufficient_fill(n as u64, cap as u64)
}

fn internal_sufficient_fill(keys: usize, fanout: usize) -> bool {
    crate::port::binding::btree_internal_sufficient_fill(keys as u64, fanout as u64)
}

fn sibling_pair(i: usize, parent_keys: usize) -> (usize, usize) {
    let mut pair = [0u64; 2];
    crate::port::binding::btree_sibling_pair(i as u64, parent_keys as u64, &mut pair);
    (pair[0] as usize, pair[1] as usize)
}

fn tree_depth_exceeded(depth: usize) -> bool {
    crate::port::binding::btree_tree_depth_exceeded(depth as u64)
}

fn pages_limit_exceeded(count: usize) -> bool {
    crate::port::binding::btree_pages_limit_exceeded(count as u64)
}

fn can_collapse_root(page_kind: u8, key_count: usize) -> bool {
    crate::port::binding::btree_can_collapse_root(u64::from(page_kind), key_count as u64)
}

fn prev_leaf_anchor(path: &[(u64, usize)]) -> Option<(u64, usize)> {
    const PATH_PAIR_STRIDE: usize = 2;
    const STACK_DEPTH: usize = 33;
    if path.is_empty() {
        return None;
    }
    let mut stack = [0u64; STACK_DEPTH * PATH_PAIR_STRIDE];
    let mut heap = Vec::new();
    let flat: &[u64] = if path.len() <= STACK_DEPTH {
        for (k, &(pid, idx)) in path.iter().enumerate() {
            let base = k * PATH_PAIR_STRIDE;
            stack[base] = pid;
            stack[base + 1] = idx as u64;
        }
        &stack[..path.len() * PATH_PAIR_STRIDE]
    } else {
        heap.reserve(path.len() * PATH_PAIR_STRIDE);
        for &(pid, idx) in path {
            heap.push(pid);
            heap.push(idx as u64);
        }
        heap.as_slice()
    };
    let mut anchor = [0u64; PATH_PAIR_STRIDE];
    if crate::port::binding::btree_prev_leaf_anchor(flat, &mut anchor) {
        Some((anchor[0], anchor[1] as usize))
    } else {
        None
    }
}

fn tree_corrupt(what: &str) -> StoreError {
    corrupt(format!("B+Tree: {what}"))
}

/// Creates an empty leaf for a new table.
pub(crate) fn new_leaf(p: &mut dyn Pager, types: &[ScalarType], cfg: TreeCfg) -> StoreResult<u64> {
    let id = p.alloc()?;
    if !leaf_build(p.page_mut(id)?, id, types, &[], cfg.leaf_max) {
        return Err(tree_corrupt("empty leaf does not fit"));
    }
    Ok(id)
}

// `descend_step` result codes (packages/vesper-quarry-tree/src/steps.ves).
const STEP_DOWN: u64 = 0;
const STEP_LEAF: u64 = 1;
const STEP_CHILD_LEVEL: u64 = 2;
const STEP_TOO_DEEP: u64 = 3;
// `descend_step` state words: expected level + 1 (0: none), path length,
// key rowid, key inverse timestamp, then the step's child index and next
// page id.
const ST_WORDS: usize = 6;
const ST_DEPTH: usize = 1;
const ST_KEY_ROWID: usize = 2;
const ST_KEY_INV_TS: usize = 3;
const ST_INDEX: usize = 4;
const ST_NEXT: usize = 5;

fn descend(p: &mut dyn Pager, root: u64, key: Key) -> StoreResult<(Vec<(u64, usize)>, u64)> {
    let mut path = Vec::new();
    let mut id = root;
    let mut st = [0u64; ST_WORDS];
    st[ST_KEY_ROWID] = key.rowid;
    st[ST_KEY_INV_TS] = key.inv_ts;
    debug_assert_eq!(st[ST_DEPTH], 0);
    loop {
        let b = p.page(id)?;
        match crate::port::binding::btree_descend_step(b, &mut st) {
            STEP_LEAF => return Ok((path, id)),
            STEP_DOWN => {
                path.push((id, st[ST_INDEX] as usize));
                id = st[ST_NEXT];
            }
            STEP_CHILD_LEVEL => return Err(tree_corrupt("child level")),
            STEP_TOO_DEEP => return Err(tree_corrupt("too deep")),
            _ => return Err(tree_corrupt("unexpected page kind")),
        }
    }
}

fn check_types(b: &[u8], types: &[ScalarType]) -> StoreResult<super::pages::LeafLayout> {
    let lay = layout_of(b)?;
    if lay.types != types {
        return Err(tree_corrupt("leaf schema differs from its table"));
    }
    Ok(lay)
}

/// Inserts a new version; returns the (possibly new) root.
pub(crate) fn insert(
    p: &mut dyn Pager,
    cfg: TreeCfg,
    types: &[ScalarType],
    root: u64,
    e: Entry,
) -> StoreResult<u64> {
    let (path, leaf) = descend(p, root, e.key)?;
    let entries = {
        let b = p.page_mut(leaf)?;
        let lay = check_types(b, types)?;
        let pos = match leaf_search(b, &lay, e.key) {
            Ok(_) => return Err(tree_corrupt("duplicate row version")),
            Err(pos) => pos,
        };
        if count(b) < cfg.leaf_max && leaf_insert(b, &lay, pos, &e) {
            return Ok(root);
        }
        let (_, mut entries) = leaf_decode(b)?;
        entries.insert(pos, e);
        // A rebuild may fit (new capacity, compacted heap) without a split.
        if leaf_build(b, leaf, types, &entries, cfg.leaf_max) {
            return Ok(root);
        }
        entries
    };
    let (left, right) = split_leaf(types, &entries, cfg.leaf_max)?;
    let next = sibling(p.page(leaf)?);
    let right_id = p.alloc()?;
    let sep = entries[left.len()].key;
    if !leaf_build(p.page_mut(right_id)?, right_id, types, right, cfg.leaf_max)
        || !leaf_build(p.page_mut(leaf)?, leaf, types, left, cfg.leaf_max)
    {
        return Err(tree_corrupt("split halves do not fit"));
    }
    set_sibling(p.page_mut(right_id)?, next);
    set_sibling(p.page_mut(leaf)?, right_id);
    propagate(p, cfg, path, sep, right_id, root)
}

/// Splits sorted entries into two buildable halves, as even in bytes as
/// possible.
fn split_leaf<'e>(
    types: &[ScalarType],
    entries: &'e [Entry],
    leaf_max: usize,
) -> StoreResult<(&'e [Entry], &'e [Entry])> {
    let sizes: Vec<u64> = entries
        .iter()
        .map(|e| entry_bytes(types, e) as u64)
        .collect();
    let ks = crate::port::binding::leaf_split_candidates(&sizes, leaf_max as u64);
    let mut scratch = new_page();
    for k_u64 in ks {
        let k = k_u64 as usize;
        let (l, r) = entries.split_at(k);
        if leaf_build(&mut scratch[..], 0, types, l, leaf_max)
            && leaf_build(&mut scratch[..], 0, types, r, leaf_max)
        {
            return Ok((l, r));
        }
    }
    Err(StoreError::new(
        StoreErrorKind::Limit,
        "row versions too large to split a leaf",
    ))
}

fn propagate(
    p: &mut dyn Pager,
    cfg: TreeCfg,
    mut path: Vec<(u64, usize)>,
    mut sep: Key,
    mut right: u64,
    root: u64,
) -> StoreResult<u64> {
    while let Some((pid, i)) = path.pop() {
        let (lvl, children, keys) = {
            let b = p.page_mut(pid)?;
            if count(b) < cfg.fanout {
                internal_insert(b, i, sep, right);
                return Ok(root);
            }
            let (mut children, mut keys) = internal_parts(b);
            keys.insert(i, sep);
            children.insert(i + 1, right);
            (level(b), children, keys)
        };
        let mid = keys.len() / 2;
        let rid = p.alloc()?;
        internal_build(p.page_mut(pid)?, pid, lvl, &children[..=mid], &keys[..mid]);
        internal_build(
            p.page_mut(rid)?,
            rid,
            lvl,
            &children[mid + 1..],
            &keys[mid + 1..],
        );
        sep = keys[mid];
        right = rid;
    }
    let lvl = level(p.page(root)?);
    if tree_depth_exceeded(usize::from(lvl) + 1) {
        return Err(tree_corrupt("too deep"));
    }
    let new_root = p.alloc()?;
    internal_build(
        p.page_mut(new_root)?,
        new_root,
        lvl + 1,
        &[root, right],
        &[sep],
    );
    Ok(new_root)
}

/// Removes one entry. Returns the (possibly new) root and whether the key
/// existed. An underfull non-root leaf then merges with or borrows from a
/// neighbour, and underfull internal nodes are fixed up to the root.
pub(crate) fn remove(
    p: &mut dyn Pager,
    cfg: TreeCfg,
    types: &[ScalarType],
    root: u64,
    key: Key,
) -> StoreResult<(u64, bool)> {
    let (path, leaf) = descend(p, root, key)?;
    let n = {
        let b = p.page_mut(leaf)?;
        let lay = check_types(b, types)?;
        let Ok(pos) = leaf_search(b, &lay, key) else {
            return Ok((root, false));
        };
        leaf_remove(b, &lay, pos);
        count(b)
    };
    if leaf == root {
        return Ok((root, true));
    }
    let cap = max_capacity(types).min(cfg.leaf_max);
    if leaf_sufficient_fill(n, cap) {
        return Ok((root, true));
    }
    let root = rebalance_leaf(p, cfg, types, root, path, leaf, n)?;
    Ok((collapse(p, root)?, true))
}

/// Merges or rebalances the underfull leaf `leaf` (with `n` entries) whose
/// parent path is `path`; returns the root.
fn rebalance_leaf(
    p: &mut dyn Pager,
    cfg: TreeCfg,
    types: &[ScalarType],
    root: u64,
    path: Vec<(u64, usize)>,
    leaf: u64,
    n: usize,
) -> StoreResult<u64> {
    let &(pid, i) = path
        .last()
        .ok_or_else(|| tree_corrupt("leaf without parent"))?;
    let pc = count(p.page(pid)?);
    if pc == 0 {
        // A parent with one child (only a tree damaged outside this code
        // has one): an empty leaf is unlinked, anything else stays.
        if n > 0 {
            return Ok(root);
        }
        let next = sibling(p.page(leaf)?);
        if let Some(prev) = prev_leaf(p, &path)? {
            set_sibling(p.page_mut(prev)?, next);
        }
        p.free(leaf)?;
        return remove_child_up(p, cfg, types, root, path);
    }
    let (li, ri) = sibling_pair(i, pc);
    let (lid, rid) = {
        let b = p.page(pid)?;
        (child(b, li), child(b, ri))
    };
    if sibling(p.page(lid)?) != rid {
        return Err(tree_corrupt("right-sibling link differs from the parent"));
    }
    let (_, le) = leaf_decode(p.page(lid)?)?;
    let (_, re) = leaf_decode(p.page(rid)?)?;
    let left_len = le.len();
    let mut all = le;
    all.extend(re);
    let mut scratch = new_page();
    if all.len() <= cfg.leaf_max && leaf_build(&mut scratch[..], 0, types, &all, cfg.leaf_max) {
        // Merge the right leaf into the left one and unlink it.
        let next = sibling(p.page(rid)?);
        if !leaf_build(p.page_mut(lid)?, lid, types, &all, cfg.leaf_max) {
            return Err(tree_corrupt("merged leaf does not fit"));
        }
        set_sibling(p.page_mut(lid)?, next);
        p.free(rid)?;
        internal_remove(p.page_mut(pid)?, ri);
        return fix_internal(p, cfg, root, &path, path.len() - 1);
    }
    // Borrow: redistribute both leaves evenly by bytes.
    let (l, r) = split_leaf(types, &all, cfg.leaf_max)?;
    if l.len() == left_len {
        return Ok(root);
    }
    let sep = r[0].key;
    if !leaf_build(p.page_mut(lid)?, lid, types, l, cfg.leaf_max)
        || !leaf_build(p.page_mut(rid)?, rid, types, r, cfg.leaf_max)
    {
        return Err(tree_corrupt("rebalanced leaves do not fit"));
    }
    internal_set_key(p.page_mut(pid)?, li, sep);
    Ok(root)
}

/// Removes the freed child named by `path.last()` from its parent, freeing
/// parents left without children, then fixes underfull nodes.
fn remove_child_up(
    p: &mut dyn Pager,
    cfg: TreeCfg,
    types: &[ScalarType],
    root: u64,
    mut path: Vec<(u64, usize)>,
) -> StoreResult<u64> {
    while let Some((pid, i)) = path.pop() {
        let b = p.page_mut(pid)?;
        if count(b) > 0 {
            internal_remove(b, i);
            path.push((pid, i));
            let depth = path.len() - 1;
            return fix_internal(p, cfg, root, &path, depth);
        }
        if pid == root {
            if !leaf_build(b, pid, types, &[], cfg.leaf_max) {
                return Err(tree_corrupt("empty root leaf does not fit"));
            }
            return Ok(root);
        }
        p.free(pid)?;
    }
    Ok(root)
}

/// Fixes underfull internal nodes from `path[depth]` up: merges with the
/// neighbour under the same parent when the keys fit, else redistributes.
fn fix_internal(
    p: &mut dyn Pager,
    cfg: TreeCfg,
    root: u64,
    path: &[(u64, usize)],
    mut depth: usize,
) -> StoreResult<u64> {
    loop {
        let x = path[depth].0;
        if x == root {
            return Ok(root);
        }
        let cx = count(p.page(x)?);
        if internal_sufficient_fill(cx, cfg.fanout) {
            return Ok(root);
        }
        let (g, gi) = path[depth - 1];
        let gc = count(p.page(g)?);
        if gc == 0 {
            return Ok(root);
        }
        let (li, ri) = sibling_pair(gi, gc);
        let (a, b, sep) = {
            let gb = p.page(g)?;
            (child(gb, li), child(gb, ri), internal_key(gb, li))
        };
        let (lvl, mut children, mut keys) = {
            let ab = p.page(a)?;
            let (c, k) = internal_parts(ab);
            (level(ab), c, k)
        };
        let (bc, bk) = {
            let bb = p.page(b)?;
            if kind(bb) != KIND_INTERNAL || level(bb) != lvl {
                return Err(tree_corrupt("internal neighbour level"));
            }
            internal_parts(bb)
        };
        children.extend(bc);
        keys.push(sep);
        keys.extend(bk);
        if keys.len() <= cfg.fanout {
            internal_build(p.page_mut(a)?, a, lvl, &children, &keys);
            p.free(b)?;
            internal_remove(p.page_mut(g)?, ri);
            depth -= 1;
            continue;
        }
        let mid = keys.len() / 2;
        internal_build(p.page_mut(a)?, a, lvl, &children[..=mid], &keys[..mid]);
        internal_build(
            p.page_mut(b)?,
            b,
            lvl,
            &children[mid + 1..],
            &keys[mid + 1..],
        );
        internal_set_key(p.page_mut(g)?, li, keys[mid]);
        return Ok(root);
    }
}

/// Replaces a root internal node with one child by that child, repeatedly.
fn collapse(p: &mut dyn Pager, mut root: u64) -> StoreResult<u64> {
    loop {
        let b = p.page(root)?;
        if can_collapse_root(kind(b), count(b)) {
            let only = child(b, 0);
            p.free(root)?;
            root = only;
        } else {
            return Ok(root);
        }
    }
}

/// The leaf left of the subtree reached by `path`, if any.
fn prev_leaf(p: &mut dyn Pager, path: &[(u64, usize)]) -> StoreResult<Option<u64>> {
    if let Some((pid, idx)) = prev_leaf_anchor(path) {
        let mut id = child(p.page(pid)?, idx);
        for _ in 0..=MAX_DEPTH {
            let b = p.page(id)?;
            match kind(b) {
                KIND_INTERNAL => id = child(b, count(b)),
                KIND_LEAF => return Ok(Some(id)),
                _ => return Err(tree_corrupt("unexpected page kind")),
            }
        }
        return Err(tree_corrupt("too deep"));
    }
    Ok(None)
}

/// Visits versions with `lo <= key <= hi` in key order until `f` returns
/// `false`.
pub(crate) fn visit(
    p: &mut dyn Pager,
    root: u64,
    lo: Key,
    hi: Key,
    f: &mut dyn FnMut(Entry) -> StoreResult<bool>,
) -> StoreResult<()> {
    visit_at(p, root, lo, hi, None, 0, f).map(drop)
}
fn visit_at(
    p: &mut dyn Pager,
    id: u64,
    lo: Key,
    hi: Key,
    expect: Option<u8>,
    depth: usize,
    f: &mut dyn FnMut(Entry) -> StoreResult<bool>,
) -> StoreResult<bool> {
    if tree_depth_exceeded(depth) {
        return Err(tree_corrupt("too deep"));
    }
    enum Node {
        Inner(Vec<u64>, u8),
        Leaf(Vec<Entry>),
    }
    let node = {
        let b = p.page(id)?;
        if expect.is_some_and(|l| l != level(b)) {
            return Err(tree_corrupt("child level"));
        }
        match kind(b) {
            KIND_INTERNAL => {
                let (from, to) = (route(b, lo), route(b, hi));
                Node::Inner((from..=to).map(|i| child(b, i)).collect(), level(b) - 1)
            }
            KIND_LEAF => {
                let (_, entries) = leaf_decode(b)?;
                Node::Leaf(
                    entries
                        .into_iter()
                        .filter(|e| lo <= e.key && e.key <= hi)
                        .collect(),
                )
            }
            _ => return Err(tree_corrupt("unexpected page kind")),
        }
    };
    match node {
        Node::Inner(children, lvl) => {
            for c in children {
                if !visit_at(p, c, lo, hi, Some(lvl), depth + 1, f)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
        Node::Leaf(entries) => {
            for e in entries {
                if !f(e)? {
                    return Ok(false);
                }
            }
            Ok(true)
        }
    }
}

/// Every page of the tree (for dropping a table).
pub(crate) fn pages(p: &mut dyn Pager, root: u64, out: &mut Vec<u64>) -> StoreResult<()> {
    let mut stack = vec![(root, 0usize)];
    while let Some((id, depth)) = stack.pop() {
        if tree_depth_exceeded(depth) || pages_limit_exceeded(out.len()) {
            return Err(tree_corrupt("too deep"));
        }
        out.push(id);
        let b = p.page(id)?;
        if kind(b) == KIND_INTERNAL {
            for i in 0..=count(b) {
                stack.push((child(b, i), depth + 1));
            }
        }
    }
    Ok(())
}

/// Shape of a validated tree.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct TreeShape {
    pub height: usize,
    pub leaves: usize,
    pub internal: usize,
    pub versions: usize,
}
/// Validates the whole tree: uniform leaf depth, child levels, every key
/// inside its separators, leaf schemas, and no page reached twice.
pub(crate) fn check(p: &mut dyn Pager, root: u64, types: &[ScalarType]) -> StoreResult<TreeShape> {
    let mut shape = TreeShape::default();
    let mut seen = std::collections::BTreeSet::new();
    let mut leaf_depth = None;
    let mut links = Vec::new();
    check_at(
        p,
        root,
        Key::MIN,
        None,
        0,
        types,
        &mut shape,
        &mut seen,
        &mut leaf_depth,
        &mut links,
    )?;
    for w in links.windows(2) {
        if w[0].1 != w[1].0 {
            return Err(tree_corrupt("right-sibling chain differs from key order"));
        }
    }
    if links.last().is_some_and(|l| l.1 != 0) {
        return Err(tree_corrupt("last leaf has a right sibling"));
    }
    shape.height = leaf_depth.unwrap_or(0) + 1;
    Ok(shape)
}
#[allow(clippy::too_many_arguments)]
fn check_at(
    p: &mut dyn Pager,
    id: u64,
    lo: Key,
    hi: Option<Key>,
    depth: usize,
    types: &[ScalarType],
    shape: &mut TreeShape,
    seen: &mut std::collections::BTreeSet<u64>,
    leaf_depth: &mut Option<usize>,
    links: &mut Vec<(u64, u64)>,
) -> StoreResult<()> {
    if tree_depth_exceeded(depth) || !seen.insert(id) {
        return Err(tree_corrupt("cycle or too deep"));
    }
    let b = p.page(id)?;
    match kind(b) {
        KIND_INTERNAL => {
            shape.internal += 1;
            let (children, keys) = internal_parts(b);
            for (i, &c) in children.iter().enumerate() {
                let clo = if i == 0 { lo } else { keys[i - 1] };
                let chi = keys.get(i).copied().or(hi);
                if i > 0 && (keys[i - 1] < lo || hi.is_some_and(|h| keys[i - 1] >= h)) {
                    return Err(tree_corrupt("separator outside its range"));
                }
                check_at(
                    p,
                    c,
                    clo,
                    chi,
                    depth + 1,
                    types,
                    shape,
                    seen,
                    leaf_depth,
                    links,
                )?;
            }
            Ok(())
        }
        KIND_LEAF => {
            let (lay, entries) = leaf_decode(b)?;
            if lay.types != types {
                return Err(tree_corrupt("leaf schema"));
            }
            if entries
                .iter()
                .any(|e| e.key < lo || hi.is_some_and(|h| e.key >= h))
            {
                return Err(tree_corrupt("key outside its separators"));
            }
            if *leaf_depth.get_or_insert(depth) != depth {
                return Err(tree_corrupt("leaves at different depths"));
            }
            if depth > 0 && entries.is_empty() {
                return Err(tree_corrupt("empty non-root leaf"));
            }
            links.push((id, sibling(b)));
            shape.leaves += 1;
            shape.versions += entries.len();
            Ok(())
        }
        _ => Err(tree_corrupt("unexpected page kind")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

    struct MemPager {
        pages: HashMap<u64, Box<Page>>,
        next: u64,
    }

    impl Pager for MemPager {
        fn page(&mut self, id: u64) -> StoreResult<&Page> {
            self.pages
                .get(&id)
                .map(|p| &**p)
                .ok_or_else(|| tree_corrupt("missing page"))
        }
        fn page_mut(&mut self, id: u64) -> StoreResult<&mut Page> {
            self.pages
                .get_mut(&id)
                .map(|p| &mut **p)
                .ok_or_else(|| tree_corrupt("missing page"))
        }
        fn alloc(&mut self) -> StoreResult<u64> {
            let id = self.next;
            self.next += 1;
            self.pages.insert(id, new_page());
            Ok(id)
        }
        fn free(&mut self, id: u64) -> StoreResult<()> {
            self.pages.remove(&id);
            Ok(())
        }
    }

    /// The Rust descent the step machine replaced.
    fn descend_reference(
        p: &mut dyn Pager,
        root: u64,
        key: Key,
    ) -> StoreResult<(Vec<(u64, usize)>, u64)> {
        let mut path = Vec::new();
        let mut id = root;
        let mut expect: Option<u8> = None;
        loop {
            let b = p.page(id)?;
            if expect.is_some_and(|l| l != level(b)) {
                return Err(tree_corrupt("child level"));
            }
            match kind(b) {
                KIND_INTERNAL => {
                    let i = route(b, key);
                    expect = Some(level(b).wrapping_sub(1));
                    path.push((id, i));
                    id = child(b, i);
                    if path.len() > MAX_DEPTH {
                        return Err(tree_corrupt("too deep"));
                    }
                }
                KIND_LEAF => return Ok((path, id)),
                _ => return Err(tree_corrupt("unexpected page kind")),
            }
        }
    }

    fn same(a: StoreResult<(Vec<(u64, usize)>, u64)>, b: StoreResult<(Vec<(u64, usize)>, u64)>) {
        match (a, b) {
            (Ok(x), Ok(y)) => assert_eq!(x, y),
            (Err(x), Err(y)) => assert_eq!(x.to_string(), y.to_string()),
            (x, y) => panic!("descent differs: {x:?} vs {y:?}"),
        }
    }

    #[test]
    fn descent_matches_the_rust_reference() {
        let cfg = TreeCfg {
            fanout: 3,
            leaf_max: 2,
        };
        let types = [ScalarType::U64];
        let mut p = MemPager {
            pages: HashMap::new(),
            next: 2,
        };
        let mut root = new_leaf(&mut p, &types, cfg).unwrap();
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut keys = Vec::new();
        for n in 0..400u64 {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            let key = Key::version(seed >> 40, n + 1);
            keys.push(key);
            let e = Entry {
                key,
                tomb: false,
                values: vec![crate::Value::U64(n)],
            };
            root = insert(&mut p, cfg, &types, root, e).unwrap();
            if n % 25 == 0 {
                for &k in &keys {
                    same(descend(&mut p, root, k), descend_reference(&mut p, root, k));
                }
            }
        }
        for probe in [Key::MIN, Key::MAX, Key::version(u64::MAX, 0)] {
            same(
                descend(&mut p, root, probe),
                descend_reference(&mut p, root, probe),
            );
        }
        // Corrupt pages: a wrong child level, an unknown kind, a cycle.
        let key = keys[7];
        let (path, leaf) = descend_reference(&mut p, root, key).unwrap();
        assert!(path.len() >= 2);
        let (mid, _) = path[1];
        for byte in [0u8, 1, 2, 7, 255] {
            let saved = p.pages[&mid][25];
            p.pages.get_mut(&mid).unwrap()[25] = byte;
            same(
                descend(&mut p, root, key),
                descend_reference(&mut p, root, key),
            );
            p.pages.get_mut(&mid).unwrap()[25] = saved;
            let saved = p.pages[&leaf][24];
            p.pages.get_mut(&leaf).unwrap()[24] = byte;
            same(
                descend(&mut p, root, key),
                descend_reference(&mut p, root, key),
            );
            p.pages.get_mut(&leaf).unwrap()[24] = saved;
        }
        let (rootpage, i) = path[0];
        let saved = child(&p.pages[&rootpage][..], i);
        p.pages.get_mut(&rootpage).unwrap()[32 + 4 * i..36 + 4 * i]
            .copy_from_slice(&(rootpage as u32).to_le_bytes());
        same(
            descend(&mut p, root, key),
            descend_reference(&mut p, root, key),
        );
        p.pages.get_mut(&rootpage).unwrap()[32 + 4 * i..36 + 4 * i]
            .copy_from_slice(&(saved as u32).to_le_bytes());
        same(
            descend(&mut p, root, key),
            descend_reference(&mut p, root, key),
        );
    }

    /// ABBA timing of the step machine against the Rust reference on a deep
    /// tree: `cargo test --release -- --ignored descent_abba --nocapture`.
    #[test]
    #[ignore]
    fn descent_abba() {
        const KEYS: u64 = 20_000;
        const ROUNDS: usize = 40;
        const PASSES: usize = 20;
        let cfg = TreeCfg {
            fanout: 4,
            leaf_max: 8,
        };
        let types = [ScalarType::U64];
        let mut p = MemPager {
            pages: HashMap::new(),
            next: 2,
        };
        let mut root = new_leaf(&mut p, &types, cfg).unwrap();
        let mut keys = Vec::new();
        for n in 0..KEYS {
            let key = Key::version(n.wrapping_mul(0x9e37_79b9_7f4a_7c15) >> 40, n + 1);
            keys.push(key);
            let e = Entry {
                key,
                tomb: false,
                values: vec![crate::Value::U64(n)],
            };
            root = insert(&mut p, cfg, &types, root, e).unwrap();
        }
        let mut run = |port: bool| {
            let t = std::time::Instant::now();
            let mut sum = 0u64;
            for _ in 0..PASSES {
                for &k in &keys {
                    let r = if port {
                        descend(&mut p, root, k)
                    } else {
                        descend_reference(&mut p, root, k)
                    };
                    sum = sum.wrapping_add(r.unwrap().1);
                }
            }
            std::hint::black_box(sum);
            t.elapsed().as_secs_f64()
        };
        let mut ratios = Vec::new();
        for _ in 0..ROUNDS {
            let (a1, b1, b2, a2) = (run(false), run(true), run(true), run(false));
            ratios.push((b1 + b2) / (a1 + a2));
        }
        let n = ratios.len() as f64;
        let mean = ratios.iter().sum::<f64>() / n;
        let var = ratios.iter().map(|r| (r - mean).powi(2)).sum::<f64>() / (n - 1.0);
        let half = 1.96 * (var / n).sqrt();
        println!(
            "descend port/rust {mean:.3}x [{:.3}, {:.3}]",
            mean - half,
            mean + half
        );
    }

    fn split_candidates_reference(sizes: &[u64], leaf_max: usize) -> Vec<u64> {
        if sizes.len() < 2 || leaf_max == 0 {
            return Vec::new();
        }
        let total: u64 = sizes.iter().sum();
        let mut prefix = Vec::with_capacity(sizes.len() + 1);
        prefix.push(0u64);
        for &s in sizes {
            prefix.push(prefix.last().expect("seeded") + s);
        }
        let mut ks: Vec<usize> = (1..sizes.len())
            .filter(|&k| k <= leaf_max && sizes.len() - k <= leaf_max)
            .collect();
        ks.sort_by_key(|&k| (2 * prefix[k]).abs_diff(total));
        ks.into_iter().map(|k| k as u64).collect()
    }

    #[test]
    fn vesper_split_candidates_matches_reference() {
        let mut seed = 0x5117_c41d_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        for case in 0..200 {
            let n = (next() % 40) as usize;
            let leaf_max = 1 + (next() % 30) as usize;
            let sizes: Vec<u64> = (0..n)
                .map(|_| {
                    if next() % 8 == 0 {
                        0
                    } else {
                        16 + (next() % 256)
                    }
                })
                .collect();
            assert_eq!(
                crate::port::binding::leaf_split_candidates(&sizes, leaf_max as u64),
                split_candidates_reference(&sizes, leaf_max),
                "case {case}"
            );
        }
        assert_eq!(
            crate::port::binding::leaf_split_candidates(&[], 10),
            Vec::<u64>::new()
        );
        assert_eq!(
            crate::port::binding::leaf_split_candidates(&[32], 10),
            Vec::<u64>::new()
        );
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_split_candidates() {
        const ITERS: usize = 2000;
        const EPOCHS: usize = 15;
        let sizes: Vec<u64> = (0..32).map(|i| 32 + ((i * 37) % 128) as u64).collect();
        let leaf_max = 24usize;
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            std::hint::black_box(crate::port::binding::leaf_split_candidates(
                std::hint::black_box(&sizes),
                leaf_max as u64,
            ));
        };
        let rust = || {
            std::hint::black_box(split_candidates_reference(
                std::hint::black_box(&sizes),
                leaf_max,
            ));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "btree::split_candidates port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    fn leaf_sufficient_fill_reference(n: usize, cap: usize) -> bool {
        n > 0 && LEAF_MIN_FILL_DIVISOR * n >= cap
    }

    fn internal_sufficient_fill_reference(keys: usize, fanout: usize) -> bool {
        keys > 0 && INTERNAL_MIN_FILL_DIVISOR * keys >= fanout
    }

    fn sibling_pair_reference(i: usize, parent_keys: usize) -> (usize, usize) {
        if i < parent_keys {
            (i, i + 1)
        } else {
            (i - 1, i)
        }
    }

    #[test]
    fn vesper_rebalance_helpers_match_reference() {
        let mut seed = 0x6743_b41a_ce01_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        for case in 0..300 {
            let n = (next() % 128) as usize;
            let cap = 1 + (next() % 128) as usize;
            assert_eq!(
                leaf_sufficient_fill(n, cap),
                leaf_sufficient_fill_reference(n, cap),
                "leaf fill case {case}"
            );
            let keys = (next() % 128) as usize;
            let fanout = 3 + (next() % 128) as usize;
            assert_eq!(
                internal_sufficient_fill(keys, fanout),
                internal_sufficient_fill_reference(keys, fanout),
                "internal fill case {case}"
            );
            let parent_keys = 1 + (next() % 64) as usize;
            let idx = (next() % (parent_keys as u64 + 1)) as usize;
            assert_eq!(
                sibling_pair(idx, parent_keys),
                sibling_pair_reference(idx, parent_keys),
                "sibling pair case {case}"
            );
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_rebalance_helpers() {
        const ITERS: usize = 50000;
        const EPOCHS: usize = 15;
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let a = leaf_sufficient_fill(std::hint::black_box(12), std::hint::black_box(36));
            let b = internal_sufficient_fill(std::hint::black_box(4), std::hint::black_box(9));
            let c = sibling_pair(std::hint::black_box(3), std::hint::black_box(5));
            std::hint::black_box((a, b, c));
        };
        let rust = || {
            let a =
                leaf_sufficient_fill_reference(std::hint::black_box(12), std::hint::black_box(36));
            let b = internal_sufficient_fill_reference(
                std::hint::black_box(4),
                std::hint::black_box(9),
            );
            let c = sibling_pair_reference(std::hint::black_box(3), std::hint::black_box(5));
            std::hint::black_box((a, b, c));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "btree::rebalance_helpers port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }

    fn tree_depth_exceeded_reference(depth: usize) -> bool {
        depth > MAX_DEPTH
    }

    fn pages_limit_exceeded_reference(count: usize) -> bool {
        count > MAX_TREE_PAGES
    }

    fn can_collapse_root_reference(page_kind: u8, key_count: usize) -> bool {
        page_kind == KIND_INTERNAL && key_count == 0
    }

    fn prev_leaf_anchor_reference(path: &[(u64, usize)]) -> Option<(u64, usize)> {
        for &(pid, i) in path.iter().rev() {
            if i > 0 {
                return Some((pid, i - 1));
            }
        }
        None
    }

    #[test]
    fn vesper_tree_bounds_and_anchor_match_reference() {
        let mut seed = 0x6743_b00d_5a4c_u64;
        let mut next = || {
            seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1);
            seed
        };
        for case in 0..300 {
            let depth = (next() % 40) as usize;
            assert_eq!(
                tree_depth_exceeded(depth),
                tree_depth_exceeded_reference(depth),
                "depth case {case}"
            );
            let pages_cnt = if case % 2 == 0 {
                MAX_TREE_PAGES.saturating_sub((next() % 8) as usize)
            } else {
                MAX_TREE_PAGES + (next() % 8) as usize
            };
            assert_eq!(
                pages_limit_exceeded(pages_cnt),
                pages_limit_exceeded_reference(pages_cnt),
                "pages case {case}"
            );
            let page_kind = match next() % 3 {
                0 => KIND_INTERNAL,
                1 => KIND_LEAF,
                _ => (next() % 32) as u8,
            };
            let key_count = (next() % 4) as usize;
            assert_eq!(
                can_collapse_root(page_kind, key_count),
                can_collapse_root_reference(page_kind, key_count),
                "collapse case {case}"
            );
            let path_len = (next() % 40) as usize;
            let mut path = Vec::with_capacity(path_len);
            for _ in 0..path_len {
                let pid = 1 + (next() % 1000);
                let idx = if next() % 3 == 0 {
                    0
                } else {
                    (next() % 16) as usize
                };
                path.push((pid, idx));
            }
            assert_eq!(
                prev_leaf_anchor(&path),
                prev_leaf_anchor_reference(&path),
                "anchor case {case}"
            );
        }
    }

    #[test]
    #[ignore = "ABBA benchmark"]
    fn abba_tree_bounds_and_anchor() {
        const ITERS: usize = 20000;
        const EPOCHS: usize = 15;
        let path: Vec<(u64, usize)> = vec![(10, 3), (20, 0), (30, 0), (40, 0)];
        let time = |f: &dyn Fn()| {
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let a = tree_depth_exceeded(std::hint::black_box(16));
            let b = pages_limit_exceeded(std::hint::black_box(1024));
            let c = can_collapse_root(std::hint::black_box(KIND_INTERNAL), std::hint::black_box(0));
            let d = prev_leaf_anchor(std::hint::black_box(&path));
            std::hint::black_box((a, b, c, d));
        };
        let rust = || {
            let a = tree_depth_exceeded_reference(std::hint::black_box(16));
            let b = pages_limit_exceeded_reference(std::hint::black_box(1024));
            let c = can_collapse_root_reference(
                std::hint::black_box(KIND_INTERNAL),
                std::hint::black_box(0),
            );
            let d = prev_leaf_anchor_reference(std::hint::black_box(&path));
            std::hint::black_box((a, b, c, d));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "btree::bounds_and_anchor port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
