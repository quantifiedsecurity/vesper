//! Compare the kernel-checked model's individual scope tables directly
//! with the Vesper lowering and the Vulkan executor linked into this test.

use vesper_ignis::{Access, Sync, multi_backend};
use vesper_ignis_vulkan::ash::vk;
use vesper_ignis_vulkan::translate;

const MODEL: &str = include_str!("../../../lean/IgnisTriBackendEquiv.lean");

fn mask(table: &str, scope: &str) -> u64 {
    let start = format!("def {table} ");
    let row = format!("| .{scope} => 0x");
    // Restrict lookup to the named definition. Several tables have both
    // the same constructor names and some of the same numeric values.
    let value = MODEL
        .split_once(&start)
        .unwrap()
        .1
        .lines()
        .skip(1)
        .map(str::trim)
        .take_while(|line| line.starts_with('|'))
        .find_map(|line| line.strip_prefix(&row))
        .unwrap_or_else(|| panic!("missing {table} .{scope}"));
    u64::from_str_radix(value, 16).unwrap()
}

#[test]
fn model_masks_match_live_emitters() {
    for (name, scope) in [
        ("all", Sync::ALL),
        ("vertexShading", Sync::VERTEX_SHADING),
        ("pixelShading", Sync::PIXEL_SHADING),
        ("depthStencil", Sync::DEPTH_STENCIL),
        ("renderTarget", Sync::RENDER_TARGET),
        ("computeShading", Sync::COMPUTE_SHADING),
        ("raytracing", Sync::RAYTRACING),
        ("copy", Sync::COPY),
        ("allShading", Sync::ALL_SHADING),
    ] {
        assert_eq!(
            mask("d3d12SyncBits", name),
            u64::from(scope.bits()),
            "{name}"
        );
        assert_eq!(
            mask("mtl4StageMask", name),
            u64::from(multi_backend::mtl4_stage_bits(scope)),
            "{name}"
        );
        let stages = if scope == Sync::RAYTRACING {
            // The portable lowerer supports this flag. The compute-only
            // fallback never enables the Vulkan hardware ray pipeline.
            multi_backend::vk_stage_bits(scope)
        } else {
            translate::stages(scope).unwrap().as_raw()
        };
        assert_eq!(mask("vkStageMask", name), stages, "{name}");
    }
    for (name, access) in [
        ("noAccess", Access::NO_ACCESS),
        ("vertexBuffer", Access::VERTEX_BUFFER),
        ("constantBuffer", Access::CONSTANT_BUFFER),
        ("indexBuffer", Access::INDEX_BUFFER),
        ("renderTarget", Access::RENDER_TARGET),
        ("unorderedAccess", Access::UNORDERED_ACCESS),
        ("depthStencilWrite", Access::DEPTH_STENCIL_WRITE),
        ("depthStencilRead", Access::DEPTH_STENCIL_READ),
        ("shaderResource", Access::SHADER_RESOURCE),
        ("indirectArgument", Access::INDIRECT_ARGUMENT),
        ("copyDest", Access::COPY_DEST),
        ("copySource", Access::COPY_SOURCE),
    ] {
        assert_eq!(
            mask("d3d12AccessBits", name),
            u64::from(access.bits()),
            "{name}"
        );
        let actual = translate::accesses(access, vk::PipelineStageFlags2::ALL_COMMANDS).unwrap();
        assert_eq!(mask("vkAccessMask", name), actual.as_raw(), "{name}");
    }
}
