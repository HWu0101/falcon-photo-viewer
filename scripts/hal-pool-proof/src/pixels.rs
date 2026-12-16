use super::*;
use std::iter::once;
use wgt::{BufferUses, TextureUses};

pub const HEAVY: usize = 460;
const BYTES: usize = 4 * HEAVY;

pub struct Pixels {
    src: vkhal::Buffer,
    dst: vkhal::Buffer,
    texture: vkhal::Texture,
    generation: u32,
    expected: [u8; BYTES],
}

fn region(x: usize, width: usize) -> hal::BufferTextureCopy {
    hal::BufferTextureCopy {
        buffer_layout: wgt::TexelCopyBufferLayout {
            offset: (x * 4) as u64,
            bytes_per_row: None,
            rows_per_image: None,
        },
        texture_base: hal::TextureCopyBase {
            mip_level: 0,
            array_layer: 0,
            origin: wgt::Origin3d {
                x: x as u32,
                y: 0,
                z: 0,
            },
            aspect: hal::FormatAspects::COLOR,
        },
        size: hal::CopyExtent {
            width: width as u32,
            height: 1,
            depth: 1,
        },
    }
}

impl Pixels {
    pub unsafe fn new(device: &vkhal::Device) -> Self {
        let buffer = |usage| {
            device
                .create_buffer(&hal::BufferDescriptor {
                    label: None,
                    size: BYTES as u64,
                    usage,
                    memory_flags: hal::MemoryFlags::PREFER_COHERENT,
                })
                .unwrap()
        };
        Self {
            src: buffer(BufferUses::MAP_WRITE | BufferUses::COPY_SRC),
            dst: buffer(BufferUses::COPY_DST | BufferUses::MAP_READ),
            texture: device
                .create_texture(&hal::TextureDescriptor {
                    label: None,
                    size: wgt::Extent3d {
                        width: HEAVY as u32,
                        height: 1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgt::TextureDimension::D2,
                    format: wgt::TextureFormat::Rgba8Unorm,
                    usage: TextureUses::COPY_DST | TextureUses::COPY_SRC,
                    memory_flags: hal::MemoryFlags::empty(),
                    view_formats: vec![],
                })
                .unwrap(),
            generation: 0,
            expected: [0; BYTES],
        }
    }

    // Caller waits for the previous submission involving these resources.
    pub unsafe fn record(
        &mut self,
        device: &vkhal::Device,
        encoder: &mut vkhal::CommandEncoder,
        count: usize,
    ) -> Vec<vkhal::CommandBuffer> {
        self.generation += 1;
        for (index, pixel) in self.expected.chunks_exact_mut(4).take(count).enumerate() {
            let word = (index as u32).wrapping_mul(0x9e37_79b1)
                ^ self.generation.wrapping_mul(0x85eb_ca6b);
            pixel.copy_from_slice(&word.to_le_bytes());
        }
        let range = 0..BYTES as u64;
        let mapping = device.map_buffer(&self.src, range.clone()).unwrap();
        std::ptr::copy_nonoverlapping(self.expected.as_ptr(), mapping.ptr.as_ptr(), BYTES);
        if !mapping.is_coherent {
            device.flush_mapped_ranges(&self.src, once(range));
        }
        device.unmap_buffer(&self.src);

        let texture_barrier = |from, to| hal::TextureBarrier {
            texture: &self.texture,
            range: wgt::ImageSubresourceRange::default(),
            usage: hal::StateTransition { from, to },
        };
        let mut commands = Vec::with_capacity(count);
        for x in 0..count {
            encoder.begin_encoding(None).unwrap();
            if x == 0 {
                encoder.transition_buffers(once(hal::BufferBarrier {
                    buffer: &self.src,
                    usage: hal::StateTransition {
                        from: BufferUses::MAP_WRITE,
                        to: BufferUses::COPY_SRC,
                    },
                }));
                encoder.transition_textures(once(texture_barrier(
                    if self.generation == 1 {
                        TextureUses::UNINITIALIZED
                    } else {
                        TextureUses::COPY_SRC
                    },
                    TextureUses::COPY_DST,
                )));
            }
            // Each live raw handle has one observable, distinct pixel in this submission.
            encoder.copy_buffer_to_texture(&self.src, &self.texture, once(region(x, 1)));
            if x + 1 == count {
                encoder.transition_textures(once(texture_barrier(
                    TextureUses::COPY_DST,
                    TextureUses::COPY_SRC,
                )));
                encoder.transition_buffers(once(hal::BufferBarrier {
                    buffer: &self.dst,
                    usage: hal::StateTransition {
                        from: BufferUses::MAP_READ,
                        to: BufferUses::COPY_DST,
                    },
                }));
                encoder.copy_texture_to_buffer(
                    &self.texture,
                    TextureUses::COPY_SRC,
                    &self.dst,
                    once(region(0, count)),
                );
                encoder.transition_buffers(once(hal::BufferBarrier {
                    buffer: &self.dst,
                    usage: hal::StateTransition {
                        from: BufferUses::COPY_DST,
                        to: BufferUses::MAP_READ,
                    },
                }));
            }
            commands.push(encoder.end_encoding().unwrap());
        }
        commands
    }

    pub unsafe fn verify(
        &self,
        device: &vkhal::Device,
        count: usize,
        output: &mut impl std::io::Write,
    ) {
        let range = 0..BYTES as u64;
        let mapping = device.map_buffer(&self.dst, range.clone()).unwrap();
        if !mapping.is_coherent {
            device.invalidate_mapped_ranges(&self.dst, once(range));
        }
        let actual = std::slice::from_raw_parts(mapping.ptr.as_ptr(), count * 4);
        assert_eq!(
            actual,
            &self.expected[..count * 4],
            "RGBA mismatch at generation {}",
            self.generation
        );
        output.write_all(actual).unwrap();
        device.unmap_buffer(&self.dst);
    }

    pub unsafe fn destroy(self, device: &vkhal::Device) {
        device.destroy_texture(self.texture);
        device.destroy_buffer(self.dst);
        device.destroy_buffer(self.src);
    }
}
