//! 设备像素下按提交次序覆盖。只合并相邻且裁剪和纹理都相同的图元。
use crate::layout::Pixels;
use std::ops::Range;

mod atlas;
mod icons;
mod painter;
#[cfg(test)]
mod tests;

pub use atlas::{Atlas, Tile};
pub use icons::Icon;
pub use painter::{Image, Painter};

/// 未预乘的 sRGB 字节和线性透明度。着色器在混合前转成线性预乘。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color(pub [u8; 4]);

impl Color {
    pub const WHITE: Self = Self([255; 4]);
    pub const fn rgb(r: u8, g: u8, b: u8) -> Self {
        Self([r, g, b, 255])
    }
}

/// 保留亚像素位置和视口外的部分。裁剪不改变采样坐标。
#[derive(Debug, Copy, Clone, PartialEq)]
pub struct Rect {
    pub min: [f32; 2],
    pub max: [f32; 2],
}

impl From<Pixels> for Rect {
    fn from(p: Pixels) -> Self {
        Self {
            min: p.min.map(|x| x as f32),
            max: p.max.map(|x| x as f32),
        }
    }
}

impl Rect {
    fn corners(self) -> [[f32; 2]; 4] {
        [
            self.min,
            [self.max[0], self.min[1]],
            self.max,
            [self.min[0], self.max[1]],
        ]
    }
    fn valid(self) -> bool {
        (0..2).all(|i| self.max[i] > self.min[i] && (self.max[i] - self.min[i]).is_finite())
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct PaintStats {
    pub vertices: usize,
    pub batches: usize,
    pub image_batches: usize,
    pub vertex_bytes: usize,
}

struct Batch<'a> {
    clip: Pixels,
    image: Option<&'a Image>,
    vertices: Range<u32>,
}

const STRIDE: usize = 28;
const SOLID: [f32; 2] = [0., 0.];
const UNIT: Rect = Rect {
    min: [0.; 2],
    max: [1.; 2],
};

pub struct DrawList<'a> {
    size: [u32; 2],
    clip: Pixels,
    bytes: Vec<u8>,
    batches: Vec<Batch<'a>>,
}

impl<'a> DrawList<'a> {
    pub fn new(size: [u32; 2]) -> Self {
        Self {
            size,
            clip: Pixels {
                min: [0; 2],
                max: size,
            },
            bytes: Vec::new(),
            batches: Vec::new(),
        }
    }
    pub fn size(&self) -> [u32; 2] {
        self.size
    }
    pub fn stats(&self) -> PaintStats {
        PaintStats {
            vertices: self.bytes.len() / STRIDE,
            batches: self.batches.len(),
            image_batches: self.batches.iter().filter(|b| b.image.is_some()).count(),
            vertex_bytes: self.bytes.len(),
        }
    }
    pub fn clipped(&mut self, rect: Pixels, draw: impl FnOnce(&mut Self)) {
        let previous = self.clip;
        self.clip = rect.intersect(previous);
        if !self.clip.size().contains(&0) {
            draw(self);
        }
        self.clip = previous;
    }
    pub fn rect(&mut self, rect: impl Into<Rect>, color: Color) {
        self.quad(rect.into(), UNIT, SOLID, color, None);
    }
    pub fn triangle(&mut self, points: [[f32; 2]; 3], color: Color) {
        self.append(points, [[0.; 2]; 3], SOLID, color, None);
    }
    /// 圆端线段，宽度以物理像素计。零长度画圆点。
    pub fn line(&mut self, start: [f32; 2], end: [f32; 2], width: f32, color: Color) {
        let [x, y] = [end[0] - start[0], end[1] - start[1]];
        let len = x.hypot(y);
        if !len.is_finite() || !width.is_finite() || width <= 0. {
            return;
        }
        let [u, v] = if len > 0. {
            [x / len, y / len]
        } else {
            [1., 0.]
        };
        let radius = width * 0.5;
        let pad = radius + 0.5;
        let local = Rect {
            min: [-pad, -pad],
            max: [len + pad, pad],
        }
        .corners();
        let points = local.map(|[a, b]| [start[0] + u * a - v * b, start[1] + v * a + u * b]);
        self.append(points, local, [len, radius], color, None);
    }
    /// 直接采样不透明的场景/游戏画面。源纹理的 alpha 可能保存渲染器中间量。
    pub fn viewport(&mut self, rect: impl Into<Rect>, image: &'a Image) {
        self.quad(rect.into(), UNIT, [1., -1.], Color::WHITE, Some(image));
    }
    /// 整数像素检查按纹素读取，不跨越相邻像素插值。
    pub fn pixel_viewport(&mut self, rect: Rect, image: &'a Image) {
        self.quad(rect, UNIT, [2., -1.], Color::WHITE, Some(image));
    }
    fn quad(
        &mut self,
        rect: Rect,
        uv: Rect,
        shape: [f32; 2],
        color: Color,
        image: Option<&'a Image>,
    ) {
        if rect.valid() {
            self.append(rect.corners(), uv.corners(), shape, color, image);
        }
    }

    fn append<const N: usize>(
        &mut self,
        xy: [[f32; 2]; N],
        uv: [[f32; 2]; N],
        shape: [f32; 2],
        color: Color,
        image: Option<&'a Image>,
    ) {
        if color.0[3] == 0
            || self.clip.size().contains(&0)
            || xy.iter().flatten().any(|v| !v.is_finite())
        {
            return;
        }
        if (0..2).any(|i| {
            xy.iter().all(|p| p[i] <= self.clip.min[i] as f32)
                || xy.iter().all(|p| p[i] >= self.clip.max[i] as f32)
        }) {
            return;
        }
        let indices: &[usize] = if N == 3 {
            &[0, 1, 2]
        } else {
            &[0, 1, 2, 0, 2, 3]
        };
        let first = (self.bytes.len() / STRIDE) as u32;
        self.bytes.reserve(indices.len() * STRIDE);
        for &i in indices {
            let pos = [
                xy[i][0] * 2. / self.size[0] as f32 - 1.,
                1. - xy[i][1] * 2. / self.size[1] as f32,
            ];
            for pair in [pos, uv[i], shape] {
                for value in pair {
                    self.bytes.extend_from_slice(&value.to_le_bytes());
                }
            }
            self.bytes.extend_from_slice(&color.0);
        }
        let end = first + indices.len() as u32;
        if let Some(batch) = self.batches.last_mut() {
            let same = match (batch.image, image) {
                (None, None) => true,
                (Some(a), Some(b)) => std::ptr::eq(a, b),
                _ => false,
            };
            if same && batch.clip == self.clip {
                batch.vertices.end = end;
                return;
            }
        }
        self.batches.push(Batch {
            clip: self.clip,
            image,
            vertices: first..end,
        });
    }
}
