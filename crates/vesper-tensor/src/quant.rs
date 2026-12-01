//! Weight matrices in every supported format, Q8_0 and Q4_0 block
//! quantization, binary16/BF16 encoding and dequantizing matrix-vector and
//! batched matrix kernels. Q4_K, MXFP4 and FP8 live in [`crate::formats`].
//!
//! Both block formats cover 32 consecutive row elements and start with a
//! little-endian binary16 scale `d`:
//!
//! * Q8_0 is 34 bytes: `d` then 32 two's-complement `i8` values; element
//!   `i` is `d * q[i]`.
//! * Q4_0 is 18 bytes: `d` then 16 packed bytes; byte `j` holds element `j` in
//!   its low nibble and element `j + 16` in its high nibble, each biased by 8;
//!   element `i` is `d * (nibble[i] - 8)`.
//!
//! These are the GGML `Q8_0`/`Q4_0` layouts. The quantizers follow GGML's
//! reference (scalar) rounding rules. Blocks are parsed from bytes with no
//! unsafe casts and no padding assumptions.
use crate::formats::{self, Fp8, MXFP4_BYTES, Q4_K_BYTES, QK_K};
use crate::mmap::WeightBytes;
use crate::simd::{self, DotAcc, Kernel};
use crate::Error;

pub const BLOCK: usize = 32;
pub const Q8_0_BYTES: usize = 34;
pub const Q4_0_BYTES: usize = 18;

pub fn encode_fp16(value: f32) -> u16 {
    crate::port::must(crate::port::binding::encode_fp16(value.to_bits()))
}

pub fn encode_bf16(value: f32) -> u16 {
    crate::port::must(crate::port::binding::encode_bf16(value.to_bits()))
}
pub fn decode_bf16(bits: u16) -> f32 {
    f32::from_bits(crate::port::binding::decode_bf16(bits))
}

/// Encoding of a weight matrix's elements.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum WeightFormat {
    F32,
    /// IEEE binary16 elements.
    F16,
    /// BF16 elements.
    Bf16,
    Q8_0,
    Q4_0,
    /// GGML Q4_K 256-element super-blocks (see [`crate::formats`]).
    Q4K,
    /// OCP MXFP4 in GGML's 32-element block (see [`crate::formats`]).
    Mxfp4,
    /// OCP FP8 E4M3FN elements times a per-matrix FP32 scale.
    F8E4M3,
    /// OCP FP8 E5M2 elements times a per-matrix FP32 scale.
    F8E5M2,
}
impl WeightFormat {
    /// Elements per block (1 for element formats).
    pub const fn block_elements(self) -> usize {
        match self {
            Self::F32 | Self::F16 | Self::Bf16 | Self::F8E4M3 | Self::F8E5M2 => 1,
            Self::Q8_0 | Self::Q4_0 | Self::Mxfp4 => BLOCK,
            Self::Q4K => QK_K,
        }
    }
    /// Bytes per block.
    pub const fn block_bytes(self) -> usize {
        match self {
            Self::F32 => size_of::<f32>(),
            Self::F16 | Self::Bf16 => size_of::<u16>(),
            Self::F8E4M3 | Self::F8E5M2 => size_of::<u8>(),
            Self::Q8_0 => Q8_0_BYTES,
            Self::Q4_0 => Q4_0_BYTES,
            Self::Q4K => Q4_K_BYTES,
            Self::Mxfp4 => MXFP4_BYTES,
        }
    }
    /// Payload bytes of one `cols`-element row; `cols` must be a whole number
    /// of blocks.
    pub fn row_bytes(self, cols: usize) -> Result<usize, Error> {
        if cols == 0 || !cols.is_multiple_of(self.block_elements()) {
            return Err(Error::QuantBlockAlignment {
                cols,
                block: self.block_elements(),
            });
        }
        (cols / self.block_elements())
            .checked_mul(self.block_bytes())
            .ok_or(Error::Overflow)
    }
    fn fp8(self) -> Option<Fp8> {
        match self {
            Self::F8E4M3 => Some(Fp8::E4M3),
            Self::F8E5M2 => Some(Fp8::E5M2),
            _ => None,
        }
    }
}

/// The port's `WeightFormat` codes (`FORMAT_*` in `vesper/src/rows.ves`).
mod format_code {
    pub const F32: u8 = 0;
    pub const F16: u8 = 1;
    pub const BF16: u8 = 2;
    pub const Q8_0: u8 = 3;
    pub const Q4_0: u8 = 4;
    pub const Q4_K: u8 = 5;
    pub const MXFP4: u8 = 6;
    pub const F8E4M3: u8 = 7;
    pub const F8E5M2: u8 = 8;
}

/// The port's code for a format (`decode_piece` in `vesper/src/rows.ves`).
fn port_format(format: WeightFormat) -> u8 {
    match format {
        WeightFormat::F32 => format_code::F32,
        WeightFormat::F16 => format_code::F16,
        WeightFormat::Bf16 => format_code::BF16,
        WeightFormat::Q8_0 => format_code::Q8_0,
        WeightFormat::Q4_0 => format_code::Q4_0,
        WeightFormat::Q4K => format_code::Q4_K,
        WeightFormat::Mxfp4 => format_code::MXFP4,
        WeightFormat::F8E4M3 => format_code::F8E4M3,
        WeightFormat::F8E5M2 => format_code::F8E5M2,
    }
}

/// Elements decoded per chunk for element formats: a multiple of eight, so
/// chunked SIMD accumulation matches whole-row accumulation exactly.
const ELEMENT_CHUNK: usize = 256;

#[derive(Clone, Debug)]
enum Storage {
    F32(Vec<f32>),
    Bytes(WeightBytes),
}

/// A row-major `[rows, cols]` weight matrix in one of the [`WeightFormat`]s.
/// Byte-backed matrices may borrow a memory-mapped file (see
/// [`crate::mmap`]); every element is decoded from bytes, never cast.
#[derive(Clone, Debug)]
pub struct Matrix {
    rows: usize,
    cols: usize,
    format: WeightFormat,
    scale: f32,
    storage: Storage,
}

impl PartialEq for Matrix {
    fn eq(&self, other: &Self) -> bool {
        if (self.rows, self.cols, self.format, self.scale.to_bits())
            != (other.rows, other.cols, other.format, other.scale.to_bits())
        {
            return false;
        }
        match (&self.storage, &other.storage) {
            (Storage::F32(a), Storage::F32(b)) => a
                .iter()
                .map(|v| v.to_bits())
                .eq(b.iter().map(|v| v.to_bits())),
            (Storage::Bytes(a), Storage::Bytes(b)) => a.as_slice() == b.as_slice(),
            (Storage::F32(a), Storage::Bytes(b)) | (Storage::Bytes(b), Storage::F32(a)) => a
                .iter()
                .flat_map(|v| v.to_le_bytes())
                .eq(b.as_slice().iter().copied()),
        }
    }
}

impl Matrix {
    pub fn f32(rows: usize, cols: usize, data: Vec<f32>) -> Result<Self, Error> {
        if rows == 0 || cols == 0 || rows.checked_mul(cols) != Some(data.len()) {
            return Err(Error::Shape("f32 matrix length"));
        }
        if data.iter().any(|v| !v.is_finite()) {
            return Err(Error::NonFinite);
        }
        Ok(Self {
            rows,
            cols,
            format: WeightFormat::F32,
            scale: 1.0,
            storage: Storage::F32(data),
        })
    }
    /// An owned byte-backed matrix with scale 1 (see [`Matrix::from_bytes`]).
    pub fn quantized(
        format: WeightFormat,
        rows: usize,
        cols: usize,
        bytes: Vec<u8>,
    ) -> Result<Self, Error> {
        Self::from_bytes(format, rows, cols, WeightBytes::Owned(bytes), 1.0)
    }
    /// A byte-backed matrix. Checks the exact byte length (`cols` must be a
    /// whole number of blocks) and that every block scale or element is
    /// finite. `scale` multiplies every element; it must be 1 except for the
    /// FP8 formats, where it must be finite and positive.
    pub fn from_bytes(
        format: WeightFormat,
        rows: usize,
        cols: usize,
        bytes: WeightBytes,
        scale: f32,
    ) -> Result<Self, Error> {
        if rows == 0 || cols == 0 {
            return Err(Error::Shape("matrix dimensions must be positive"));
        }
        let expected = rows
            .checked_mul(format.row_bytes(cols)?)
            .ok_or(Error::Overflow)?;
        let raw = bytes.as_slice();
        if raw.len() != expected {
            return Err(Error::Shape("matrix byte length"));
        }
        match format.fp8() {
            Some(_) if !(scale.is_finite() && scale > 0.0) => return Err(Error::NonFinite),
            None if scale != 1.0 => return Err(Error::Shape("only FP8 matrices carry a scale")),
            _ => {}
        }
        let finite = crate::port::must(crate::port::binding::finite_payload(
            port_format(format),
            raw,
        ));
        if !finite {
            return Err(Error::NonFinite);
        }
        Ok(Self {
            rows,
            cols,
            format,
            scale,
            storage: Storage::Bytes(bytes),
        })
    }
    pub fn rows(&self) -> usize {
        self.rows
    }
    pub fn cols(&self) -> usize {
        self.cols
    }
    pub fn format(&self) -> WeightFormat {
        self.format
    }
    /// Per-matrix multiplier (1 except for FP8).
    pub fn scale(&self) -> f32 {
        self.scale
    }
    /// Payload bytes of the weights (excluding container overhead).
    pub fn payload_bytes(&self) -> usize {
        match &self.storage {
            Storage::F32(data) => data.len() * size_of::<f32>(),
            Storage::Bytes(bytes) => bytes.len(),
        }
    }
    /// Whether the payload is borrowed from an operating-system file mapping.
    pub fn is_file_mapped(&self) -> bool {
        matches!(&self.storage, Storage::Bytes(b) if b.is_file_mapped())
    }
    /// The row-major values of an owned FP32 matrix (`None` for byte-backed
    /// formats).
    pub fn as_f32(&self) -> Option<&[f32]> {
        match &self.storage {
            Storage::F32(data) => Some(data),
            Storage::Bytes(_) => None,
        }
    }
    /// The raw payload bytes of a byte-backed matrix (`None` for owned FP32).
    pub fn raw_bytes(&self) -> Option<&[u8]> {
        match &self.storage {
            Storage::F32(_) => None,
            Storage::Bytes(b) => Some(b.as_slice()),
        }
    }
    /// Quantizes an FP32 matrix (owned or byte-backed) to `format`. Rows must
    /// be whole blocks of the target format; callers choose whether to keep
    /// other matrices in FP32 instead.
    pub fn quantize(&self, format: WeightFormat) -> Result<Self, Error> {
        if self.format != WeightFormat::F32 {
            return Err(Error::Shape("only FP32 matrices can be quantized"));
        }
        let owned;
        let data: &[f32] = match &self.storage {
            Storage::F32(data) => data,
            Storage::Bytes(_) => {
                owned = self.to_f32()?;
                &owned
            }
        };
        let (rows, cols) = (self.rows, self.cols);
        match format {
            WeightFormat::F32 => Self::f32(rows, cols, data.to_vec()),
            WeightFormat::F16 => Self::quantized(
                format,
                rows,
                cols,
                data.iter()
                    .flat_map(|v| encode_fp16(*v).to_le_bytes())
                    .collect(),
            ),
            WeightFormat::Bf16 => Self::quantized(
                format,
                rows,
                cols,
                data.iter()
                    .flat_map(|v| encode_bf16(*v).to_le_bytes())
                    .collect(),
            ),
            WeightFormat::Q8_0 => Self::quantized(format, rows, cols, quantize_q8_0(data, cols)?),
            WeightFormat::Q4_0 => Self::quantized(format, rows, cols, quantize_q4_0(data, cols)?),
            WeightFormat::Q4K => {
                Self::quantized(format, rows, cols, formats::quantize_q4_k(data, cols)?)
            }
            WeightFormat::Mxfp4 => {
                Self::quantized(format, rows, cols, formats::quantize_mxfp4(data, cols)?)
            }
            WeightFormat::F8E4M3 | WeightFormat::F8E5M2 => {
                let (bytes, scale) = formats::quantize_fp8(data, format.fp8().expect("FP8"))?;
                Self::from_bytes(format, rows, cols, WeightBytes::Owned(bytes), scale)
            }
        }
    }
    /// Every element as FP32, row-major.
    pub fn to_f32(&self) -> Result<Vec<f32>, Error> {
        let n = self.rows.checked_mul(self.cols).ok_or(Error::Overflow)?;
        let mut out = Vec::new();
        out.try_reserve_exact(n)
            .map_err(|_| Error::Limit("allocation"))?;
        out.resize(n, 0.0);
        for (row, out) in out.chunks_exact_mut(self.cols).enumerate() {
            self.dequantize_row(row, out)?;
        }
        Ok(out)
    }
    /// Dequantizes row `row` into `out` (length `cols`).
    pub fn dequantize_row(&self, row: usize, out: &mut [f32]) -> Result<(), Error> {
        if row >= self.rows || out.len() != self.cols {
            return Err(Error::Shape("dequantize row"));
        }
        self.row_chunks(row, |start, values| {
            out[start..start + values.len()].copy_from_slice(values);
        });
        Ok(())
    }
    fn row_chunks(&self, row: usize, mut f: impl FnMut(usize, &[f32])) {
        let cols = self.cols;
        let bytes = match &self.storage {
            Storage::F32(data) => {
                f(0, &data[row * cols..(row + 1) * cols]);
                return;
            }
            Storage::Bytes(b) => b.as_slice(),
        };
        let elements = self.format.block_elements();
        let width = self.format.block_bytes();
        let row_bytes = (cols / elements) * width;
        let raw = &bytes[row * row_bytes..(row + 1) * row_bytes];
        let mut buf = [0.0f32; ELEMENT_CHUNK];
        // Pieces of ELEMENT_CHUNK values (a whole number of blocks of every
        // format), decoded by the port in one call each.
        let piece_bytes = ELEMENT_CHUNK / elements * width;
        let code = port_format(self.format);
        for (c, chunk) in raw.chunks(piece_bytes).enumerate() {
            let n = chunk.len() / width * elements;
            let out = &mut buf[..n];
            crate::port::must(crate::port::binding::decode_piece(
                code,
                self.scale.to_bits(),
                chunk,
                crate::port::bits_mut(out),
            ));
            f(c * ELEMENT_CHUNK, out);
        }
    }
    /// `out[r] = sum_c W[r, c] * x[c]`, accumulated in FP32 in ascending column
    /// order ([`Kernel::Scalar`]). Quantized weights are dequantized element by
    /// element (rounded to FP32) before the product; activations stay FP32.
    pub fn matvec(&self, x: &[f32], out: &mut [f32]) -> Result<(), Error> {
        self.matvec_with(Kernel::Scalar, x, out)
    }
    /// [`Matrix::matvec`] with the given dot-product kernel.
    pub fn matvec_with(&self, kernel: Kernel, x: &[f32], out: &mut [f32]) -> Result<(), Error> {
        if x.len() != self.cols || out.len() != self.rows {
            return Err(Error::Shape("matvec operand lengths"));
        }
        for (row, out) in out.iter_mut().enumerate() {
            *out = self.row_dot(kernel, row, x);
        }
        Ok(())
    }
    /// Batched product of `n = accs.len()` vectors: `xs` is `[n, cols]` and
    /// `out` is `[n, rows]`. Each weight block is decoded once and applied to
    /// every vector; each result is bit-identical to [`Matrix::matvec_with`]
    /// on that vector with the same kernel. `accs` is caller scratch.
    pub fn matmul_with(
        &self,
        kernel: Kernel,
        xs: &[f32],
        out: &mut [f32],
        accs: &mut [DotAcc],
    ) -> Result<(), Error> {
        let n = accs.len();
        if n == 0
            || Some(xs.len()) != n.checked_mul(self.cols)
            || Some(out.len()) != n.checked_mul(self.rows)
        {
            return Err(Error::Shape("matmul operand lengths"));
        }
        let cols = self.cols;
        for row in 0..self.rows {
            accs.fill(DotAcc::ZERO);
            self.row_chunks(row, |start, values| {
                for (t, acc) in accs.iter_mut().enumerate() {
                    let x = &xs[t * cols + start..t * cols + start + values.len()];
                    simd::dot_acc(kernel, acc, values, x);
                }
            });
            for (t, acc) in accs.iter().enumerate() {
                out[t * self.rows + row] = acc.finish(kernel);
            }
        }
        Ok(())
    }
    /// Dot product of row `row` with `x`; lengths are checked by callers.
    pub(crate) fn row_dot(&self, kernel: Kernel, row: usize, x: &[f32]) -> f32 {
        let mut acc = DotAcc::ZERO;
        self.row_chunks(row, |start, values| {
            simd::dot_acc(kernel, &mut acc, values, &x[start..start + values.len()]);
        });
        acc.finish(kernel)
    }
}

pub fn dequantize_q8_0_block(block: &[u8], out: &mut [f32]) {
    // The Rust build writes the first `min(out.len(), 32)` values.
    let mut buf = [0u32; BLOCK];
    crate::port::must(crate::port::binding::dequantize_q8_0_block(block, &mut buf));
    let n = out.len().min(BLOCK);
    for (o, b) in out[..n].iter_mut().zip(buf) {
        *o = f32::from_bits(b);
    }
}
pub fn dequantize_q4_0_block(block: &[u8], out: &mut [f32]) {
    // The Rust build writes the first `min(out.len(), 32)` values.
    let mut buf = [0u32; BLOCK];
    crate::port::must(crate::port::binding::dequantize_q4_0_block(block, &mut buf));
    let n = out.len().min(BLOCK);
    for (o, b) in out[..n].iter_mut().zip(buf) {
        *o = f32::from_bits(b);
    }
}

pub fn quantize_q8_0(data: &[f32], cols: usize) -> Result<Vec<u8>, Error> {
    crate::port::check(
        crate::port::binding::quantize_q8_0(crate::port::bits(data), cols as u64),
        |fault| match fault {
            crate::port::Fault::Shape => {
                Error::Shape("quantized rows need whole 32-element blocks")
            }
            _ => Error::NonFinite,
        },
    )
}

pub fn quantize_q4_0(data: &[f32], cols: usize) -> Result<Vec<u8>, Error> {
    crate::port::check(
        crate::port::binding::quantize_q4_0(crate::port::bits(data), cols as u64),
        |fault| match fault {
            crate::port::Fault::Shape => {
                Error::Shape("quantized rows need whole 32-element blocks")
            }
            _ => Error::NonFinite,
        },
    )
}
