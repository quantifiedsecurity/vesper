//! `Tiled<T, N>`: AoSoA storage for `tiled(N) struct` records (§15.5).
//!
//! A record type implements [`TiledRecord`], splitting itself into a tuple of
//! hot columns and one cold value. Hot columns are stored tile by tile: each
//! tile holds `N` lanes (8, 16, 32 or 64) of every hot column, and every column
//! array is a separate [`Col`] aligned to 64 bytes, so a column scan reads only
//! that column's cache lines. Cold values live in a separate side array that
//! hot scans never touch.
//!
//! This is safe Rust over host-heap `Vec` storage (fallible `try_reserve`,
//! bounded by [`TiledConfig::max_len`]); the region-backed two-column variant
//! is [`crate::RegionTiled2`]. Source `tiled(N) struct` syntax, schema
//! derivation and VVec SIMD loads are compiler work and are not provided here.
//! Hot column types must be `Copy + Default`: unused lanes of the last tile
//! hold `Default` values and are never exposed.
//!
//! ```
//! use vesper_alloc::{Col, Tiled, TiledRecord};
//!
//! #[derive(Clone, Copy, Debug, PartialEq)]
//! struct LogOffsetEntry { base_offset: u64, batch_crc: u32, byte_len: u32, producer_id: u64 }
//!
//! impl TiledRecord for LogOffsetEntry {
//!     type Hot = (u64, u32, u32);
//!     type Cold = u64;
//!     fn split(self) -> ((u64, u32, u32), u64) {
//!         ((self.base_offset, self.batch_crc, self.byte_len), self.producer_id)
//!     }
//!     fn join((base_offset, batch_crc, byte_len): (u64, u32, u32), producer_id: u64) -> Self {
//!         Self { base_offset, batch_crc, byte_len, producer_id }
//!     }
//! }
//!
//! let mut index = Tiled::<LogOffsetEntry, 16>::new();
//! for i in 0..40u32 {
//!     let e = LogOffsetEntry { base_offset: i as u64 * 100, batch_crc: i % 3, byte_len: 7, producer_id: 9 };
//!     index.push(e).unwrap();
//! }
//! // Scan only the CRC column, tile by tile (16 + 16 + 8 lanes).
//! let hits: usize = index.column(|t| &t.1).map(|lanes| lanes.iter().filter(|c| **c == 0).count()).sum();
//! assert_eq!(hits, 14);
//! assert_eq!(index.tile_count(), 3);
//! ```
//!
//! Tile widths other than 8, 16, 32 and 64 are rejected at compile time:
//!
//! ```compile_fail
//! use vesper_alloc::{Tiled, TiledRecord};
//! #[derive(Clone, Copy)]
//! struct R(u32);
//! impl TiledRecord for R {
//!     type Hot = (u32,);
//!     type Cold = ();
//!     fn split(self) -> ((u32,), ()) { ((self.0,), ()) }
//!     fn join(h: (u32,), (): ()) -> Self { R(h.0) }
//! }
//! let _ = Tiled::<R, 12>::new();
//! ```
//!
//! A tile cannot hand out the same column mutably twice:
//!
//! ```compile_fail
//! use vesper_alloc::{Tiled, TiledRecord};
//! #[derive(Clone, Copy)]
//! struct R(u32, u32);
//! impl TiledRecord for R {
//!     type Hot = (u32, u32);
//!     type Cold = ();
//!     fn split(self) -> ((u32, u32), ()) { ((self.0, self.1), ()) }
//!     fn join(h: (u32, u32), (): ()) -> Self { R(h.0, h.1) }
//! }
//! let mut t = Tiled::<R, 8>::new();
//! t.push(R(1, 2)).unwrap();
//! let tile = t.tile_mut(0).unwrap();
//! let _ = tile.cols2_mut(|x| (&mut x.0, &mut x.0));
//! ```
#![forbid(unsafe_code)]

use std::fmt;

/// One column of one tile: `N` lanes, starting on a 64-byte boundary.
#[derive(Clone, Copy, PartialEq, Eq)]
#[repr(C, align(64))]
pub struct Col<A, const N: usize>([A; N]);

impl<A: fmt::Debug, const N: usize> fmt::Debug for Col<A, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.0.iter()).finish()
    }
}

impl<A: Copy + Default, const N: usize> Col<A, N> {
    fn empty() -> Self {
        Col([A::default(); N])
    }
    /// Address of lane 0 (for layout checks).
    pub fn addr(&self) -> usize {
        self.0.as_ptr() as usize
    }
}

/// A tuple of hot column types (arity 1 to 6).
pub trait HotColumns: Copy + 'static {
    /// The tile: one [`Col`] per column, in tuple order.
    type Tile<const N: usize>: Copy + 'static;
    fn empty_tile<const N: usize>() -> Self::Tile<N>;
    fn read<const N: usize>(tile: &Self::Tile<N>, lane: usize) -> Self;
    fn write<const N: usize>(self, tile: &mut Self::Tile<N>, lane: usize);
}

macro_rules! hot_columns {
    ($($t:ident $i:tt),+) => {
        impl<$($t: Copy + Default + 'static),+> HotColumns for ($($t,)+) {
            type Tile<const N: usize> = ($(Col<$t, N>,)+);
            fn empty_tile<const N: usize>() -> Self::Tile<N> {
                ($(Col::<$t, N>::empty(),)+)
            }
            fn read<const N: usize>(tile: &Self::Tile<N>, lane: usize) -> Self {
                ($(tile.$i.0[lane],)+)
            }
            fn write<const N: usize>(self, tile: &mut Self::Tile<N>, lane: usize) {
                $(tile.$i.0[lane] = self.$i;)+
            }
        }
    };
}
hot_columns!(A 0);
hot_columns!(A 0, B 1);
hot_columns!(A 0, B 1, C 2);
hot_columns!(A 0, B 1, C 2, D 3);
hot_columns!(A 0, B 1, C 2, D 3, E 4);
hot_columns!(A 0, B 1, C 2, D 3, E 4, F 5);

/// A record stored in [`Tiled`]: a hot tuple plus a cold remainder (`()` when
/// every field is hot). `join(split(x)) == x` must hold.
pub trait TiledRecord: Copy + 'static {
    type Hot: HotColumns;
    type Cold: Copy + 'static;
    fn split(self) -> (Self::Hot, Self::Cold);
    fn join(hot: Self::Hot, cold: Self::Cold) -> Self;
}

/// Bounds of a [`Tiled`] sequence.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TiledConfig {
    pub max_len: usize,
}

impl Default for TiledConfig {
    fn default() -> Self {
        Self { max_len: 1 << 28 }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TiledSeqError {
    /// More than `max_len` records.
    LengthLimit {
        limit: usize,
    },
    SizeOverflow,
    OutOfMemory,
    OutOfBounds {
        index: usize,
        len: usize,
    },
}

impl fmt::Display for TiledSeqError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{self:?}")
    }
}
impl std::error::Error for TiledSeqError {}

/// Failed push; the record is returned.
#[derive(Debug, PartialEq, Eq)]
pub struct TiledPushError<T> {
    pub value: T,
    pub error: TiledSeqError,
}

/// Read view of one tile: only its initialized lanes are exposed.
pub struct TileRef<'a, H: HotColumns, const N: usize> {
    tile: &'a H::Tile<N>,
    len: usize,
}

impl<'a, H: HotColumns, const N: usize> TileRef<'a, H, N> {
    /// Initialized lanes in this tile (`N` except possibly in the last tile).
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// The whole tile, including unused `Default` lanes (for layout checks).
    pub fn raw(&self) -> &'a H::Tile<N> {
        self.tile
    }
    /// Projects one column: `tile.col(|t| &t.1)`.
    pub fn col<C: 'static>(
        &self,
        project: impl FnOnce(&'a H::Tile<N>) -> &'a Col<C, N>,
    ) -> &'a [C] {
        &project(self.tile).0[..self.len]
    }
}

/// Mutable view of one tile.
pub struct TileMut<'a, H: HotColumns, const N: usize> {
    tile: &'a mut H::Tile<N>,
    len: usize,
}

impl<'a, H: HotColumns, const N: usize> TileMut<'a, H, N> {
    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    /// One mutable column: `tile.col_mut(|t| &mut t.0)`.
    pub fn col_mut<C: 'static>(
        self,
        project: impl FnOnce(&'a mut H::Tile<N>) -> &'a mut Col<C, N>,
    ) -> &'a mut [C] {
        &mut project(self.tile).0[..self.len]
    }
    /// Two disjoint mutable columns: `tile.cols2_mut(|t| (&mut t.0, &mut t.2))`.
    /// Rust's borrow checker rejects a projection that names one column twice.
    pub fn cols2_mut<C: 'static, D: 'static>(
        self,
        project: impl FnOnce(&'a mut H::Tile<N>) -> (&'a mut Col<C, N>, &'a mut Col<D, N>),
    ) -> (&'a mut [C], &'a mut [D]) {
        let (c, d) = project(self.tile);
        (&mut c.0[..self.len], &mut d.0[..self.len])
    }
}

/// AoSoA sequence of `T` records, `N` per tile (`TiledSeq[T]` in the design).
pub struct Tiled<T: TiledRecord, const N: usize> {
    tiles: Vec<<T::Hot as HotColumns>::Tile<N>>,
    cold: Vec<T::Cold>,
    len: usize,
    config: TiledConfig,
}

impl<T: TiledRecord + fmt::Debug, const N: usize> fmt::Debug for Tiled<T, N> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_list().entries(self.iter()).finish()
    }
}

impl<T: TiledRecord, const N: usize> Default for Tiled<T, N> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T: TiledRecord, const N: usize> Clone for Tiled<T, N> {
    fn clone(&self) -> Self {
        Self {
            tiles: self.tiles.clone(),
            cold: self.cold.clone(),
            len: self.len,
            config: self.config,
        }
    }
}

impl<T: TiledRecord, const N: usize> Tiled<T, N> {
    const WIDTH_OK: () = assert!(
        N == 8 || N == 16 || N == 32 || N == 64,
        "tiled(N) requires N = 8, 16, 32 or 64"
    );

    pub fn new() -> Self {
        Self::with_config(TiledConfig::default())
    }

    pub fn with_config(config: TiledConfig) -> Self {
        let () = Self::WIDTH_OK;
        Self {
            tiles: Vec::new(),
            cold: Vec::new(),
            len: 0,
            config,
        }
    }

    pub fn with_capacity(capacity: usize) -> Result<Self, TiledSeqError> {
        let mut s = Self::new();
        s.reserve(capacity)?;
        Ok(s)
    }

    pub fn len(&self) -> usize {
        self.len
    }
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
    pub fn tile_count(&self) -> usize {
        self.tiles.len()
    }
    /// Records that fit without allocating.
    pub fn capacity(&self) -> usize {
        crate::port_binding::tiled_seq_capacity(
            self.tiles.capacity() as u64,
            self.cold.capacity() as u64,
            N as u64,
        ) as usize
    }

    /// Ensures `additional` more pushes do not allocate.
    pub fn reserve(&mut self, additional: usize) -> Result<(), TiledSeqError> {
        const TILED_RESERVE_OK: u32 = 0;
        const TILED_RESERVE_OVERFLOW: u32 = 1;
        let plan = crate::port_binding::tiled_seq_plan_reserve(
            self.len as u64,
            additional as u64,
            self.config.max_len as u64,
            self.tiles.len() as u64,
            N as u64,
        );
        match plan.status {
            TILED_RESERVE_OK => {}
            TILED_RESERVE_OVERFLOW => return Err(TiledSeqError::SizeOverflow),
            _ => {
                return Err(TiledSeqError::LengthLimit {
                    limit: self.config.max_len,
                });
            }
        }
        self.tiles
            .try_reserve(plan.tiles_to_add as usize)
            .map_err(|_| TiledSeqError::OutOfMemory)?;
        self.cold
            .try_reserve(plan.cold_to_add as usize)
            .map_err(|_| TiledSeqError::OutOfMemory)?;
        Ok(())
    }

    pub fn push(&mut self, value: T) -> Result<(), TiledPushError<T>> {
        if let Err(error) = self.reserve(1) {
            return Err(TiledPushError { value, error });
        }
        let (hot, cold) = value.split();
        let lane = self.len % N;
        if lane == 0 {
            self.tiles.push(T::Hot::empty_tile());
        }
        let tile = self.tiles.last_mut().expect("tile for lane");
        hot.write(tile, lane);
        self.cold.push(cold);
        self.len += 1;
        Ok(())
    }

    pub fn pop(&mut self) -> Option<T> {
        let plan = crate::port_binding::tiled_pop_plan(self.len as u64, N as u64);
        if !plan.ok {
            return None;
        }
        let last = plan.last as usize;
        let value = self.get(last)?;
        self.len = last;
        self.cold.pop();
        if plan.pop_tile {
            self.tiles.pop();
        } else {
            // Restore the vacated lane to its default.
            let tile = self.tiles.last_mut().expect("tile");
            T::Hot::read(&T::Hot::empty_tile::<N>(), 0).write(tile, plan.lane as usize);
        }
        Some(value)
    }

    pub fn truncate(&mut self, len: usize) {
        while self.len > len {
            self.pop();
        }
    }

    pub fn clear(&mut self) {
        self.tiles.clear();
        self.cold.clear();
        self.len = 0;
    }

    pub fn get(&self, index: usize) -> Option<T> {
        let slot = crate::port_binding::tiled_row_slot(index as u64, self.len as u64, N as u64)?;
        let hot = T::Hot::read(&self.tiles[slot.tile as usize], slot.lane as usize);
        Some(T::join(hot, self.cold[index]))
    }

    pub fn hot(&self, index: usize) -> Option<T::Hot> {
        let slot = crate::port_binding::tiled_row_slot(index as u64, self.len as u64, N as u64)?;
        Some(T::Hot::read(
            &self.tiles[slot.tile as usize],
            slot.lane as usize,
        ))
    }

    pub fn cold(&self, index: usize) -> Option<&T::Cold> {
        self.cold.get(index)
    }

    pub fn cold_mut(&mut self, index: usize) -> Option<&mut T::Cold> {
        self.cold.get_mut(index)
    }

    /// The cold side array (one entry per record).
    pub fn cold_slice(&self) -> &[T::Cold] {
        &self.cold
    }

    pub fn set(&mut self, index: usize, value: T) -> Result<(), TiledSeqError> {
        let Some(slot) =
            crate::port_binding::tiled_row_slot(index as u64, self.len as u64, N as u64)
        else {
            return Err(TiledSeqError::OutOfBounds {
                index,
                len: self.len,
            });
        };
        let (hot, cold) = value.split();
        hot.write(&mut self.tiles[slot.tile as usize], slot.lane as usize);
        self.cold[index] = cold;
        Ok(())
    }

    fn tile_len(&self, t: usize) -> usize {
        crate::port_binding::tiled_tile_len(
            self.len as u64,
            t as u64,
            self.tiles.len() as u64,
            N as u64,
        )
        .expect("validated tile index") as usize
    }

    pub fn tile(&self, t: usize) -> Option<TileRef<'_, T::Hot, N>> {
        let len = (t < self.tiles.len()).then(|| self.tile_len(t))?;
        Some(TileRef {
            tile: &self.tiles[t],
            len,
        })
    }

    pub fn tile_mut(&mut self, t: usize) -> Option<TileMut<'_, T::Hot, N>> {
        let len = (t < self.tiles.len()).then(|| self.tile_len(t))?;
        Some(TileMut {
            tile: &mut self.tiles[t],
            len,
        })
    }

    pub fn tiles(&self) -> impl ExactSizeIterator<Item = TileRef<'_, T::Hot, N>> + '_ {
        let len = self.len;
        let tile_count = self.tiles.len();
        self.tiles.iter().enumerate().map(move |(t, tile)| TileRef {
            tile,
            len: crate::port_binding::tiled_tile_len(
                len as u64,
                t as u64,
                tile_count as u64,
                N as u64,
            )
            .expect("validated tile index") as usize,
        })
    }

    pub fn tiles_mut(&mut self) -> impl ExactSizeIterator<Item = TileMut<'_, T::Hot, N>> + '_ {
        let len = self.len;
        let tile_count = self.tiles.len();
        self.tiles
            .iter_mut()
            .enumerate()
            .map(move |(t, tile)| TileMut {
                tile,
                len: crate::port_binding::tiled_tile_len(
                    len as u64,
                    t as u64,
                    tile_count as u64,
                    N as u64,
                )
                .expect("validated tile index") as usize,
            })
    }

    /// Initialized lanes of one column, one slice per tile.
    pub fn column<'a, C: 'static>(
        &'a self,
        project: impl Fn(&'a <T::Hot as HotColumns>::Tile<N>) -> &'a Col<C, N> + 'a,
    ) -> impl Iterator<Item = &'a [C]> + 'a {
        let len = self.len;
        let tile_count = self.tiles.len();
        self.tiles.iter().enumerate().map(move |(t, tile)| {
            let n = crate::port_binding::tiled_tile_len(
                len as u64,
                t as u64,
                tile_count as u64,
                N as u64,
            )
            .expect("validated tile index") as usize;
            &project(tile).0[..n]
        })
    }

    pub fn iter(&self) -> impl ExactSizeIterator<Item = T> + '_ {
        (0..self.len).map(|i| self.get(i).expect("in range"))
    }
}

#[cfg(test)]
mod tests {
    const TILED_RESERVE_OK: u32 = 0;
    const TILED_RESERVE_OVERFLOW: u32 = 1;
    const TILED_RESERVE_LENGTH_LIMIT: u32 = 2;

    fn reserve_reference(
        len: usize,
        additional: usize,
        max_len: usize,
        cur_tiles: usize,
        width: usize,
    ) -> (u32, usize, usize) {
        let Some(want) = len.checked_add(additional) else {
            return (TILED_RESERVE_OVERFLOW, 0, 0);
        };
        if want > max_len {
            return (TILED_RESERVE_LENGTH_LIMIT, 0, 0);
        }
        let tiles = want.div_ceil(width);
        (
            TILED_RESERVE_OK,
            tiles.saturating_sub(cur_tiles),
            want - len,
        )
    }

    fn tile_len_reference(len: usize, t: usize, tile_count: usize, width: usize) -> Option<usize> {
        (t < tile_count).then(|| (len.saturating_sub(t * width)).min(width))
    }

    #[test]
    fn vesper_tiled_seq_helpers_match_reference() {
        for width in [8usize, 16, 32, 64] {
            for len in [0usize, 1, width - 1, width, width + 1, width * 3] {
                for additional in [0usize, 1, width, usize::MAX] {
                    for max_len in [0usize, width, width * 4, usize::MAX] {
                        for cur_tiles in [0usize, 1, 2, 4] {
                            let got = crate::port_binding::tiled_seq_plan_reserve(
                                len as u64,
                                additional as u64,
                                max_len as u64,
                                cur_tiles as u64,
                                width as u64,
                            );
                            let expected =
                                reserve_reference(len, additional, max_len, cur_tiles, width);
                            assert_eq!(
                                (
                                    got.status,
                                    got.tiles_to_add as usize,
                                    got.cold_to_add as usize
                                ),
                                expected,
                                "w={width} len={len} add={additional} max={max_len} cur={cur_tiles}"
                            );
                        }
                    }
                }
                let tile_count = len.div_ceil(width);
                for t in 0..=tile_count + 1 {
                    let got = crate::port_binding::tiled_tile_len(
                        len as u64,
                        t as u64,
                        tile_count as u64,
                        width as u64,
                    )
                    .map(|v| v as usize);
                    assert_eq!(
                        got,
                        tile_len_reference(len, t, tile_count, width),
                        "w={width} len={len} t={t} tc={tile_count}"
                    );
                }
                for index in [
                    0usize,
                    1,
                    width - 1,
                    width,
                    len.saturating_sub(1),
                    len,
                    usize::MAX,
                ] {
                    let got =
                        crate::port_binding::tiled_row_slot(index as u64, len as u64, width as u64)
                            .map(|s| (s.tile as usize, s.lane as usize));
                    let expected = (index < len).then_some((index / width, index % width));
                    assert_eq!(got, expected, "row_slot w={width} len={len} idx={index}");
                }
                let pop = crate::port_binding::tiled_pop_plan(len as u64, width as u64);
                let pop_got = pop.ok.then_some((
                    pop.last as usize,
                    pop.tile as usize,
                    pop.lane as usize,
                    pop.pop_tile,
                ));
                let pop_expected = len
                    .checked_sub(1)
                    .map(|last| (last, last / width, last % width, last % width == 0));
                assert_eq!(pop_got, pop_expected, "pop w={width} len={len}");
            }
            for tiles_cap in [0u64, 1, 4, u64::MAX / 2, u64::MAX] {
                for cold_cap in [0u64, 1, 16, u64::MAX] {
                    let got =
                        crate::port_binding::tiled_seq_capacity(tiles_cap, cold_cap, width as u64);
                    let expected = tiles_cap.saturating_mul(width as u64).min(cold_cap);
                    assert_eq!(
                        got, expected,
                        "cap w={width} tiles_cap={tiles_cap} cold_cap={cold_cap}"
                    );
                }
            }
        }
    }
}
