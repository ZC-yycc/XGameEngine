//! 布局直接保存在控件树上。测量沿父链失效，排列按子树实际约束传播。
use super::{Change, WidgetId, WidgetTree};
use crate::Container;

mod arrange;
mod geometry;
pub mod list;
mod measure;
pub use geometry::*;
pub use measure::Measure;

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Damage {
    pub text: bool,
    pub layout: bool,
    pub paint: bool,
    pub hit: bool,
}

impl Damage {
    pub const PAINT: Self = Self {
        text: false,
        layout: false,
        paint: true,
        hit: false,
    };
    pub const HIT: Self = Self {
        hit: true,
        ..Self::PAINT
    };
    pub const LAYOUT: Self = Self {
        layout: true,
        ..Self::HIT
    };
    pub const TEXT: Self = Self {
        text: true,
        ..Self::LAYOUT
    };

    pub(super) fn merge(&mut self, other: Self) {
        self.text |= other.text;
        self.layout |= other.layout;
        self.paint |= other.paint;
        self.hit |= other.hit;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Update {
    pub widget: WidgetId,
    pub damage: Damage,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct LayoutStats {
    pub text_runs: usize,
    pub measured: usize,
    pub arranged: usize,
}

#[derive(Clone, Copy, PartialEq)]
struct View {
    size: [u32; 2],
    scale: f64,
    theme: Theme,
}

#[derive(Default)]
pub(super) struct State {
    view: Option<View>,
    pointer: Option<[u32; 2]>,
    hover: Option<Hit>,
}

#[derive(Clone, Copy, PartialEq)]
struct Placement {
    bounds: Bounds,
    clip: Pixels,
}

#[derive(Default)]
pub(super) struct Cache {
    spec: LayoutSpec,
    desired: [f64; 2],
    input: Option<Placement>,
    output: Geometry,
    measure_dirty: bool,
    arrange_dirty: bool,
}

impl Cache {
    pub(super) fn relocate(&mut self) {
        self.input = None;
        self.measure_dirty = true;
        self.arrange_dirty = true;
    }

    pub(super) fn has_room(&self, count: usize) -> bool {
        !matches!(self.spec.flow, Flow::Split { .. }) || count < 2
    }
}

impl WidgetTree {
    pub fn layout_spec(&self, id: WidgetId) -> Result<LayoutSpec, String> {
        Ok(self.node(id)?.layout.spec)
    }

    pub fn set_layout(&mut self, id: WidgetId, spec: LayoutSpec) -> Result<bool, String> {
        let node = self.node_mut(id)?;
        if !spec.valid() {
            return Err("Invalid layout dimensions, weights or split ratio.".into());
        }
        if matches!(spec.flow, Flow::Split { .. }) && node.children.len() > 2 {
            return Err("A split accepts at most two children.".into());
        }
        if !node.properties.accepts_children()
            && (spec.scroll != [false; 2] || spec.flow != Flow::Column)
        {
            return Err("Only containers can arrange or scroll children.".into());
        }
        if node.layout.spec == spec {
            return Ok(false);
        }
        node.layout.spec = spec;
        self.invalidate(id, Damage::LAYOUT, true);
        Ok(true)
    }

    pub(super) fn input_scale(&self) -> f32 {
        self.layout.view.map_or(1., |v| v.scale as f32)
    }

    fn ready(&self) -> bool {
        self.layout.view.is_some() && !self.node(self.root).unwrap().layout.arrange_dirty
    }

    /// 尺寸或层次尚未重新排列时拒绝返回旧边界。
    pub fn geometry(&self, id: WidgetId) -> Option<&Geometry> {
        if !self.ready() {
            return None;
        }
        Some(&self.node(id).ok()?.layout.output)
    }

    pub fn desired_size(&self, id: WidgetId) -> Option<[f64; 2]> {
        if !self.ready() {
            return None;
        }
        Some(self.node(id).ok()?.layout.desired)
    }

    pub fn view_metrics(&self) -> Option<([u32; 2], f64, Theme)> {
        self.layout.view.map(|v| (v.size, v.scale, v.theme))
    }
    pub fn hit_test(&self, point: [u32; 2]) -> Option<Hit> {
        if !self.ready() {
            return None;
        }
        if let Some(menu) = self.menu_layout() {
            return menu.item(point).map(|i| Hit {
                widget: menu.owner,
                part: Part::MenuItem(i),
            });
        }
        let mut widget = self.popup().unwrap_or(self.root);
        let mut node = self.node(widget).ok()?;
        if !node.layout.output.visible.contains(point) {
            return None;
        }
        loop {
            let part = node.layout.output.part(point);
            if part == Part::Body && node.layout.output.content.contains(point) {
                if let Some((&child, next)) = node.children.iter().rev().find_map(|id| {
                    let child = self.node(*id).ok()?;
                    (child.layout.output.visible.contains(point) && child.properties.interactive())
                        .then_some((id, child))
                }) {
                    widget = child;
                    node = next;
                    continue;
                }
            }
            return Some(Hit { widget, part });
        }
    }

    pub(super) fn refresh_hover(&mut self) {
        self.update_hover(self.layout.pointer);
    }

    pub fn hovered(&self) -> Option<Hit> {
        if self.ready() {
            self.layout.hover
        } else {
            None
        }
    }

    /// 指针离开窗口时传 None。滚动、禁用或重排后也会重算静止指针的命中。
    pub fn update_hover(&mut self, point: Option<[u32; 2]>) -> Option<Hit> {
        self.layout.pointer = point;
        let hit = point.and_then(|p| self.hit_test(p));
        let previous = self.layout.hover;
        if hit != previous {
            self.layout.hover = hit;
            for item in [previous, hit].into_iter().flatten() {
                if self.index(item.widget).is_ok() {
                    self.queue(item.widget, Damage::PAINT);
                }
            }
        }
        hit
    }

    pub fn scroll_to(&mut self, id: WidgetId, offset: [f64; 2]) -> Result<bool, String> {
        if !offset.iter().all(|v| v.is_finite()) {
            return Err("Invalid scroll position.".into());
        }
        let spec = self.layout_spec(id)?;
        if !spec.scroll.iter().any(|v| *v) {
            return Err("This container is not scrollable.".into());
        }
        let cache = &mut self.node_mut(id)?.layout;
        let next = std::array::from_fn(|i| offset[i].clamp(0., cache.output.max_scroll[i]));
        if cache.output.offset == next {
            return Ok(false);
        }
        cache.output.offset = next;
        self.invalidate(id, Damage::LAYOUT, false);
        Ok(true)
    }

    /// 按完整轨道换算物理拖动距离，祖先裁剪不会改变滚动速度。
    pub fn drag_thumb(&mut self, id: WidgetId, axis: Axis, delta: f64) -> Result<bool, String> {
        if !delta.is_finite() {
            return Err("Invalid drag distance.".into());
        }
        let Some(geometry) = self.geometry(id) else {
            return Err("Arrange the window before dragging.".into());
        };
        let i = axis as usize;
        if geometry.bars[i].is_none() {
            return Ok(false);
        }
        let view = self.layout.view.unwrap();
        let (_, padding) = self.spacing(id);
        let length = geometry
            .bounds
            .inset(padding, gutters(self.layout_spec(id)?, view.theme))
            .size()[i];
        let range = geometry.max_scroll[i];
        let mut offset = geometry.offset;
        offset[i] = drag_offset(offset[i], delta, length, range, view);
        self.scroll_to(id, offset)
    }

    /// 使用物理像素增量，分隔比例随父窗口尺寸保留。
    pub fn drag_divider(&mut self, id: WidgetId, delta: f64) -> Result<bool, String> {
        let mut spec = self.layout_spec(id)?;
        let Flow::Split { axis, ratio } = spec.flow else {
            return Err("Expected a split container.".into());
        };
        let Some(geometry) = self.geometry(id) else {
            return Err("Arrange the window before dragging.".into());
        };
        if !delta.is_finite() {
            return Err("Invalid drag distance.".into());
        }
        if geometry.divider.is_none() {
            return Ok(false);
        }
        let view = self.layout.view.unwrap();
        let (_, padding) = self.spacing(id);
        let room = geometry
            .bounds
            .inset(padding, gutters(spec, view.theme))
            .size()[axis as usize]
            - view.theme.divider;
        if room <= 0. {
            return Ok(false);
        }
        spec.flow = Flow::Split {
            axis,
            ratio: (ratio + delta / (room * view.scale)).clamp(0., 1.),
        };
        if self.layout_spec(id)? == spec {
            return Ok(false);
        }
        self.node_mut(id)?.layout.spec = spec;
        self.invalidate(id, Damage::LAYOUT, false);
        Ok(true)
    }

    fn spacing(&self, id: WidgetId) -> (f64, f64) {
        self.get::<Container>(id)
            .map_or((0., 0.), |c| (c.gap.into(), c.padding.into()))
    }

    pub(super) fn changed(&mut self, id: WidgetId, change: Change<'_>) {
        let damage = match change {
            Change::Children | Change::Moved => Damage::LAYOUT,
            Change::Property(_) | Change::Method(_) => {
                self.node(id).unwrap().properties.damage(change)
            }
        };
        self.invalidate(id, damage, damage.layout);
    }

    fn invalidate(&mut self, id: WidgetId, damage: Damage, measure: bool) {
        self.queue(id, damage);
        if damage.layout {
            let mut cursor = Some(id);
            while let Some(next) = cursor {
                let node = self.node_mut(next).unwrap();
                if node.layout.arrange_dirty && (!measure || node.layout.measure_dirty) {
                    break;
                }
                node.layout.measure_dirty |= measure;
                node.layout.arrange_dirty = true;
                cursor = node.parent;
            }
        } else if damage.hit && self.layout.pointer.is_some() && self.ready() {
            self.update_hover(self.layout.pointer);
        }
    }

    /// 测量回调接收物理字号并返回物理宽高。布局仅在字体或内容改变时请求字形度量。
    pub fn layout(
        &mut self,
        size: [u32; 2],
        scale: f64,
        theme: Theme,
        text: &mut dyn FnMut(&str, f64) -> [f64; 2],
    ) -> Result<LayoutStats, String> {
        if !theme.valid()
            || !scale.is_finite()
            || scale <= 0.
            || !(theme.font_size * scale).is_finite()
            || !size.iter().all(|n| (*n as f64 / scale).is_finite())
        {
            return Err("Invalid theme metrics or display scale.".into());
        }
        let view = View { size, scale, theme };
        let previous = self.layout.view;
        let refresh = previous.is_none_or(|v| v.theme != theme || v.scale != scale);
        let mut stats = LayoutStats::default();
        if previous == Some(view) && self.ready() {
            return Ok(stats);
        }
        self.layout.view = None;
        self.measure_tree(view, refresh, text, &mut stats)?;
        self.arrange_tree(view, refresh, &mut stats);
        self.layout.view = Some(view);
        self.update_hover(self.layout.pointer);
        Ok(stats)
    }
}

fn drag_offset(start: f64, delta: f64, length: f64, range: f64, view: View) -> f64 {
    let travel = length - thumb_length(length, range, view.theme);
    if travel <= 0. {
        start
    } else {
        (start + delta / (travel * view.scale) * range).clamp(0., range)
    }
}

fn thumb_length(length: f64, range: f64, theme: Theme) -> f64 {
    (length * (length / (length + range))).clamp(theme.min_thumb.min(length), length)
}

fn gutters(spec: LayoutSpec, theme: Theme) -> [f64; 2] {
    [spec.scroll[1], spec.scroll[0]].map(|v| if v { theme.scrollbar } else { 0. })
}
