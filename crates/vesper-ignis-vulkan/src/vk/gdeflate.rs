//! GDeflate asset pages. The stream container is deliberately separate
//! from the raw page codec, so file reads can be batched in any order.
use super::{
    Device, GpuTexture, TextureInfo,
    kernel::{self, Output, Retired},
};
use crate::VulkanError;
use vesper_ignis_shader::Compiler;

const ENTRY: &str = "decompress";
const PAGE_BYTES: usize = 64 * 1024;
const WORD: usize = size_of::<u32>();
const LANES: usize = 32;
const MAX_INPUT: usize = 2 * PAGE_BYTES;
const MAX_BATCH: usize = 128;
const STATUS_WORDS: usize = 1;

#[derive(Clone, Copy)]
pub struct CompressedPage<'a> {
    /// One little-endian, word-aligned raw GDeflate page, excluding the directory.
    pub bytes: &'a [u8],
    pub decoded_bytes: usize,
}

impl CompressedPage<'_> {
    pub(crate) fn validate(input: usize, decoded: usize) -> Result<(), VulkanError> {
        if !(1..=PAGE_BYTES).contains(&decoded)
            || !(WORD * LANES..=MAX_INPUT).contains(&input)
            || !input.is_multiple_of(WORD)
        {
            return Err(VulkanError::InvalidDesc("GDeflate page extent"));
        }
        Ok(())
    }
}

impl Device {
    /// Dispatch independent raw pages and return their concatenation only if
    /// all pages decoded to the expected length. Authenticate untrusted assets
    /// before decoding. The raw format has no integrity checksum.
    pub fn decompress_pages(
        &self,
        compiler: &Compiler,
        pages: &[CompressedPage<'_>],
    ) -> Result<Vec<u8>, VulkanError> {
        let decoded = self.decode(compiler, pages, None)?;
        let mut result = Vec::new();
        let mut rest = decoded.data();
        for page in pages {
            let body = &rest[STATUS_WORDS * WORD..];
            result.extend_from_slice(&body[..page.decoded_bytes]);
            rest = &body[page.decoded_bytes.div_ceil(WORD) * WORD..];
        }
        Ok(result)
    }

    /// Decode a row-major RGBA8 image directly into an optimal-tiled GPU
    /// texture. The host reads only page status, never the payload.
    pub fn decompress_rgba8(
        &self,
        compiler: &Compiler,
        pages: &[CompressedPage<'_>],
        width: u32,
        height: u32,
    ) -> Result<GpuTexture, VulkanError> {
        Ok(self
            .decode(compiler, pages, Some(TextureInfo::new(width, height)))?
            .image())
    }

    fn decode(
        &self,
        compiler: &Compiler,
        pages: &[CompressedPage<'_>],
        image: Option<TextureInfo>,
    ) -> Result<Retired, VulkanError> {
        if !(1..=MAX_BATCH).contains(&pages.len()) {
            return Err(VulkanError::Limit("GDeflate page batch"));
        }
        if let Some(desc) = image {
            let pixels = pages
                .iter()
                .map(|p| p.decoded_bytes)
                .try_fold(0usize, |sum, n| {
                    n.is_multiple_of(WORD)
                        .then(|| sum.checked_add(n / WORD))
                        .flatten()
                });
            if pixels.is_none() || pixels != (desc.width as usize).checked_mul(desc.height as usize)
            {
                return Err(VulkanError::InvalidDesc("GDeflate RGBA8 extent"));
            }
        }
        let mut input = Vec::new();
        let mut directory = Vec::new();
        let mut output_words = 0;
        for page in pages {
            CompressedPage::validate(page.bytes.len(), page.decoded_bytes)?;
            let first = input.len() / WORD;
            input.extend_from_slice(page.bytes);
            for value in [first, input.len() / WORD, output_words, page.decoded_bytes] {
                directory.extend_from_slice(&(value as u32).to_le_bytes());
            }
            output_words += STATUS_WORDS + page.decoded_bytes.div_ceil(WORD);
        }
        if self.info().scene_spirv != crate::shader::SPIRV_1_6 {
            return Err(VulkanError::Unsupported("SPIR-V 1.6 GDeflate"));
        }
        let source = format!(
            "#define WRITE_TEXTURE {}\n{}",
            u8::from(image.is_some()),
            include_str!("../../shaders/scene/gdeflate.slang")
        );
        let data = kernel::dispatch(
            self,
            compiler,
            ENTRY,
            &source,
            &[&input, &directory],
            Output {
                bytes: output_words * WORD,
                image,
            },
            pages.len() as u32,
        )?;
        let mut rest = data.data();
        for page in pages {
            let (status, body) = rest.split_first_chunk::<WORD>().unwrap();
            if u32::from_le_bytes(*status) as usize != page.decoded_bytes {
                return Err(VulkanError::InvalidDesc("invalid GDeflate page"));
            }
            rest = &body[page.decoded_bytes.div_ceil(WORD) * WORD..];
        }
        Ok(data)
    }
}
