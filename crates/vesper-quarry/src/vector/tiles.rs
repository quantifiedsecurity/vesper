//! AoSoA result tiles (§24.3 `tiled(16)` output): rows are grouped in tiles
//! of 16 lanes; inside a tile each fixed-width ("hot") column is one
//! contiguous `[u64; 16]` lane array, and text/bytes ("cold") columns are
//! `(offset, len)` lane arrays into one byte arena of the tile set.
//!
//! A [`TileSet`] is reused across executions: `execute_tiled` clears it but
//! keeps its tiles and arena, so refilling a warmed set with a result of the
//! same shape and size allocates no tiles and no arena space.
use super::VectorEngine;
use crate::execute::DataSet;
use crate::plan::PreparedQuery;
use crate::port::{self, VMode};
use crate::{ColumnDef, Error, ErrorKind, HermeticCatalog, Result, ScalarType, Value};
use std::collections::BTreeMap;

/// Rows per tile.
pub const TILE_LANES: usize = 16;

/// One tile: up to 16 rows of every output column.
#[derive(Clone, Debug, PartialEq)]
pub struct Tile {
    lanes: usize,
    hot: Vec<[u64; TILE_LANES]>,
    cold: Vec<[(u32, u32); TILE_LANES]>,
    /// Bit `lane` of `nulls[column]` is set for SQL NULL.
    nulls: Vec<u16>,
}
impl Tile {
    fn new(hot: usize, cold: usize, columns: usize) -> Self {
        Self {
            lanes: 0,
            hot: vec![[0; TILE_LANES]; hot],
            cold: vec![[(0, 0); TILE_LANES]; cold],
            nulls: vec![0; columns],
        }
    }
    fn reset(&mut self) {
        self.lanes = 0;
        self.nulls.iter_mut().for_each(|m| *m = 0);
    }
    pub fn lanes(&self) -> usize {
        self.lanes
    }
    /// Lane array of hot column `k` (the k-th fixed-width output column):
    /// u64 values, i64 and f64 bit patterns, booleans as 0/1.
    pub fn hot(&self, k: usize) -> &[u64; TILE_LANES] {
        &self.hot[k]
    }
    pub fn null_mask(&self, column: usize) -> u16 {
        self.nulls[column]
    }
}

/// A borrowed cell of a projected batch.
enum Cell<'a> {
    Null,
    Word(u64),
    Bytes(&'a [u8]),
}
/// The cell of a value triple of the port's output (`[tag, a, b]`, text
/// and bytes as a range of `text`).
fn word_cell<'a>(w: &[u64], text: &'a [u8]) -> Cell<'a> {
    const CELL_WORD: u64 = 1;
    const CELL_BYTES: u64 = 2;
    const CELL_OUT_WORDS: usize = 2;
    let mut cell_out = [0u64; CELL_OUT_WORDS];
    match crate::port::binding::vector_tile_word_cell(w, text.len() as u64, &mut cell_out) {
        CELL_BYTES => {
            let (off, len) = (cell_out[0] as usize, cell_out[1] as usize);
            Cell::Bytes(&text[off..off + len])
        }
        CELL_WORD => Cell::Word(cell_out[0]),
        _ => Cell::Null,
    }
}

#[cfg(test)]
fn word_cell_reference<'a>(w: &[u64], text: &'a [u8]) -> Cell<'a> {
    match w {
        [port::VAL_NULL, ..] => Cell::Null,
        [port::VAL_TEXT | port::VAL_BYTES, off, len] => {
            let (off, len) = (*off as usize, *len as usize);
            Cell::Bytes(text.get(off..off + len).unwrap_or_default())
        }
        [_, x, _] => Cell::Word(*x),
        _ => Cell::Null,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Place {
    Hot(usize),
    Cold(usize),
}

/// Reusable AoSoA output of a query.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TileSet {
    columns: Vec<ColumnDef>,
    places: Vec<Place>,
    tiles: Vec<Tile>,
    used: usize,
    len: usize,
    arena: Vec<u8>,
}
impl TileSet {
    pub fn new() -> Self {
        Self::default()
    }
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn columns(&self) -> &[ColumnDef] {
        &self.columns
    }
    /// Tiles holding the current rows (the last one may be partial).
    pub fn tiles(&self) -> &[Tile] {
        &self.tiles[..self.used]
    }
    /// Tiles allocated, including ones kept for reuse.
    pub fn allocated_tiles(&self) -> usize {
        self.tiles.len()
    }
    pub fn arena_capacity(&self) -> usize {
        self.arena.capacity()
    }
    /// Index among hot columns of output column `c`, if it is fixed-width.
    pub fn hot_index(&self, c: usize) -> Option<usize> {
        const PLACE_HOT: u64 = 0;
        const PLACE_COLD: u64 = 1;
        const IDX_OUT_WORDS: usize = 1;
        let (kind, idx) = match self.places.get(c) {
            Some(Place::Hot(k)) => (PLACE_HOT, *k as u64),
            Some(Place::Cold(k)) => (PLACE_COLD, *k as u64),
            None => (PLACE_COLD, 0),
        };
        let mut idx_out = [0u64; IDX_OUT_WORDS];
        if crate::port::binding::vector_tile_hot_index(
            c as u64,
            self.places.len() as u64,
            kind,
            idx,
            &mut idx_out,
        ) {
            Some(idx_out[0] as usize)
        } else {
            None
        }
    }

    #[cfg(test)]
    fn hot_index_reference(&self, c: usize) -> Option<usize> {
        match self.places.get(c) {
            Some(Place::Hot(k)) => Some(*k),
            _ => None,
        }
    }
    fn shape(columns: &[ColumnDef]) -> (Vec<Place>, usize, usize) {
        const COL_TAG_U64: u8 = 0;
        const COL_TAG_I64: u8 = 1;
        const COL_TAG_F64: u8 = 2;
        const COL_TAG_BOOL: u8 = 3;
        const COL_TAG_TEXT: u8 = 4;
        const COL_TAG_BYTES: u8 = 5;
        const PLACE_HOT: u64 = 0;
        const PLACE_STRIDE: usize = 2;
        const COUNTS_WORDS: usize = 2;
        let tags: Vec<u8> = columns
            .iter()
            .map(|c| match c.ty {
                ScalarType::U64 => COL_TAG_U64,
                ScalarType::I64 => COL_TAG_I64,
                ScalarType::F64 => COL_TAG_F64,
                ScalarType::Bool => COL_TAG_BOOL,
                ScalarType::Text => COL_TAG_TEXT,
                ScalarType::Bytes => COL_TAG_BYTES,
            })
            .collect();
        let mut places_out = vec![0u64; columns.len() * PLACE_STRIDE];
        let mut counts_out = [0u64; COUNTS_WORDS];
        crate::port::binding::vector_tile_shape(&tags, &mut places_out, &mut counts_out);
        let places = places_out
            .as_chunks::<PLACE_STRIDE>()
            .0
            .iter()
            .map(|p| {
                if p[0] == PLACE_HOT {
                    Place::Hot(p[1] as usize)
                } else {
                    Place::Cold(p[1] as usize)
                }
            })
            .collect();
        (places, counts_out[0] as usize, counts_out[1] as usize)
    }

    #[cfg(test)]
    fn shape_reference(columns: &[ColumnDef]) -> (Vec<Place>, usize, usize) {
        let (mut hot, mut cold) = (0, 0);
        let places = columns
            .iter()
            .map(|c| match c.ty {
                ScalarType::Text | ScalarType::Bytes => {
                    cold += 1;
                    Place::Cold(cold - 1)
                }
                _ => {
                    hot += 1;
                    Place::Hot(hot - 1)
                }
            })
            .collect();
        (places, hot, cold)
    }
    /// Empties the set for `columns`, keeping tiles of the same shape.
    pub fn reset(&mut self, columns: &[ColumnDef]) {
        let (places, _, _) = Self::shape(columns);
        if places != self.places {
            self.tiles.clear();
        }
        self.columns = columns.to_vec();
        self.places = places;
        self.used = 0;
        self.len = 0;
        self.arena.clear();
    }
    fn push<'c>(&mut self, cell: &dyn Fn(usize) -> Cell<'c>) -> Result<()> {
        const PUSH_SLOT_WORDS: usize = 4;
        let mut slot_out = [0u64; PUSH_SLOT_WORDS];
        crate::port::binding::vector_tile_push_slot(
            self.len as u64,
            self.used as u64,
            self.tiles.len() as u64,
            &mut slot_out,
        );
        let lane = slot_out[0] as usize;
        if slot_out[1] != 0 {
            let (_, hot, cold) = Self::shape(&self.columns);
            self.tiles.push(Tile::new(hot, cold, self.columns.len()));
        }
        if slot_out[2] != 0 {
            self.tiles[self.used].reset();
            self.used = slot_out[3] as usize;
        }
        let tile = &mut self.tiles[self.used - 1];
        for (c, place) in self.places.iter().enumerate() {
            match (place, cell(c)) {
                (Place::Hot(k), Cell::Null) => {
                    tile.nulls[c] = crate::port::binding::vector_tile_set_null(
                        tile.nulls[c] as u64,
                        lane as u64,
                    ) as u16;
                    tile.hot[*k][lane] = 0;
                }
                (Place::Cold(k), Cell::Null) => {
                    tile.nulls[c] = crate::port::binding::vector_tile_set_null(
                        tile.nulls[c] as u64,
                        lane as u64,
                    ) as u16;
                    tile.cold[*k][lane] = (0, 0);
                }
                (Place::Hot(k), Cell::Word(w)) => tile.hot[*k][lane] = w,
                (Place::Cold(k), Cell::Bytes(bytes)) => {
                    if !crate::port::binding::vector_tile_arena_alloc(self.arena.len() as u64) {
                        return Err(Error::new(ErrorKind::Limit, "tile arena limit"));
                    }
                    let off = self.arena.len() as u32;
                    self.arena.extend_from_slice(bytes);
                    tile.cold[*k][lane] = (off, bytes.len() as u32);
                }
                _ => return Err(Error::new(ErrorKind::Type, "tile column type")),
            }
        }
        tile.lanes = lane + 1;
        self.len += 1;
        Ok(())
    }
    /// Value of output column `c` in row `row`.
    pub fn value(&self, row: usize, c: usize) -> Option<Value> {
        const COORD_WORDS: usize = 2;
        const PLACE_HOT: u64 = 0;
        const PLACE_COLD: u64 = 1;
        const COL_TAG_U64: u64 = 0;
        const COL_TAG_I64: u64 = 1;
        const COL_TAG_F64: u64 = 2;
        const COL_TAG_BOOL: u64 = 3;
        const COL_TAG_TEXT: u64 = 4;
        const COL_TAG_BYTES: u64 = 5;
        const VAL_NULL: u64 = 0;
        const VAL_U64: u64 = 1;
        const VAL_I64: u64 = 2;
        const VAL_F64: u64 = 3;
        const VAL_BOOL: u64 = 4;
        const VAL_TEXT: u64 = 5;
        let mut coords = [0u64; COORD_WORDS];
        if crate::port::binding::vector_tile_cell_coords(
            row as u64,
            self.len as u64,
            c as u64,
            self.columns.len() as u64,
            &mut coords,
        ) == 0
        {
            return None;
        }
        let tile = &self.tiles[coords[0] as usize];
        let lane = coords[1] as usize;
        let (place_kind, place_idx) = match self.places[c] {
            Place::Hot(k) => (PLACE_HOT, k),
            Place::Cold(k) => (PLACE_COLD, k),
        };
        let col_tag = match self.columns[c].ty {
            ScalarType::U64 => COL_TAG_U64,
            ScalarType::I64 => COL_TAG_I64,
            ScalarType::F64 => COL_TAG_F64,
            ScalarType::Bool => COL_TAG_BOOL,
            ScalarType::Text => COL_TAG_TEXT,
            ScalarType::Bytes => COL_TAG_BYTES,
        };
        let kind = crate::port::binding::vector_tile_cell_kind(
            tile.nulls[c] as u64,
            lane as u64,
            place_kind,
            col_tag,
        );
        Some(match kind {
            VAL_NULL => Value::Null,
            VAL_U64 => Value::U64(tile.hot[place_idx][lane]),
            VAL_I64 => Value::I64(tile.hot[place_idx][lane] as i64),
            VAL_F64 => Value::F64(f64::from_bits(tile.hot[place_idx][lane])),
            VAL_BOOL => Value::Bool(tile.hot[place_idx][lane] == 1),
            val_kind => {
                let (off, len) = tile.cold[place_idx][lane];
                let bytes = &self.arena[off as usize..(off + len) as usize];
                if val_kind == VAL_TEXT {
                    Value::Text(String::from_utf8(bytes.to_vec()).expect("text stored as UTF-8"))
                } else {
                    Value::Bytes(bytes.to_vec())
                }
            }
        })
    }

    #[cfg(test)]
    fn value_reference(&self, row: usize, c: usize) -> Option<Value> {
        if row >= self.len || c >= self.columns.len() {
            return None;
        }
        let tile = &self.tiles[row / TILE_LANES];
        let lane = row % TILE_LANES;
        if tile.nulls[c] & (1 << lane) != 0 {
            return Some(Value::Null);
        }
        Some(match (self.places[c], self.columns[c].ty) {
            (Place::Hot(k), ScalarType::U64) => Value::U64(tile.hot[k][lane]),
            (Place::Hot(k), ScalarType::I64) => Value::I64(tile.hot[k][lane] as i64),
            (Place::Hot(k), ScalarType::F64) => Value::F64(f64::from_bits(tile.hot[k][lane])),
            (Place::Hot(k), ScalarType::Bool) => Value::Bool(tile.hot[k][lane] == 1),
            (Place::Cold(k), ty) => {
                let (off, len) = tile.cold[k][lane];
                let bytes = &self.arena[off as usize..(off + len) as usize];
                if ty == ScalarType::Text {
                    Value::Text(String::from_utf8(bytes.to_vec()).expect("text stored as UTF-8"))
                } else {
                    Value::Bytes(bytes.to_vec())
                }
            }
            _ => unreachable!("places follow column types"),
        })
    }
    pub fn row(&self, row: usize) -> Option<Vec<Value>> {
        (row < self.len).then(|| {
            (0..self.columns.len())
                .map(|c| self.value(row, c).expect("in range"))
                .collect()
        })
    }
    pub fn rows(&self) -> Vec<Vec<Value>> {
        (0..self.len)
            .map(|r| self.row(r).expect("in range"))
            .collect()
    }
}

impl PreparedQuery {
    /// Vectorized execution into reusable AoSoA tiles. Rows and order equal
    /// [`PreparedQuery::execute`]; returns the batch work counter. The
    /// executor (vesper/src/vector.ves) applies the output row and byte
    /// limits; on a failure the set holds the rows emitted before it.
    pub fn execute_tiled(
        &self,
        catalog: &HermeticCatalog,
        data: &DataSet,
        params: &BTreeMap<String, Value>,
        engine: &VectorEngine,
        out: &mut TileSet,
    ) -> Result<usize> {
        out.reset(&self.output);
        let run = port::vexecute(self, catalog, data, params, engine.batch, VMode::Rows);
        let (work, cells) = run.cells();
        let width = port::VALUE_WORDS * self.output.len();
        if width > 0 {
            for row in cells.chunks_exact(width) {
                out.push(&|c: usize| {
                    word_cell(
                        &row[port::VALUE_WORDS * c..][..port::VALUE_WORDS],
                        &run.text,
                    )
                })?;
            }
        }
        match run.err {
            Some(e) => Err(e),
            None => Ok(work),
        }
    }
}

#[cfg(test)]
mod tile_shape_differential {
    use super::*;

    fn col(name: &str, ty: ScalarType) -> ColumnDef {
        ColumnDef {
            name: name.to_string(),
            ty,
            nullable: true,
        }
    }

    #[test]
    fn vesper_tile_shape_matches_reference() {
        let cases = [
            vec![],
            vec![col("a", ScalarType::U64)],
            vec![col("t", ScalarType::Text), col("b", ScalarType::Bytes)],
            vec![
                col("a", ScalarType::U64),
                col("b", ScalarType::Text),
                col("c", ScalarType::I64),
                col("d", ScalarType::Bytes),
                col("e", ScalarType::F64),
                col("f", ScalarType::Bool),
            ],
        ];
        for cols in &cases {
            assert_eq!(TileSet::shape(cols), TileSet::shape_reference(cols));
        }
    }

    #[test]
    #[ignore]
    fn abba_tile_shape() {
        const WARMUP: usize = 200;
        const ITERS: usize = 20_000;
        const EPOCHS: usize = 7;
        let cols = vec![
            col("a", ScalarType::U64),
            col("b", ScalarType::Text),
            col("c", ScalarType::I64),
            col("d", ScalarType::Bytes),
            col("e", ScalarType::F64),
            col("f", ScalarType::Bool),
        ];
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(TileSet::shape(&cols));
        };
        let rust = || {
            let _ = std::hint::black_box(TileSet::shape_reference(&cols));
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "vector::TileSet::shape port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(test)]
mod tile_value_differential {
    use super::*;

    fn col(name: &str, ty: ScalarType) -> ColumnDef {
        ColumnDef {
            name: name.to_string(),
            ty,
            nullable: true,
        }
    }

    fn sample_set() -> TileSet {
        let cols = vec![
            col("u", ScalarType::U64),
            col("i", ScalarType::I64),
            col("f", ScalarType::F64),
            col("b", ScalarType::Bool),
            col("t", ScalarType::Text),
            col("x", ScalarType::Bytes),
        ];
        let mut set = TileSet::new();
        set.reset(&cols);
        for r in 0..20usize {
            let text = format!("row-{r}");
            let blob = vec![r as u8, (r * 3) as u8];
            set.push(&|c| match c {
                0 => {
                    if r % 5 == 0 {
                        Cell::Null
                    } else {
                        Cell::Word(r as u64 * 10)
                    }
                }
                1 => Cell::Word((-(r as i64)) as u64),
                2 => Cell::Word((r as f64 * 1.5).to_bits()),
                3 => Cell::Word(u64::from(r % 2 == 0)),
                4 => {
                    if r % 7 == 0 {
                        Cell::Null
                    } else {
                        Cell::Bytes(text.as_bytes())
                    }
                }
                _ => Cell::Bytes(&blob),
            })
            .expect("push succeeds");
        }
        set
    }

    #[test]
    fn vesper_tile_value_matches_reference() {
        let set = sample_set();
        for r in 0..=21 {
            for c in 0..=6 {
                assert_eq!(set.value(r, c), set.value_reference(r, c), "({r}, {c})");
            }
        }
    }

    #[test]
    #[ignore]
    fn abba_tile_value() {
        const WARMUP: usize = 200;
        const ITERS: usize = 5_000;
        const EPOCHS: usize = 7;
        let set = sample_set();
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            for r in 0..20 {
                for c in 0..6 {
                    let _ = std::hint::black_box(set.value(r, c));
                }
            }
        };
        let rust = || {
            for r in 0..20 {
                for c in 0..6 {
                    let _ = std::hint::black_box(set.value_reference(r, c));
                }
            }
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "vector::TileSet::value port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(test)]
mod tile_push_differential {
    fn push_slot_reference(len: usize, used: usize, tile_count: usize) -> [u64; 4] {
        let lane = len % super::TILE_LANES;
        let need_reset = u64::from(lane == 0);
        let need_alloc = u64::from(lane == 0 && used == tile_count);
        let new_used = if lane == 0 { used + 1 } else { used };
        [lane as u64, need_alloc, need_reset, new_used as u64]
    }

    #[test]
    fn vesper_tile_push_matches_reference() {
        for len in 0..=40 {
            for used in 0..=4 {
                for tile_count in used..=4 {
                    let mut v_out = [0u64; 4];
                    crate::port::binding::vector_tile_push_slot(
                        len as u64,
                        used as u64,
                        tile_count as u64,
                        &mut v_out,
                    );
                    assert_eq!(
                        v_out,
                        push_slot_reference(len, used, tile_count),
                        "({len}, {used}, {tile_count})"
                    );
                }
            }
        }
        for lane in 0..16 {
            for mask in [0u16, 0x00ff, 0xa5a5, 0xffff] {
                assert_eq!(
                    crate::port::binding::vector_tile_set_null(mask as u64, lane as u64),
                    (mask | (1u16 << lane)) as u64
                );
            }
        }
        for arena_len in [0u64, 1024, u32::MAX as u64, u32::MAX as u64 + 1] {
            assert_eq!(
                crate::port::binding::vector_tile_arena_alloc(arena_len),
                u32::try_from(arena_len).is_ok()
            );
        }
    }

    #[test]
    #[ignore]
    fn abba_tile_push() {
        const WARMUP: usize = 200;
        const ITERS: usize = 20_000;
        const EPOCHS: usize = 7;
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let mut out = [0u64; 4];
            crate::port::binding::vector_tile_push_slot(16, 1, 1, &mut out);
            let _ = std::hint::black_box(out);
            let _ = std::hint::black_box(crate::port::binding::vector_tile_set_null(3, 4));
            let _ = std::hint::black_box(crate::port::binding::vector_tile_arena_alloc(1024));
        };
        let rust = || {
            let out = push_slot_reference(16, 1, 1);
            let _ = std::hint::black_box(out);
            let _ = std::hint::black_box(3u16 | (1u16 << 4));
            let _ = std::hint::black_box(u32::try_from(1024u64).is_ok());
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "vector::TileSet::push port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}

#[cfg(test)]
mod tile_hot_word_differential {
    use super::*;

    fn col(name: &str, ty: ScalarType) -> ColumnDef {
        ColumnDef {
            name: name.to_string(),
            ty,
            nullable: true,
        }
    }

    fn cell_eq(a: Cell<'_>, b: Cell<'_>) -> bool {
        match (a, b) {
            (Cell::Null, Cell::Null) => true,
            (Cell::Word(x), Cell::Word(y)) => x == y,
            (Cell::Bytes(x), Cell::Bytes(y)) => x == y,
            _ => false,
        }
    }

    #[test]
    fn vesper_tile_hot_word_matches_reference() {
        let mut set = TileSet::new();
        set.reset(&[
            col("u", ScalarType::U64),
            col("t", ScalarType::Text),
            col("i", ScalarType::I64),
        ]);
        for c in 0..=4 {
            assert_eq!(set.hot_index(c), set.hot_index_reference(c), "col {c}");
        }

        const VAL_U64: u64 = 1;
        let text = b"abcdef";
        let words = [
            vec![],
            vec![port::VAL_NULL, 1, 2],
            vec![VAL_U64, 42, 0],
            vec![port::VAL_TEXT, 1, 3],
            vec![port::VAL_BYTES, 4, 2],
            vec![port::VAL_TEXT, 10, 2],
            vec![port::VAL_BYTES, 4, 10],
        ];
        for w in &words {
            assert!(cell_eq(word_cell(w, text), word_cell_reference(w, text)));
        }
    }

    #[test]
    #[ignore]
    fn abba_tile_hot_word() {
        const WARMUP: usize = 200;
        const ITERS: usize = 10_000;
        const EPOCHS: usize = 7;
        let mut set = TileSet::new();
        set.reset(&[col("u", ScalarType::U64), col("t", ScalarType::Text)]);
        let text = b"abcdef";
        let w = [port::VAL_TEXT, 1, 3];
        let time = |f: &dyn Fn()| -> f64 {
            for _ in 0..WARMUP {
                f();
            }
            let t = std::time::Instant::now();
            for _ in 0..ITERS {
                f();
            }
            t.elapsed().as_secs_f64()
        };
        let port = || {
            let _ = std::hint::black_box(set.hot_index(0));
            let _ = std::hint::black_box(match word_cell(&w, text) {
                Cell::Bytes(b) => b.len(),
                Cell::Word(x) => x as usize,
                Cell::Null => 0,
            });
        };
        let rust = || {
            let _ = std::hint::black_box(set.hot_index_reference(0));
            let _ = std::hint::black_box(match word_cell_reference(&w, text) {
                Cell::Bytes(b) => b.len(),
                Cell::Word(x) => x as usize,
                Cell::Null => 0,
            });
        };
        let mut ratios = Vec::new();
        for _ in 0..EPOCHS {
            let (a1, b1, b2, a2) = (time(&port), time(&rust), time(&rust), time(&port));
            ratios.push((a1 + a2) / (b1 + b2));
        }
        ratios.sort_by(|a, b| a.partial_cmp(b).unwrap());
        println!(
            "vector::TileSet::hot_word port/rust median {:.3}x [{:.3}, {:.3}]",
            ratios[EPOCHS / 2],
            ratios[0],
            ratios[EPOCHS - 1]
        );
    }
}
