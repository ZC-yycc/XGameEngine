//! 布局使用逻辑单位，裁剪和指针共用绝对物理边界。右边与下边不属于矩形。
use crate::WidgetId;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Axis {
    Horizontal,
    Vertical,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Flow {
    Row,
    #[default]
    Column,
    Stack,
    /// 分隔前一侧在扣除分隔条后的比例。
    Split {
        axis: Axis,
        ratio: f64,
    },
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub enum Length {
    /// 主轴取所需尺寸，交叉轴拉伸。
    #[default]
    Auto,
    Fixed(f64),
    /// 按权重分配主轴余量。
    Fill(f64),
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct LayoutSpec {
    pub width: Length,
    pub height: Length,
    pub flow: Flow,
    /// 分别允许横向和纵向滚动。启用时为滚动条保留固定空间。
    pub scroll: [bool; 2],
}

impl LayoutSpec {
    pub(super) fn valid(self) -> bool {
        let valid = |length| match length {
            Length::Auto => true,
            Length::Fixed(v) => v.is_finite() && (0.0..=f32::MAX as f64).contains(&v),
            Length::Fill(v) => v.is_finite() && v > 0.0 && v <= f32::MAX as f64,
        };
        valid(self.width)
            && valid(self.height)
            && match self.flow {
                Flow::Split { ratio, .. } => (0.0..=1.0).contains(&ratio),
                _ => true,
            }
    }

    pub(super) fn length(self, axis: usize) -> Length {
        [self.width, self.height][axis]
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Theme {
    pub colors: crate::visual::Palette,
    pub font_size: f64,
    pub indent: f64,
    pub control_height: f64,
    pub text_padding: f64,
    pub number_width: f64,
    pub divider: f64,
    pub scrollbar: f64,
    pub min_thumb: f64,
    /// 更换字体、字距或测量器时同步更新。
    pub font_revision: u64,
}

impl Default for Theme {
    fn default() -> Self {
        Self {
            colors: Default::default(),
            font_size: 14.,
            indent: 18.,
            control_height: 26.,
            text_padding: 8.,
            number_width: 88.,
            divider: 6.,
            scrollbar: 12.,
            min_thumb: 20.,
            font_revision: 0,
        }
    }
}

impl Theme {
    pub(super) fn valid(self) -> bool {
        [
            self.indent,
            self.font_size,
            self.control_height,
            self.number_width,
            self.divider,
            self.scrollbar,
            self.min_thumb,
        ]
        .into_iter()
        .all(|v| v.is_finite() && v > 0. && v <= f32::MAX as f64)
            && (0.0..=f32::MAX as f64).contains(&self.text_padding)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Bounds {
    pub min: [f64; 2],
    pub max: [f64; 2],
}

impl Bounds {
    pub fn size(self) -> [f64; 2] {
        std::array::from_fn(|i| (self.max[i] - self.min[i]).max(0.))
    }

    pub(super) fn pixels(self, scale: f64) -> Pixels {
        let snap = |value: f64| (value * scale).round() as u32;
        Pixels {
            min: self.min.map(snap),
            max: self.max.map(snap),
        }
    }

    pub(super) fn inset(self, padding: f64, gutters: [f64; 2]) -> Self {
        let min = std::array::from_fn(|i| (self.min[i] + padding).min(self.max[i]));
        let max = std::array::from_fn(|i| (self.max[i] - padding - gutters[i]).max(min[i]));
        Self { min, max }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Pixels {
    pub min: [u32; 2],
    pub max: [u32; 2],
}

impl Pixels {
    pub fn size(self) -> [u32; 2] {
        std::array::from_fn(|i| self.max[i].saturating_sub(self.min[i]))
    }

    pub fn contains(self, point: [u32; 2]) -> bool {
        (0..2).all(|i| self.min[i] <= point[i] && point[i] < self.max[i])
    }

    pub(crate) fn intersect(self, clip: Self) -> Self {
        let min = std::array::from_fn(|i| self.min[i].clamp(clip.min[i], clip.max[i]));
        let max = std::array::from_fn(|i| self.max[i].clamp(min[i], clip.max[i]));
        Self { min, max }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Scrollbar {
    pub track: Pixels,
    pub thumb: Pixels,
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Geometry {
    /// 原始逻辑位置可以在视口外。visible 和 content 已与所有祖先的裁剪相交。
    pub bounds: Bounds,
    pub visible: Pixels,
    pub content: Pixels,
    pub offset: [f64; 2],
    pub max_scroll: [f64; 2],
    pub divider: Option<Pixels>,
    pub bars: [Option<Scrollbar>; 2],
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Part {
    MenuItem(usize),
    Body,
    Divider,
    Track(Axis),
    Thumb(Axis),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Hit {
    pub widget: WidgetId,
    pub part: Part,
}

impl Geometry {
    pub(super) fn part(&self, point: [u32; 2]) -> Part {
        if self.divider.is_some_and(|d| d.contains(point)) {
            return Part::Divider;
        }
        for axis in [Axis::Horizontal, Axis::Vertical] {
            if let Some(bar) = self.bars[axis as usize] {
                if bar.thumb.contains(point) {
                    return Part::Thumb(axis);
                }
                if bar.track.contains(point) {
                    return Part::Track(axis);
                }
            }
        }
        Part::Body
    }
}
