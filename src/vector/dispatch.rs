//! Typed host boundary for a compiled, profile-specialized kernel.
//! Slice headers exist for one call. The data stays in the caller's buffer.
use super::{Elem, Profile, profiles::select_entry};
use crate::ast::{Module, Pass, Type};
use crate::layout::Layout;
use crate::native::{MAX_WORD_FUNCTION_ARGS, WordFunction};
use crate::runtime::Value;
use std::marker::PhantomData;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Parameter {
    Scalar(Elem),
    Slice(Elem, Pass),
}

/// A word or a borrowed view. Construct with `SimdArg::from(value)`.
/// A mutable slice is required for an `inout` parameter. Rust keeps it
/// exclusively borrowed until the last use of this (non-Clone) argument.
pub struct SimdArg<'a> {
    kind: Parameter,
    word: u64,
    len: u64,
    borrow: PhantomData<&'a mut [u8]>,
}

macro_rules! integer {
    ($ty:ty, $lane:ident) => {
        impl From<$ty> for SimdArg<'_> {
            fn from(value: $ty) -> Self {
                Self {
                    kind: Parameter::Scalar(Elem::$lane),
                    word: value as u64,
                    len: 0,
                    borrow: PhantomData,
                }
            }
        }
    };
}
macro_rules! slice {
    ($ty:ty, $lane:ident) => {
        impl<'a> From<&'a [$ty]> for SimdArg<'a> {
            fn from(data: &'a [$ty]) -> Self {
                Self {
                    kind: Parameter::Slice(Elem::$lane, Pass::In),
                    word: data.as_ptr() as u64,
                    len: data.len() as u64,
                    borrow: PhantomData,
                }
            }
        }
        impl<'a> From<&'a mut [$ty]> for SimdArg<'a> {
            fn from(data: &'a mut [$ty]) -> Self {
                Self {
                    kind: Parameter::Slice(Elem::$lane, Pass::Inout),
                    word: data.as_mut_ptr() as u64,
                    len: data.len() as u64,
                    borrow: PhantomData,
                }
            }
        }
    };
}
integer!(u8, U8);
integer!(u32, U32);
integer!(u64, U64);
integer!(i64, I64);
slice!(u8, U8);
slice!(u32, U32);
slice!(u64, U64);
slice!(i64, I64);
slice!(f64, F64);

fn integer_lane(t: &Type) -> Option<Elem> {
    Elem::from_type(t).filter(|e| !matches!(e, Elem::F32 | Elem::F64))
}

fn valid_result(t: &Type) -> bool {
    match t {
        Type::Tuple(fields) => fields.iter().all(valid_result),
        _ => integer_lane(t).is_some() || *t == Type::named("bool"),
    }
}

/// A reusable JIT kernel. CPU detection and capability checking happen at
/// compilation. Calls accept integer words, shared and exclusive slices
/// and return an integer, bool, unit or a tuple of those values.
pub struct SimdKernel {
    profile: Profile,
    params: Vec<Parameter>,
    result: Type,
    result_words: usize,
    function: WordFunction,
}

impl SimdKernel {
    pub fn compile(module: &Module, entry: &str, optimize: bool) -> Result<Self, String> {
        let (profile, world, name) = select_entry(module, entry)?;
        let f = &world.functions[&name];
        let mut params = Vec::with_capacity(f.params.len());
        for p in &f.params {
            if !p.projections.is_empty() || !matches!(p.pass, Pass::In | Pass::Inout) {
                return Err(format!("unsupported SIMD parameter mode for '{}'", p.name));
            }
            if crate::seq::is_slice_type(&p.ty) {
                let elem = crate::seq::elem(&p.ty).ok_or("missing slice element")?;
                let lane = Elem::from_type(elem).ok_or("unsupported SIMD slice element")?;
                if crate::seq::elem_bytes(&world, elem)? != i64::from(lane.bits() / u8::BITS) {
                    return Err(format!("'{}' requires padded Vesper elements", p.name));
                }
                params.push(Parameter::Slice(lane, p.pass));
            } else if p.pass == Pass::In
                && let Some(lane) = integer_lane(&p.ty)
            {
                params.push(Parameter::Scalar(lane));
            } else {
                return Err(format!("unsupported SIMD parameter '{}'", p.name));
            }
        }
        if !valid_result(&f.result) {
            return Err(format!("unsupported SIMD kernel result {}", f.result));
        }
        let layout = Layout::of(&world, &f.result)?;
        let result_words = if layout.aggregate() {
            (layout.size as usize).div_ceil(size_of::<u64>())
        } else {
            0
        };
        Ok(Self {
            profile,
            params,
            result: f.result.clone(),
            result_words,
            function: WordFunction::compile_simd(&world, &name, profile, optimize)?,
        })
    }

    pub fn profile(&self) -> Profile {
        self.profile
    }

    pub fn call(&self, arguments: &mut [SimdArg<'_>]) -> Result<Value, String> {
        // VL and the requested RVV group can change between invocations.
        // Recheck before entering an instance with an erased Isa witness.
        if self.profile.is_scalable() && !super::host_enabled(self.profile) {
            return Err(format!(
                "{} is unavailable for this vector length",
                self.profile.name()
            ));
        }
        if self.params.len() != arguments.len() {
            return Err(format!(
                "expected {} arguments, got {}",
                self.params.len(),
                arguments.len()
            ));
        }
        // Both descriptors use the native sequence layout from seq/native.rs.
        const DESCRIPTOR_WORDS: usize = 3;
        let mut headers = [[0u64; DESCRIPTOR_WORDS]; MAX_WORD_FUNCTION_ARGS];
        let mut slices = headers;
        let mut words = [0; MAX_WORD_FUNCTION_ARGS];
        let mut result = vec![0u64; self.result_words];
        let first = usize::from(!result.is_empty());
        if first != 0 {
            words[0] = result.as_mut_ptr() as u64;
        }
        for (i, (arg, &kind)) in arguments.iter().zip(&self.params).enumerate() {
            if arg.kind != kind {
                return Err(format!(
                    "SIMD argument {} expected {kind:?}, got {:?}",
                    i + 1,
                    arg.kind
                ));
            }
            words[first + i] = match kind {
                Parameter::Scalar(_) => arg.word,
                Parameter::Slice(_, _) => {
                    headers[i] = [arg.len, 0, arg.word];
                    slices[i] = [headers[i].as_ptr() as u64, 0, arg.len];
                    slices[i].as_ptr() as u64
                }
            };
        }
        // SAFETY: compile_simd verifies the word ABI, including the sret slot.
        // The typed constructors keep every buffer borrowed through this call.
        // The checker rejects escaping slices and verifies write permissions.
        let raw = unsafe { self.function.call(&words[..first + arguments.len()]) }?;
        crate::native::finish_jit_call()?;
        if result.is_empty() {
            result.push(raw);
        }
        // No pointer-bearing type is accepted by valid_result.
        let bytes: Vec<u8> = result.iter().flat_map(|w| w.to_ne_bytes()).collect();
        crate::layout::decode_constant(&crate::check::World::default(), &self.result, &bytes)
    }
}

/// Compile and call once. For repeated calls reuse a [SimdKernel].
pub fn dispatch_simd_with_args(
    module: &Module,
    entry: &str,
    arguments: &mut [SimdArg<'_>],
) -> Result<(Profile, Value), String> {
    let kernel = SimdKernel::compile(module, entry, true)?;
    kernel
        .call(arguments)
        .map(|value| (kernel.profile(), value))
}
