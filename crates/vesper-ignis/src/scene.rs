//! Device-independent compute fallback for the Chapter 41 frame loop.
//! The Vesper program chooses pass order, depth regions and each kernel's
//! ordered binding contract. Backends supply the shaders and native handles.

pub use crate::port::binding::{scene_bindings, scene_layout, scene_steps};
use crate::{BufferHandle, TextureHandle};
use std::marker::PhantomData;

/// Shader-visible slot. The resource and permission are both erased on the
/// wire. A backend chooses the table (a local table on the compute fallback).
///
/// ```compile_fail
/// use vesper_ignis::{BufferHandle, scene::{SrvIdx, UavIdx}};
/// fn update(_: UavIdx<BufferHandle>) {}
/// fn use_read_only(idx: SrvIdx<BufferHandle>) { update(idx); }
/// ```
/// ```compile_fail
/// use vesper_ignis::{BufferHandle, TextureHandle, scene::UavIdx};
/// fn paint(_: UavIdx<TextureHandle>) {}
/// fn use_buffer(idx: UavIdx<BufferHandle>) { paint(idx); }
/// ```
#[repr(transparent)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DescriptorIdx<T, A>(u32, PhantomData<fn() -> (T, A)>);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadOnly {}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ReadWrite {}

pub type SrvIdx<T> = DescriptorIdx<T, ReadOnly>;
pub type UavIdx<T> = DescriptorIdx<T, ReadWrite>;

impl<T, A> DescriptorIdx<T, A> {
    pub const fn slot(&self) -> u32 {
        self.0
    }

    pub const fn to_le_bytes(&self) -> [u8; size_of::<u32>()] {
        self.0.to_le_bytes()
    }
}

/// Indices refer to the descriptor table for one scene kernel. Only the
/// index is serialized, never this host-side discriminant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SceneView {
    ReadBuffer(SrvIdx<BufferHandle>),
    WriteBuffer(UavIdx<BufferHandle>),
    WriteTexture(UavIdx<TextureHandle>),
}

impl SceneView {
    pub const fn slot(self) -> u32 {
        match self {
            Self::ReadBuffer(i) => i.slot(),
            Self::WriteBuffer(i) => i.slot(),
            Self::WriteTexture(i) => i.slot(),
        }
    }
}

/// Apply the host ABI to the ordered roles returned by the Vesper planner.
pub fn scene_views(
    kernel: SceneKernel,
) -> impl ExactSizeIterator<Item = (SceneBinding, SceneView)> {
    scene_bindings(kernel)
        .into_iter()
        .enumerate()
        .map(|(index, role)| {
            use SceneBinding::*;
            let slot = u32::try_from(index).expect("scene binding index fits a descriptor word");
            let view = match role {
                Frame | ReadTiles | Triangles | Level | ReadDepth | ReadHits => {
                    SceneView::ReadBuffer(DescriptorIdx(slot, PhantomData))
                }
                WriteTiles | WriteDepth | WriteHits => {
                    SceneView::WriteBuffer(DescriptorIdx(slot, PhantomData))
                }
                WriteColor => SceneView::WriteTexture(DescriptorIdx(slot, PhantomData)),
            };
            (role, view)
        })
}

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum SceneKernel {
    Motion,
    Depth,
    Reduce,
    Cull,
    Visibility,
    Lighting,
}

/// Buffer access or image write at a specific descriptor index.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum SceneBinding {
    Frame,
    ReadTiles,
    WriteTiles,
    Triangles,
    Level,
    ReadDepth,
    WriteDepth,
    ReadHits,
    WriteHits,
    WriteColor,
}

/// The logical invocation extent before division by the kernel's workgroup
/// size. Reductions also carry their source dimensions and packed texel
/// offsets, so a backend can bind the same pyramid for the entire chain.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SceneStep {
    pub kernel: SceneKernel,
    pub width: u32,
    pub height: u32,
    pub source_width: u32,
    pub source_height: u32,
    pub source: u32,
    pub destination: u32,
}
