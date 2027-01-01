use super::{Color, DrawList, Image, Painter, Rect};
use std::sync::Arc;

/// 单页只追加。旧页面释放时，旧切片不能借用新页中同坐标的内容。
pub struct Atlas {
    page: Arc<()>,
    texture: wgpu::Texture,
    image: Image,
    rows: Rows,
}

#[derive(Default, Copy, Clone, Debug, PartialEq, Eq)]
struct Rows {
    x: u32,
    y: u32,
    height: u32,
}

#[derive(Clone)]
pub struct Tile {
    page: Arc<()>,
    uv: Rect,
}

impl Rows {
    fn reserve(&mut self, [width, height]: [u32; 2], [w, h]: [u32; 2]) -> Result<[u32; 2], String> {
        if w == 0 || h == 0 || w > width.saturating_sub(2) || h > height.saturating_sub(2) {
            return Err("The image does not fit on the atlas page.".into());
        }
        let mut row = *self;
        if width - row.x < w + 2 {
            row.y += row.height;
            row.x = 0;
            row.height = 0;
        }
        if height - row.y < h + 2 {
            return Err("The atlas page is full.".into());
        }
        let position = [row.x, row.y];
        row.height = row.height.max(h + 2);
        row.x += w + 2;
        *self = row;
        Ok(position)
    }
}

// 先在线性空间预乘，再编码回 sRGB。采样时透明像素的 RGB 不会渗入轮廓。
fn premultiply(rgb: u8, alpha: u8) -> u8 {
    match alpha {
        0 => 0,
        255 => rgb,
        _ => {
            let c = rgb as f32 / 255.;
            let linear = if c <= 0.04045 {
                c / 12.92
            } else {
                ((c + 0.055) / 1.055).powf(2.4)
            };
            let value = linear * (alpha as f32 / 255.);
            let encoded = if value <= 0.0031308 {
                value * 12.92
            } else {
                1.055 * value.powf(1. / 2.4) - 0.055
            };
            (encoded * 255.).round() as u8
        }
    }
}

fn padded([w, h]: [u32; 2], rgba: &[u8]) -> Vec<u8> {
    let mut data = Vec::with_capacity((w + 2) as usize * (h + 2) as usize * 4);
    for y in 0..h + 2 {
        let row = y.saturating_sub(1).min(h - 1) * w;
        for x in 0..w + 2 {
            let n = 4 * (row + x.saturating_sub(1).min(w - 1)) as usize;
            let a = rgba[n + 3];
            for &c in &rgba[n..n + 3] {
                data.push(premultiply(c, a));
            }
            data.push(a);
        }
    }
    data
}

impl Atlas {
    pub(crate) fn fits(&self, size: [u32; 2]) -> bool {
        let mut probe = self.rows;
        probe
            .reserve([self.texture.width(), self.texture.height()], size)
            .is_ok()
    }

    pub fn new(
        painter: &Painter,
        device: &wgpu::Device,
        [width, height]: [u32; 2],
    ) -> Result<Self, String> {
        if width.min(height) < 3 || width.max(height) > device.limits().max_texture_dimension_2d {
            return Err("Invalid atlas page dimensions.".into());
        }
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ui-atlas"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let image = painter.bind(device, &texture)?;
        Ok(Self {
            page: Arc::new(()),
            texture,
            image,
            rows: Rows::default(),
        })
    }
    /// RGBA 为未预乘的 sRGB 数据。四周各复制一像素，避免线性过滤采到邻图。
    pub fn insert(
        &mut self,
        queue: &wgpu::Queue,
        size: [u32; 2],
        rgba: &[u8],
    ) -> Result<Tile, String> {
        let [w, h] = size;
        if (w as usize)
            .checked_mul(h as usize)
            .and_then(|n| n.checked_mul(4))
            != Some(rgba.len())
        {
            return Err("The pixel count does not match the image.".into());
        }
        let width = self.texture.width();
        let height = self.texture.height();
        let [x, y] = self.rows.reserve([width, height], size)?;
        queue.write_texture(
            wgpu::ImageCopyTexture {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &padded(size, rgba),
            wgpu::ImageDataLayout {
                offset: 0,
                bytes_per_row: Some((w + 2) * 4),
                rows_per_image: Some(h + 2),
            },
            wgpu::Extent3d {
                width: w + 2,
                height: h + 2,
                depth_or_array_layers: 1,
            },
        );
        let uv = |u: u32, v: u32| [u as f32 / width as f32, v as f32 / height as f32];
        Ok(Tile {
            page: self.page.clone(),
            uv: Rect {
                min: uv(x + 1, y + 1),
                max: uv(x + w + 1, y + h + 1),
            },
        })
    }
}

impl<'a> DrawList<'a> {
    pub fn tile(
        &mut self,
        rect: impl Into<Rect>,
        atlas: &'a Atlas,
        tile: &Tile,
        color: Color,
    ) -> Result<(), String> {
        if !Arc::ptr_eq(&atlas.page, &tile.page) {
            return Err("The tile belongs to another atlas page.".into());
        }
        self.quad(rect.into(), tile.uv, [0., -1.], color, Some(&atlas.image));
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn failed_row_does_not_consume_space() {
        let mut rows = Rows::default();
        assert_eq!(rows.reserve([10, 10], [3, 3]).unwrap(), [0, 0]);
        let before = rows;
        for size in [[0, 1], [u32::MAX, 2], [5, 6]] {
            assert!(rows.reserve([10, 10], size).is_err());
            assert_eq!(rows, before);
        }
        assert_eq!(rows.reserve([10, 10], [3, 2]).unwrap(), [5, 0]);
        assert_eq!(rows.reserve([10, 10], [8, 3]).unwrap(), [0, 5]);
    }
    #[test]
    fn atlas_extends_edges_after_linear_premultiplication() {
        let data = padded([2, 1], &[255, 0, 0, 128, 0, 255, 0, 0]);
        assert_eq!(data.len(), 48);
        for row in data.chunks_exact(16) {
            assert_eq!(
                row,
                &[188, 0, 0, 128, 188, 0, 0, 128, 0, 0, 0, 0, 0, 0, 0, 0]
            );
        }
    }
}
