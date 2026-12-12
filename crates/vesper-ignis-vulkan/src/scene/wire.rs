//! Check the scene's little-endian, 32-bit host records against the shader
//! IR, including unused fields and read-only versus writable descriptors.

use super::{COLUMN_BYTES, LANES, TILE_BYTES, TRIANGLE_BYTES, WORD_BYTES, plan};
use crate::ShaderError;
use naga::{
    AddressSpace, ArraySize, ImageClass, Module, Scalar, StorageAccess, TypeInner, VectorSize,
};
use vesper_ignis::scene::{SceneBinding as Binding, SceneKernel, SceneView, scene_views};

#[derive(Clone, Copy)]
enum Field {
    Word(Scalar),
    Vector(VectorSize, Scalar),
    Column(Scalar),
}

impl Field {
    fn bytes(self) -> u32 {
        match self {
            Self::Word(_) => WORD_BYTES,
            Self::Vector(size, _) => size as u32 * WORD_BYTES,
            Self::Column(_) => COLUMN_BYTES,
        }
    }

    fn matches(self, module: &Module, ty: &TypeInner) -> bool {
        match (self, ty) {
            (Self::Word(want), TypeInner::Scalar(got)) => *got == want,
            (Self::Vector(n, want), TypeInner::Vector { size, scalar }) => {
                *size == n && *scalar == want
            }
            (
                Self::Column(want),
                TypeInner::Array {
                    base,
                    size: ArraySize::Constant(n),
                    stride,
                },
            ) => {
                n.get() == LANES
                    && *stride == WORD_BYTES
                    && module.types[*base].inner == TypeInner::Scalar(want)
            }
            _ => false,
        }
    }
}

const UINT: Field = Field::Word(Scalar::U32);
const FLOAT: Field = Field::Word(Scalar::F32);
const EXTENT: Field = Field::Vector(VectorSize::Bi, Scalar::U32);
const VECTOR: Field = Field::Vector(VectorSize::Quad, Scalar::F32);
const FLOATS: Field = Field::Column(Scalar::F32);
const INDICES: Field = Field::Column(Scalar::U32);

fn record(module: &Module, ty: &TypeInner, bytes: u32, fields: &[(&str, Field)]) -> bool {
    let TypeInner::Struct { members, span } = ty else {
        return false;
    };
    let mut offset = 0;
    if *span != bytes || members.len() != fields.len() {
        return false;
    }
    for (member, &(name, field)) in members.iter().zip(fields) {
        if member.name.as_deref() != Some(name)
            || member.offset != offset
            || !field.matches(module, &module.types[member.ty].inner)
        {
            return false;
        }
        offset += field.bytes();
    }
    offset == bytes
}

fn layout(
    module: &Module,
    (binding, view): (Binding, SceneView),
    var: &naga::GlobalVariable,
) -> bool {
    let ty = &module.types[var.ty].inner;
    if matches!(view, SceneView::WriteTexture(_)) {
        // The shader compiler already checks RGBA8, 2D and non-arrayed.
        return matches!(ty, TypeInner::Image { class: ImageClass::Storage { access, .. }, .. }
            if *access == StorageAccess::STORE);
    }
    let expected = if matches!(view, SceneView::WriteBuffer(_)) {
        StorageAccess::LOAD | StorageAccess::STORE
    } else {
        StorageAccess::LOAD
    };
    if var.space != (AddressSpace::Storage { access: expected }) {
        return false;
    }
    let params = plan::PARAM_WORDS * WORD_BYTES;
    if binding == Binding::Frame {
        return record(
            module,
            ty,
            params,
            &[("extent", EXTENT), ("count", UINT), ("time", FLOAT)],
        );
    }
    if binding == Binding::Level {
        return record(
            module,
            ty,
            params,
            &[("extent", EXTENT), ("source", UINT), ("destination", UINT)],
        );
    }
    let TypeInner::Array {
        base,
        stride,
        size: ArraySize::Dynamic,
    } = ty
    else {
        return false;
    };
    let element = &module.types[*base].inner;
    match binding {
        Binding::ReadTiles | Binding::WriteTiles => {
            *stride == TILE_BYTES
                && record(
                    module,
                    element,
                    TILE_BYTES,
                    &[
                        ("x", FLOATS),
                        ("y", FLOATS),
                        ("z", FLOATS),
                        ("vx", FLOATS),
                        ("vy", FLOATS),
                        ("vz", FLOATS),
                        ("first", INDICES),
                        ("count", INDICES),
                        ("occluder", INDICES),
                        ("world_x", FLOATS),
                        ("world_y", FLOATS),
                        ("world_z", FLOATS),
                        ("min_x", FLOATS),
                        ("min_y", FLOATS),
                        ("min_z", FLOATS),
                        ("max_x", FLOATS),
                        ("max_y", FLOATS),
                        ("max_z", FLOATS),
                        ("visible", INDICES),
                    ],
                )
        }
        Binding::Triangles => {
            *stride == TRIANGLE_BYTES
                && record(
                    module,
                    element,
                    TRIANGLE_BYTES,
                    &[
                        ("a", VECTOR),
                        ("b", VECTOR),
                        ("c", VECTOR),
                        ("albedo", VECTOR),
                    ],
                )
        }
        Binding::ReadHits | Binding::WriteHits => {
            *stride == plan::HIT_WORDS * WORD_BYTES
                && record(
                    module,
                    element,
                    *stride,
                    &[("primitive", UINT), ("depth", FLOAT)],
                )
        }
        Binding::ReadDepth | Binding::WriteDepth => {
            *stride == WORD_BYTES && FLOAT.matches(module, element)
        }
        _ => false,
    }
}

pub(super) fn check(module: &Module, kernel: SceneKernel) -> Result<(), ShaderError> {
    let group = match kernel {
        SceneKernel::Motion | SceneKernel::Cull => [LANES, 1, 1],
        _ => [plan::BLOCK, plan::BLOCK, 1],
    };
    if module.entry_points.len() != 1 || module.entry_points[0].workgroup_size != group {
        return Err(ShaderError::Validate(format!(
            "{kernel:?}: wrong workgroup size"
        )));
    }
    let expected: Vec<_> = scene_views(kernel).collect();
    let mut seen = vec![false; expected.len()];
    for (_, var) in module.global_variables.iter() {
        let Some(location) = &var.binding else {
            continue;
        };
        let index = location.binding as usize;
        if location.group != 0
            || index >= expected.len()
            || seen[index]
            || !layout(module, expected[index], var)
        {
            return Err(ShaderError::Validate(format!(
                "{kernel:?}: wire mismatch at binding {index}"
            )));
        }
        seen[index] = true;
    }
    if seen.contains(&false) {
        return Err(ShaderError::Validate(format!(
            "{kernel:?}: missing binding"
        )));
    }
    Ok(())
}
