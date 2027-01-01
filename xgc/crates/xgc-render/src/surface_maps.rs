//! 项目材质按用途组成纹理数组。每个实例只携带表行号，不改变网格批次。
mod prefetch;
use crate::{gpu::GpuContext, texture_bind::TextureBinding, texture_data::TextureData};
pub(crate) use prefetch::MapPrefetch;
use std::{fmt::Write, sync::Arc};
use xgc_asset::{MapCatalog, MapImage, MAP_SLOTS, MAP_TABLE_BINDING, MAP_TABLE_SIZE};

struct MapArray {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

#[derive(Clone)]
pub(crate) struct GpuMaps {
    arrays: [Arc<MapArray>; 3],
    inputs: MapCatalog,
    table: Arc<wgpu::Buffer>,
    pub(crate) count: usize,
    pub(crate) texture_bytes: u64,
}

pub(crate) fn declarations() -> String {
    let mut code = String::new();
    for slot in MAP_SLOTS {
        writeln!(
            code,
            "@group(0) @binding({}) var xgc_map_{}: texture_2d_array<f32>;",
            slot.binding, slot.name
        )
        .unwrap();
    }
    writeln!(code,"@group(0) @binding({MAP_TABLE_BINDING}) var<uniform> xgc_rows: array<vec4<u32>,{MAP_TABLE_SIZE}>;").unwrap();
    code
}

pub(crate) fn add_layout(entries: &mut Vec<wgpu::BindGroupLayoutEntry>) {
    for slot in MAP_SLOTS {
        entries.push(wgpu::BindGroupLayoutEntry {
            binding: slot.binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        });
    }
    entries.push(wgpu::BindGroupLayoutEntry {
        binding: MAP_TABLE_BINDING,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: wgpu::BufferSize::new((MAP_TABLE_SIZE * 16) as u64),
        },
        count: None,
    });
}

// 先检查表的最坏驻留量，再按层解码。拒绝错误尺寸，避免重采样悄悄丢失细节。
struct Plan {
    sizes: [(u32, u32); 3],
    bytes: u64,
}
impl Plan {
    fn new(maps: &MapCatalog, max_side: u32) -> Result<Self, String> {
        let mut sizes = [(1, 1); 3];
        let mut bytes = 0;
        for (i, images) in maps.layers().iter().enumerate() {
            for (n, image) in images.iter().enumerate() {
                let size = image_size(image, max_side)?;
                if n > 0 && size != sizes[i] {
                    return Err(format!(
                        "{} 与 {} 的 {} 贴图尺寸必须一致",
                        image.path, images[0].path, MAP_SLOTS[i].name
                    ));
                }
                sizes[i] = size;
            }
            let (w, h) = sizes[i];
            for level in 0..=w.max(h).ilog2() {
                bytes += u64::from((w >> level).max(1))
                    * u64::from((h >> level).max(1))
                    * 4
                    * images.len().max(1) as u64;
            }
        }
        if bytes > 512 * 1024 * 1024 {
            return Err(format!(
                "项目材质纹理连同多级纹理共 {bytes} 字节，超过单表 512 MiB"
            ));
        }
        Ok(Self { sizes, bytes })
    }
}

fn image_size(image: &MapImage, max_side: u32) -> Result<(u32, u32), String> {
    let reader = png::Decoder::new(std::io::Cursor::new(&image.bytes))
        .read_info()
        .map_err(|e| format!("{} PNG 头错误：{e}", image.path))?;
    let info = reader.info();
    let size = (info.width, info.height);
    if size.0.max(size.1) > max_side
        || info.animation_control.is_some()
        || info.bit_depth != png::BitDepth::Eight
    {
        return Err(format!(
            "{} 需要不超过 {max_side} 的 8 位静态 PNG",
            image.path
        ));
    }
    Ok(size)
}

fn decode(image: &MapImage) -> Result<TextureData, String> {
    TextureData::from_png(&image.bytes).map_err(|err| format!("{}：{err}", image.path))
}

pub(crate) fn validate(maps: &MapCatalog) -> Result<(), String> {
    Plan::new(maps, 8192)?;
    for image in maps.layers().iter().flatten() {
        decode(image)?;
    }
    Ok(())
}

// 同一用途有任意层变化就另建数组，旧帧和失败的事务始终能使用原视图。
fn copy_layer(
    encoder: &mut wgpu::CommandEncoder,
    src: &wgpu::Texture,
    from: u32,
    dst: &wgpu::Texture,
    to: u32,
) {
    for mip_level in 0..dst.mip_level_count() {
        let layer = |z| wgpu::Origin3d { x: 0, y: 0, z };
        encoder.copy_texture_to_texture(
            wgpu::ImageCopyTexture {
                texture: src,
                mip_level,
                origin: layer(from),
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::ImageCopyTexture {
                texture: dst,
                mip_level,
                origin: layer(to),
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::Extent3d {
                width: (dst.width() >> mip_level).max(1),
                height: (dst.height() >> mip_level).max(1),
                depth_or_array_layers: 1,
            },
        );
    }
}

impl GpuMaps {
    pub(crate) fn bind<'a>(&'a self, entries: &mut Vec<wgpu::BindGroupEntry<'a>>) {
        for (slot, array) in MAP_SLOTS.iter().zip(&self.arrays) {
            entries.push(wgpu::BindGroupEntry {
                binding: slot.binding,
                resource: wgpu::BindingResource::TextureView(&array.view),
            });
        }
        entries.push(wgpu::BindGroupEntry {
            binding: MAP_TABLE_BINDING,
            resource: self.table.as_entire_binding(),
        });
    }

    pub(crate) fn upload(
        context: &GpuContext,
        textures: &TextureBinding,
        maps: &MapCatalog,
        previous: Option<&Self>,
        mut prefetch: Option<&mut MapPrefetch>,
        stats: &mut crate::MaterialUpdateStats,
    ) -> Result<Self, String> {
        let start = std::time::Instant::now();
        let device = context.device();
        let limits = device.limits();
        let plan = Plan::new(maps, limits.max_texture_dimension_2d.min(8192))?;
        let mut upload = |i: usize| -> Result<Arc<MapArray>, String> {
            let slot = MAP_SLOTS[i];
            let images = &maps.layers()[i];
            if let Some(old) = previous.filter(|old| old.inputs.layers()[i] == *images) {
                stats.shared_arrays += 1;
                return Ok(old.arrays[i].clone());
            }
            let (width, height) = plan.sizes[i];
            let layers = images.len().max(1) as u32;
            if layers > limits.max_texture_array_layers {
                return Err(format!("{} 数组层数超过设备能力", slot.name));
            }
            let texture = device.create_texture(&wgpu::TextureDescriptor {
                label: Some(slot.name),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: layers,
                },
                mip_level_count: width.max(height).ilog2() + 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: if slot.srgb {
                    wgpu::TextureFormat::Rgba8UnormSrgb
                } else {
                    wgpu::TextureFormat::Rgba8Unorm
                },
                usage: wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::COPY_SRC
                    | wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            });
            let mut copies = None;
            let mut changed = Vec::new();
            for (n, image) in images.iter().enumerate() {
                if let Some((old, from)) = previous.and_then(|old| {
                    old.inputs.layers()[i]
                        .iter()
                        .position(|prior| prior == image)
                        .map(|from| (old, from))
                }) {
                    let encoder = copies.get_or_insert_with(|| {
                        device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                            label: Some("xgc-map-copy"),
                        })
                    });
                    copy_layer(
                        encoder,
                        &old.arrays[i].texture,
                        from as u32,
                        &texture,
                        n as u32,
                    );
                    stats.copied_layers += 1;
                    continue;
                }
                changed.push(n as u32);
                let data = if let Some(data) = prefetch
                    .as_deref_mut()
                    .and_then(|cache| cache.take(image, stats))
                {
                    data
                } else {
                    let decoding = std::time::Instant::now();
                    let data = decode(image)?;
                    stats.decode_us += decoding.elapsed().as_micros() as u64;
                    data
                };
                stats.decoded_layers += 1;
                stats.uploaded_bytes += data.rgba.len() as u64;
                context.queue().write_texture(
                    wgpu::ImageCopyTexture {
                        texture: &texture,
                        mip_level: 0,
                        origin: wgpu::Origin3d {
                            x: 0,
                            y: 0,
                            z: n as u32,
                        },
                        aspect: wgpu::TextureAspect::All,
                    },
                    &data.rgba,
                    wgpu::ImageDataLayout {
                        offset: 0,
                        bytes_per_row: Some(width * 4),
                        rows_per_image: Some(height),
                    },
                    wgpu::Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                );
            }
            if let Some(encoder) = copies {
                context.queue().submit([encoder.finish()]);
            }
            if !changed.is_empty() {
                textures.generate_layer_mips(device, context.queue(), &texture, changed);
            }
            let view = texture.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2Array),
                ..Default::default()
            });
            Ok(Arc::new(MapArray { texture, view }))
        };
        let result = context.checked_creation("项目材质贴图", || {
            let arrays = [upload(0)?, upload(1)?, upload(2)?];
            let table = if let Some(old) = previous.filter(|old| old.inputs.rows() == maps.rows()) {
                old.table.clone()
            } else {
                let mut data = vec![0u8; MAP_TABLE_SIZE * 16];
                for (dst, value) in data[16..]
                    .chunks_exact_mut(4)
                    .zip(maps.rows().iter().flatten())
                {
                    dst.copy_from_slice(&value.to_le_bytes());
                }
                let table = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("xgc-map-table"),
                    size: data.len() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                context.queue().write_buffer(&table, 0, &data);
                Arc::new(table)
            };
            Ok(Self {
                arrays,
                inputs: maps.clone(),
                table,
                count: maps.rows().len(),
                texture_bytes: plan.bytes,
            })
        });
        stats.upload_us = start.elapsed().as_micros() as u64 - stats.decode_us;
        result
    }
}
