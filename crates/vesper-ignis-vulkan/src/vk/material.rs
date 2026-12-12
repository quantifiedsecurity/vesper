//! Cooperative material inference on the device's advertised subgroup shape.
use super::Device;
use crate::VulkanError;
use ash::{khr, vk};

/// A row-major batch of samples multiplied by a row-major projection matrix.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaterialTile {
    pub samples: u32,
    pub inputs: u32,
    pub outputs: u32,
    pub subgroup: u32,
}

impl Device {
    /// Select an FP16 input, FP32 accumulation shape supported for compute.
    pub fn material_tile(&self) -> Result<Option<MaterialTile>, VulkanError> {
        if !self.info().native.cooperative_matrix {
            return Ok(None);
        }
        let inner = &self.inner;
        let matrix = khr::cooperative_matrix::Instance::new(&inner.entry, &inner.instance);
        let mut subgroup = vk::PhysicalDeviceSubgroupProperties::default();
        let mut coop = vk::PhysicalDeviceCooperativeMatrixPropertiesKHR::default();
        let mut props = vk::PhysicalDeviceProperties2::default()
            .push_next(&mut subgroup)
            .push_next(&mut coop);
        // SAFETY: the device exposes the extension and both outputs are live.
        let list = unsafe {
            inner
                .instance
                .get_physical_device_properties2(inner.physical, &mut props);
            inner.check(
                "vkGetPhysicalDeviceCooperativeMatrixPropertiesKHR",
                matrix.get_physical_device_cooperative_matrix_properties(inner.physical),
            )?
        };
        if !coop
            .cooperative_matrix_supported_stages
            .contains(vk::ShaderStageFlags::COMPUTE)
        {
            return Ok(None);
        }
        Ok(list
            .into_iter()
            .find(|m| {
                m.scope == vk::ScopeKHR::SUBGROUP
                    && m.a_type == vk::ComponentTypeKHR::FLOAT16
                    && m.b_type == vk::ComponentTypeKHR::FLOAT16
                    && m.c_type == vk::ComponentTypeKHR::FLOAT32
                    && m.result_type == vk::ComponentTypeKHR::FLOAT32
                    && m.saturating_accumulation == vk::FALSE
            })
            .map(|m| MaterialTile {
                samples: m.m_size,
                inputs: m.k_size,
                outputs: m.n_size,
                subgroup: subgroup.subgroup_size,
            }))
    }
}

const DECODE: &str = "decodeMaterial";

impl Device {
    /// Decode one latent material tile with a learned affine projection and
    /// saturating activation. Pass one bias value per output channel. Sizes
    /// follow the device's MaterialTile. Inputs are quantized to binary16.
    pub fn decode_material(
        &self,
        compiler: &vesper_ignis_shader::Compiler,
        samples: &[f32],
        weights: &[f32],
        bias: &[f32],
    ) -> Result<Vec<f32>, VulkanError> {
        let shape = self
            .material_tile()?
            .ok_or(VulkanError::Unsupported("FP16 cooperative matrix"))?;
        let MaterialTile {
            samples: rows,
            inputs,
            outputs,
            subgroup,
        } = shape;
        if samples.len() != (rows * inputs) as usize
            || weights.len() != (inputs * outputs) as usize
            || bias.len() != outputs as usize
            || bias.iter().any(|v| !v.is_finite())
        {
            return Err(VulkanError::InvalidDesc(
                "cooperative material dimensions or bias",
            ));
        }
        let encode = |data: &[f32]| -> Result<Vec<u8>, VulkanError> {
            let mut bytes = Vec::new();
            for &value in data {
                let value = half::f16::from_f32(value);
                if !value.is_finite() {
                    return Err(VulkanError::InvalidDesc("material FP16 overflow"));
                }
                bytes.extend_from_slice(&value.to_le_bytes());
            }
            Ok(bytes)
        };
        let source = format!(
            "#define ROWS {rows}\n#define CHANNELS {inputs}\n#define OUTPUTS {outputs}\n#define SUBGROUP {subgroup}\n{}",
            include_str!("../../shaders/scene/material.slang")
        );
        let bias: Vec<_> = bias.iter().flat_map(|v| v.to_le_bytes()).collect();
        let bias = bias.repeat(rows as usize);
        let data = super::kernel::dispatch(
            self,
            compiler,
            DECODE,
            &source,
            &[&encode(samples)?, &encode(weights)?, &bias],
            super::kernel::Output {
                bytes: bias.len(),
                image: None,
            },
            1,
        )?;
        Ok(data
            .data()
            .as_chunks::<{ size_of::<f32>() }>()
            .0
            .iter()
            .copied()
            .map(f32::from_le_bytes)
            .collect())
    }
}
