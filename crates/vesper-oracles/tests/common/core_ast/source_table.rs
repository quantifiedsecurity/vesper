use super::Span;
use std::{
    collections::BTreeMap,
    ops::{Bound, Index, RangeBounds},
    path::PathBuf,
    sync::Arc,
};

/// A selected source within a package graph, independent of assembly order.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct PackageFileId {
    pub package: String,
    pub relative: PathBuf,
    pub view: SourceView,
}

/// The source fed to the compiler and the original text shown for sugar diagnostics.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum SourceView {
    Module,
    SugarOriginal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceFileRange {
    pub id: PackageFileId,
    pub base: usize,
    pub len: usize,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Layout {
    by_offset: Vec<SourceFileRange>,
    by_id: BTreeMap<PackageFileId, usize>,
}

/// Maps spans from the flat AST and diagnostic wire format to local ranges.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SourceLayout(Option<Arc<Layout>>);

impl SourceLayout {
    pub fn new(mut files: Vec<SourceFileRange>) -> Self {
        if files.is_empty() {
            return Self::default();
        }
        files.sort_by_key(|file| file.base);
        assert!(
            files
                .windows(2)
                .all(|pair| pair[0].base + pair[0].len < pair[1].base)
        );
        let by_id: BTreeMap<_, _> = files
            .iter()
            .enumerate()
            .map(|(index, file)| (file.id.clone(), index))
            .collect();
        assert_eq!(by_id.len(), files.len());
        Self(Some(Arc::new(Layout {
            by_offset: files,
            by_id,
        })))
    }

    /// Both endpoints must belong to the same file. Spans after the source
    /// and spans crossing a file boundary use the synthetic coordinate space.
    fn local(&self, (start, end): (usize, usize)) -> Option<(&PackageFileId, (usize, usize))> {
        let files = &self.0.as_ref()?.by_offset;
        let index = files
            .partition_point(|file| file.base <= start)
            .checked_sub(1)?;
        let file = &files[index];
        let start = start - file.base;
        let end = end.checked_sub(file.base)?;
        (start <= end && end <= file.len).then_some((&file.id, (start, end)))
    }

    /// A rule in the original source and its implementation in the
    /// expanded module share an owner even though their byte ranges
    /// belong to distinct source views. Synthetic ranges have no owner.
    pub fn same_module(&self, first: &Span, second: &Span) -> bool {
        let owner = |s: &Span| self.local((s.start, s.end)).map(|(id, _)| id);
        matches!((owner(first), owner(second)), (Some(a), Some(b))
            if a.package == b.package && a.relative == b.relative)
    }

    fn base(&self, id: &PackageFileId) -> usize {
        let layout = self.0.as_ref().expect("package source table has a layout");
        layout.by_offset[layout.by_id[id]].base
    }
}

type ByteRange = (usize, usize);

/// A compiler fact table. Package facts are stored by file identity and
/// local range. Standalone source and synthesized ranges use their own map.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceTable<V> {
    layout: SourceLayout,
    files: BTreeMap<PackageFileId, BTreeMap<ByteRange, V>>,
    unmapped: BTreeMap<ByteRange, V>,
}

impl<V> Default for SourceTable<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> SourceTable<V> {
    pub fn new() -> Self {
        Self::with_layout(SourceLayout::default())
    }

    pub fn with_layout(layout: SourceLayout) -> Self {
        Self {
            layout,
            files: BTreeMap::new(),
            unmapped: BTreeMap::new(),
        }
    }

    pub fn get(&self, range: &ByteRange) -> Option<&V> {
        match self.layout.local(*range) {
            Some((id, local)) => self.files.get(id)?.get(&local),
            None => self.unmapped.get(range),
        }
    }

    pub fn contains_key(&self, range: &ByteRange) -> bool {
        self.get(range).is_some()
    }

    pub fn insert(&mut self, range: ByteRange, value: V) -> Option<V> {
        match self.layout.local(range) {
            Some((id, local)) => {
                if let Some(rows) = self.files.get_mut(id) {
                    return rows.insert(local, value);
                }
                self.files
                    .insert(id.clone(), BTreeMap::from([(local, value)]));
                None
            }
            None => self.unmapped.insert(range, value),
        }
    }

    pub fn remove(&mut self, range: &ByteRange) -> Option<V> {
        match self.layout.local(*range) {
            Some((id, local)) => {
                let rows = self.files.get_mut(id)?;
                let removed = rows.remove(&local);
                if rows.is_empty() {
                    self.files.remove(id);
                }
                removed
            }
            None => self.unmapped.remove(range),
        }
    }

    pub fn len(&self) -> usize {
        self.unmapped.len() + self.files.values().map(BTreeMap::len).sum::<usize>()
    }

    pub fn is_empty(&self) -> bool {
        self.unmapped.is_empty() && self.files.is_empty()
    }

    pub fn values(&self) -> impl Iterator<Item = &V> {
        self.unmapped
            .values()
            .chain(self.files.values().flat_map(BTreeMap::values))
    }

    pub fn values_mut(&mut self) -> impl Iterator<Item = &mut V> {
        self.unmapped
            .values_mut()
            .chain(self.files.values_mut().flat_map(BTreeMap::values_mut))
    }

    pub fn clear(&mut self) {
        self.files.clear();
        self.unmapped.clear();
    }

    pub fn retain(&mut self, mut keep: impl FnMut(&ByteRange, &mut V) -> bool) {
        self.unmapped.retain(&mut keep);
        self.files.retain(|id, rows| {
            let base = self.layout.base(id);
            rows.retain(|&(start, end), value| keep(&(base + start, base + end), value));
            !rows.is_empty()
        });
    }

    pub fn file(&self, id: &PackageFileId) -> impl Iterator<Item = (Span, &V)> {
        self.files
            .get(id)
            .into_iter()
            .flatten()
            .map(|(&(start, end), value)| (start..end, value))
    }

    /// Project to the flat coordinates understood by legacy AST consumers.
    pub fn iter(&self) -> impl Iterator<Item = (ByteRange, &V)> {
        self.range(..)
    }

    pub fn keys(&self) -> impl Iterator<Item = ByteRange> + '_ {
        self.iter().map(|(range, _)| range)
    }

    pub fn range(
        &self,
        bounds: impl RangeBounds<ByteRange>,
    ) -> impl Iterator<Item = (ByteRange, &V)> {
        let bounds = (bounds.start_bound().cloned(), bounds.end_bound().cloned());
        let offset = |bound: Bound<ByteRange>, default| match bound {
            Bound::Included((start, _)) | Bound::Excluded((start, _)) => start,
            Bound::Unbounded => default,
        };
        let first = offset(bounds.0, 0);
        let last = offset(bounds.1, usize::MAX);
        let mut unmapped = self
            .unmapped
            .range(bounds)
            .map(|(&range, value)| (range, value))
            .peekable();
        let mut local = self
            .layout
            .0
            .iter()
            .flat_map(move |layout| {
                let index = layout
                    .by_offset
                    .partition_point(|file| file.base + file.len < first);
                &layout.by_offset[index..]
            })
            .take_while(move |file| file.base <= last)
            .flat_map(move |file| {
                self.files
                    .get(&file.id)
                    .into_iter()
                    .flat_map(move |rows| {
                        rows.range(
                            (first.saturating_sub(file.base), 0)..=(last - file.base, usize::MAX),
                        )
                    })
                    .map(move |(&(start, end), value)| {
                        ((file.base + start, file.base + end), value)
                    })
            })
            .filter(move |(range, _)| bounds.contains(range))
            .peekable();
        std::iter::from_fn(move || match (unmapped.peek(), local.peek()) {
            (Some((a, _)), Some((b, _))) if b < a => local.next(),
            (Some(_), _) => unmapped.next(),
            (None, _) => local.next(),
        })
    }

    /// More than one source can participate in an arbitrary range, but a function in
    /// an assembled package normally lies wholly within one file.
    pub fn keys_within(&self, start: usize, end: usize) -> Vec<ByteRange> {
        self.range((start, 0)..=(end, usize::MAX))
            .filter_map(|(key, _)| (key.1 <= end).then_some(key))
            .collect()
    }

    /// Apply one layer of changes from the same compiler pass without
    /// converting the keys back through the flat source coordinates.
    pub fn apply_changes(&mut self, edits: &mut SourceTable<Option<V>>) {
        debug_assert_eq!(self.layout, edits.layout);
        fn apply<V>(rows: &mut BTreeMap<ByteRange, V>, edits: BTreeMap<ByteRange, Option<V>>) {
            for (key, value) in edits {
                match value {
                    Some(value) => {
                        rows.insert(key, value);
                    }
                    None => {
                        rows.remove(&key);
                    }
                }
            }
        }
        apply(&mut self.unmapped, std::mem::take(&mut edits.unmapped));
        for (id, changed) in std::mem::take(&mut edits.files) {
            let rows = self.files.entry(id.clone()).or_default();
            apply(rows, changed);
            if rows.is_empty() {
                self.files.remove(&id);
            }
        }
    }
}

impl<V> FromIterator<(ByteRange, V)> for SourceTable<V> {
    fn from_iter<T: IntoIterator<Item = (ByteRange, V)>>(iter: T) -> Self {
        Self {
            unmapped: iter.into_iter().collect(),
            ..Self::new()
        }
    }
}

impl<V> Extend<(ByteRange, V)> for SourceTable<V> {
    fn extend<T: IntoIterator<Item = (ByteRange, V)>>(&mut self, iter: T) {
        for (range, value) in iter {
            self.insert(range, value);
        }
    }
}

impl<V> IntoIterator for SourceTable<V> {
    type Item = (ByteRange, V);
    type IntoIter = std::collections::btree_map::IntoIter<ByteRange, V>;

    fn into_iter(mut self) -> Self::IntoIter {
        for (id, rows) in self.files {
            let base = self.layout.base(&id);
            self.unmapped.extend(
                rows.into_iter()
                    .map(|((start, end), value)| ((base + start, base + end), value)),
            );
        }
        self.unmapped.into_iter()
    }
}

impl<'a, V> IntoIterator for &'a SourceTable<V> {
    type Item = (ByteRange, &'a V);
    type IntoIter = Box<dyn Iterator<Item = Self::Item> + 'a>;

    fn into_iter(self) -> Self::IntoIter {
        Box::new(self.iter())
    }
}

impl<V> Index<&ByteRange> for SourceTable<V> {
    type Output = V;

    fn index(&self, range: &ByteRange) -> &V {
        self.get(range).expect("no compiler fact for source range")
    }
}
