//! FP32 decoder kernels: RMSNorm, RoPE, SwiGLU, softmax and argmax.
//!
//! Every kernel writes into caller-provided buffers and performs no heap
//! allocation. Arithmetic is ordered FP32 without `mul_add`, in the same order
//! as the llama2.c reference (`run.c`) so results are reproducible; there is no
//! claim of cross-ISA bit equality for `exp`, `powf`, `sin` and `cos`, which
//! come from the platform math library.
use crate::quant::Matrix;
use crate::simd::Kernel;
use crate::Error;

pub fn rms_norm(out: &mut [f32], x: &[f32], weight: &[f32], epsilon: f32) -> Result<(), Error> {
    crate::port::check(
        crate::port::binding::rms_norm(
            crate::port::bits_mut(out),
            crate::port::bits(x),
            crate::port::bits(weight),
            epsilon.to_bits(),
        ),
        |fault| match fault {
            crate::port::Fault::Shape => Error::Shape("rms_norm lengths"),
            _ => Error::InvalidEpsilon,
        },
    )
}

/// Rotary position embedding on interleaved pairs `(2i, 2i + 1)` of each head,
/// with frequency `base^(-2i / head_dim)` and angle `position * frequency`.
/// `x` holds whole heads of width `head_dim` (which must be even).
pub fn rope(x: &mut [f32], head_dim: usize, position: usize, base: f32) -> Result<(), Error> {
    if head_dim == 0 || !head_dim.is_multiple_of(2) {
        return Err(Error::Shape("rope head_dim must be positive and even"));
    }
    if x.is_empty() || !x.len().is_multiple_of(head_dim) {
        return Err(Error::Shape("rope needs whole heads"));
    }
    if !(base.is_finite() && base > 1.0) {
        return Err(Error::Shape("rope base"));
    }
    for head in x.chunks_exact_mut(head_dim) {
        for i in (0..head_dim).step_by(2) {
            let (fcr, fci) = rope_rotation(i, head_dim, position, base);
            let (v0, v1) = (head[i], head[i + 1]);
            head[i] = v0 * fcr - v1 * fci;
            head[i + 1] = v0 * fci + v1 * fcr;
        }
    }
    Ok(())
}
/// Rotary position embedding on `rotate_half` pairs `(i, i + head_dim / 2)`
/// of each head (the Hugging Face layout), with the same frequencies as
/// [`rope`]: pair `i` uses `base^(-2i / head_dim)`.
pub fn rope_half(x: &mut [f32], head_dim: usize, position: usize, base: f32) -> Result<(), Error> {
    if head_dim == 0 || !head_dim.is_multiple_of(2) {
        return Err(Error::Shape("rope head_dim must be positive and even"));
    }
    if x.is_empty() || !x.len().is_multiple_of(head_dim) {
        return Err(Error::Shape("rope needs whole heads"));
    }
    if !(base.is_finite() && base > 1.0) {
        return Err(Error::Shape("rope base"));
    }
    let half = head_dim / 2;
    for head in x.chunks_exact_mut(head_dim) {
        for i in 0..half {
            let (fcr, fci) = rope_rotation(2 * i, head_dim, position, base);
            let (v0, v1) = (head[i], head[i + half]);
            head[i] = v0 * fcr - v1 * fci;
            head[i + half] = v0 * fci + v1 * fcr;
        }
    }
    Ok(())
}
pub(crate) fn rope_rotation(i: usize, head_dim: usize, position: usize, base: f32) -> (f32, f32) {
    let freq = 1.0 / base.powf(i as f32 / head_dim as f32);
    let angle = position as f32 * freq;
    (angle.cos(), angle.sin())
}

pub fn silu(v: f32) -> f32 {
    f32::from_bits(crate::port::binding::silu(v.to_bits()))
}

pub fn swiglu(gate: &mut [f32], up: &[f32]) -> Result<(), Error> {
    crate::port::check(
        crate::port::binding::swiglu(crate::port::bits_mut(gate), crate::port::bits(up)),
        |_| Error::Shape("swiglu lengths"),
    )
}

/// Hand-fused SwiGLU projection: `out[i] = silu(w1[i]·x) * (w3[i]·x)` row by
/// row, without materializing either projection. Bit-identical to
/// `w1.matvec`, `w3.matvec`, then [`swiglu`] (same per-row sums, same order).
pub fn swiglu_matvec(w1: &Matrix, w3: &Matrix, x: &[f32], out: &mut [f32]) -> Result<(), Error> {
    swiglu_matvec_with(Kernel::Scalar, w1, w3, x, out)
}

/// [`swiglu_matvec`] with the given dot-product kernel.
pub fn swiglu_matvec_with(
    kernel: Kernel,
    w1: &Matrix,
    w3: &Matrix,
    x: &[f32],
    out: &mut [f32],
) -> Result<(), Error> {
    if w1.rows() != w3.rows()
        || w1.cols() != w3.cols()
        || x.len() != w1.cols()
        || out.len() != w1.rows()
    {
        return Err(Error::Shape("swiglu_matvec operand lengths"));
    }
    for (row, out) in out.iter_mut().enumerate() {
        let gate = w1.row_dot(kernel, row, x);
        let up = w3.row_dot(kernel, row, x);
        *out = silu(gate) * up;
    }
    Ok(())
}

pub fn softmax(x: &mut [f32]) -> Result<(), Error> {
    crate::port::check(
        crate::port::binding::softmax(crate::port::bits_mut(x)),
        |fault| match fault {
            crate::port::Fault::Shape => Error::Shape("softmax of empty vector"),
            _ => Error::NonFinite,
        },
    )
}

pub fn argmax(x: &[f32]) -> Result<usize, Error> {
    crate::port::check(
        crate::port::binding::argmax(crate::port::bits(x)),
        |fault| match fault {
            crate::port::Fault::Shape => Error::Shape("argmax of empty vector"),
            _ => Error::NonFinite,
        },
    )
    .map(|i| i as usize)
}

pub fn add_assign(acc: &mut [f32], x: &[f32]) -> Result<(), Error> {
    crate::port::check(
        crate::port::binding::add_assign(crate::port::bits_mut(acc), crate::port::bits(x)),
        |_| Error::Shape("residual lengths"),
    )
}
