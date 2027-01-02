//! Game 显示使用逻辑点，纹理与 HUD 使用渲染像素。矩形沿用 HUD 的 [左，上，宽，高]。
use xgc_world::{UiElement, UiLayout, UiLayoutTree, World};

#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Zoom {
    Fit(u32),
    Pixels(u32),
}

impl Default for Zoom {
    fn default() -> Self {
        Self::Fit(100)
    }
}

#[derive(Default)]
pub struct Pan {
    pub position: Option<[f32; 2]>,
    pub pressed: bool,
    pub held: bool,
}

#[derive(Default)]
pub struct GameView {
    pub zoom: Zoom,
    pub safe: bool,
    offset: [f32; 2],
    drag: Option<([f32; 2], [f32; 2])>,
    layout: UiLayoutTree,
}

pub struct Placement {
    resolution: [u32; 2],
    pub image: [f32; 4],
    pub visible: [f32; 4],
    pub legend: Option<[f32; 4]>,
}

impl Placement {
    /// 视口的显示区域只决定命中。按完整图像换算游戏像素，保证缩放和裁剪不改变指向。
    pub fn move_pointer(&self, input: &mut xgc_host::window::WindowInput, point: Option<[f32; 2]>) {
        input.resize(self.resolution);
        input.move_to(point.and_then(|p| self.pixel(p)));
    }

    pub(crate) fn pixel(&self, [px, py]: [f32; 2]) -> Option<[f32; 2]> {
        let [left, top, w, h] = self.visible;
        let [x, y, iw, ih] = self.image;
        let [rw, rh] = self.resolution.map(|n| n as f32);
        ((left..left + w).contains(&px) && (top..top + h).contains(&py))
            .then(|| [(px - x) * rw / iw, (py - y) * rh / ih])
    }
}

fn clip(a: [f32; 4], b: [f32; 4]) -> Option<[f32; 4]> {
    let x = a[0].max(b[0]);
    let y = a[1].max(b[1]);
    let w = (a[0] + a[2]).min(b[0] + b[2]) - x;
    let h = (a[1] + a[3]).min(b[1] + b[3]) - y;
    (w > 0. && h > 0.).then_some([x, y, w, h])
}

fn contains([x, y, w, h]: [f32; 4], [px, py]: [f32; 2]) -> bool {
    (x..=x + w).contains(&px) && (y..=y + h).contains(&py)
}

impl GameView {
    pub fn cancel_pan(&mut self) {
        self.drag = None;
    }
    pub fn reset_pan(&mut self) {
        self.cancel_pan();
        self.offset = [0.; 2];
    }
    pub fn panning(&self) -> bool {
        self.drag.is_some()
    }

    /// 裁剪只限制绘制和命中。不得把被父区截去的像素挤回当前可见区域。
    pub fn place(
        &mut self,
        area: [f32; 4],
        parent: [f32; 4],
        size: [u32; 2],
        density: f32,
        pan: Pan,
    ) -> Option<Placement> {
        let placement = self.layout_image(area, parent, size, density, pan);
        if placement.is_none() {
            self.cancel_pan();
        }
        placement
    }

    fn layout_image(
        &mut self,
        area: [f32; 4],
        parent: [f32; 4],
        size: [u32; 2],
        density: f32,
        pan: Pan,
    ) -> Option<Placement> {
        let [x, y, w, mut h] = area;
        if !area.into_iter().all(f32::is_finite)
            || w <= 0.
            || h <= 0.
            || size.contains(&0)
            || !density.is_finite()
            || density <= 0.
        {
            return None;
        }
        let [rw, rh] = size.map(|n| n as f32);
        // 优先使用黑边。空间不足时从图像外划出说明行，不能遮住游戏按钮。
        let legend = if self.safe && h >= 60. {
            let fit = (w / rw).min(h / rh);
            let left = (w - rw * fit) * 0.5;
            if matches!(self.zoom, Zoom::Fit(_)) && left >= 99. {
                Some([x + left - 97., y + (h - rh * fit) * 0.5, 95., 57.])
            } else {
                h -= 22.;
                Some([x, y + h, w, 22.])
            }
        } else {
            None
        };
        let bounds = clip([x, y, w, h], parent)?;
        let center = [x + w * 0.5, y + h * 0.5];
        let image = match self.zoom {
            Zoom::Fit(n) => {
                self.reset_pan();
                let scale = (w / rw).min(h / rh) * (n as f32 / 100.);
                let (iw, ih) = (rw * scale, rh * scale);
                [center[0] - iw * 0.5, center[1] - ih * 0.5, iw, ih]
            }
            Zoom::Pixels(n) => {
                let scale = n as f32 / density;
                let extent = [rw * scale, rh * scale];
                if !extent.iter().all(|v| v.is_finite() && *v > 0.) {
                    return None;
                }
                let limit = [
                    ((extent[0] - w) * 0.5).max(0.),
                    ((extent[1] - h) * 0.5).max(0.),
                ];
                if let Some(at) = pan.position.filter(|p| p.iter().all(|v| v.is_finite())) {
                    if pan.pressed
                        && contains(bounds, at)
                        && (0..2)
                            .all(|i| (at[i] - center[i] - self.offset[i]).abs() <= extent[i] * 0.5)
                    {
                        self.drag = Some((at, self.offset));
                    }
                    if let Some((origin, offset)) = self.drag {
                        self.offset = std::array::from_fn(|i| offset[i] + (at[i] - origin[i]));
                    }
                }
                if !pan.held {
                    self.cancel_pan();
                }
                // 奇数尺寸面板也须对齐物理像素边缘。平移不改变渲染尺寸。
                let top: [f32; 2] = std::array::from_fn(|i| {
                    self.offset[i] = self.offset[i].clamp(-limit[i], limit[i]);
                    ((center[i] + self.offset[i] - extent[i] * 0.5) * density).round() / density
                });
                [top[0], top[1], extent[0], extent[1]]
            }
        };
        Some(Placement {
            resolution: size,
            image,
            visible: clip(image, bounds)?,
            legend: legend.and_then(|r| clip(r, parent)),
        })
    }

    pub fn safe_area(size: [u32; 2]) -> [f32; 4] {
        let [w, h] = size.map(|n| n as f32);
        let [mx, my] = [w, h].map(|n| (n * 0.05).round());
        [mx, my, w - 2. * mx, h - 2. * my]
    }

    /// 只标记裁剪后仍在画布内、实际可见的文本或交互元素。
    pub fn inspect_safe_area(
        &mut self,
        world: &World,
        size: [u32; 2],
        mut mark: impl FnMut([f32; 4]),
    ) -> usize {
        let extent = size.map(|n| n as f32);
        let [w, h] = extent;
        let safe = Self::safe_area(size);
        let mut count = 0;
        self.layout.resolve(world, extent);
        for (key, layout) in self.layout.resolved() {
            if !layout.visible || !world.has::<UiLayout>(key) {
                continue;
            }
            let Some(e) = world.get::<UiElement>(key) else {
                continue;
            };
            if !e.interactable && e.text.is_empty() {
                continue;
            }
            let Some(r) = clip(layout.rect, layout.clip).and_then(|r| clip(r, [0., 0., w, h]))
            else {
                continue;
            };
            if !contains(safe, [r[0], r[1]]) || !contains(safe, [r[0] + r[2], r[1] + r[3]]) {
                mark(r);
                count += 1;
            }
        }
        count
    }
}
