use crate::draw::{Color, Icon};

/// 所有颜色均为 sRGB。面板只选择用途，交互色来自窗口主题。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub canvas: Color,
    pub panel: Color,
    pub heading: Color,
    pub field: Color,
    pub button: Color,
    pub border: Color,
    pub hover: Color,
    pub pressed: Color,
    pub active: Color,
    pub focus: Color,
    pub ink: Color,
    pub muted: Color,
    pub disabled: Color,
    pub error: Color,
    pub accent: Color,
    pub grip: Color,
}

impl Default for Palette {
    fn default() -> Self {
        let rgb = Color::rgb;
        Self {
            canvas: rgb(18, 21, 26),
            panel: rgb(31, 35, 42),
            heading: rgb(39, 44, 53),
            field: rgb(22, 26, 32),
            button: rgb(48, 55, 67),
            border: rgb(67, 76, 90),
            hover: rgb(54, 65, 80),
            pressed: rgb(54, 90, 127),
            active: rgb(37, 76, 117),
            focus: rgb(121, 190, 255),
            ink: rgb(232, 237, 244),
            muted: rgb(165, 178, 196),
            disabled: rgb(125, 138, 155),
            error: rgb(255, 145, 133),
            accent: rgb(94, 168, 255),
            grip: rgb(85, 97, 116),
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
pub enum Face {
    #[default]
    Normal,
    Panel,
    Heading,
    Muted,
    Error,
    Title,
    Column,
    Empty,
}

#[derive(Clone, Copy, Default)]
pub struct Look<'a> {
    pub face: Face,
    pub icon: Option<Icon>,
    pub selected: bool,
    /// 已排序的列标题显示方向，未排序时留空。
    pub descending: Option<bool>,
    /// 表格各列的逻辑宽度，末列自动填充剩余区域。
    pub columns: &'a [f64],
    /// 由宿主按可见像素尺寸提供，跟随控件层序合成，子控件和弹层仍在前面。
    pub viewport: Option<&'a crate::draw::Image>,
}
