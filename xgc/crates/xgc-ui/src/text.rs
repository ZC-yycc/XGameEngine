//! 编辑器文字排版。调用方安装字面，字形、光标和测量共用同一次整形结果。
use ab_glyph::{Font, FontRef};
use std::{
    ops::Range,
    sync::{Arc, OnceLock},
};

mod raster;
mod shape;
pub use raster::{GlyphCache, GlyphStats};

/// 仅在随包字面缺字时查询。字节由安装方长期持有。
pub type LoadFont = fn() -> Option<&'static [u8]>;

struct Face {
    outlines: FontRef<'static>,
    shaping: rustybuzz::Face<'static>,
}

impl Face {
    fn parse(bytes: &'static [u8]) -> Option<Self> {
        let outlines = FontRef::try_from_slice(bytes).ok()?;
        let shaping = rustybuzz::Face::from_slice(bytes, 0)?;
        (outlines.height_unscaled() > 0.).then_some(Self { outlines, shaping })
    }
    fn scale(&self, px: f32) -> f32 {
        px / self.shaping.units_per_em() as f32
    }
    fn supports(&self, s: &str) -> bool {
        s.chars()
            .all(|c| ignorable(c) || self.outlines.glyph_id(c).0 != 0)
    }
}

fn ignorable(c: char) -> bool {
    matches!(c,'\u{061c}'|'\u{200b}'..='\u{200f}'|'\u{202a}'..='\u{202e}'|'\u{2060}'..='\u{206f}'|'\u{fe00}'..='\u{fe0f}'|'\u{feff}'|'\u{e0100}'..='\u{e01ef}')
}

struct LazyFace {
    load: LoadFont,
    face: OnceLock<Option<Face>>,
}

pub struct Fonts {
    id: Arc<()>,
    bundled: [Face; 3],
    system: Vec<LazyFace>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Style {
    Ui,
    Code,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Coverage {
    Primary,
    Bundled,
    System,
    Missing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct GlyphKey {
    face: usize,
    id: u16,
    px64: u32,
}

struct Placed {
    key: GlyphKey,
    at: [f32; 2],
}

struct Cell {
    bytes: Range<usize>,
    // 逻辑起止位置。自右向左的字素起点在终点右侧。
    from: f32,
    to: f32,
}

struct Line {
    start: usize,
    cells: Vec<Cell>,
}

/// 位置和尺寸均为物理像素，字符串下标为原文 UTF-8 字节偏移。
pub struct TextLayout {
    fonts: Arc<()>,
    size: [f32; 2],
    line_height: f32,
    lines: Vec<Line>,
    glyphs: Vec<Placed>,
    missing: Vec<Range<usize>>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Caret {
    pub byte: usize,
    pub position: [f32; 2],
    pub height: f32,
}

impl TextLayout {
    pub fn size(&self) -> [f32; 2] {
        self.size
    }
    pub fn glyph_count(&self) -> usize {
        self.glyphs.len()
    }
    pub fn missing(&self) -> &[Range<usize>] {
        &self.missing
    }

    fn stop(&self, row: usize, byte: usize, x: f32) -> Caret {
        Caret {
            byte,
            position: [x, row as f32 * self.line_height],
            height: self.line_height,
        }
    }

    /// 只接受完整字素的边界。双向交界处优先取后一个逻辑字素的起点。
    pub fn caret(&self, byte: usize) -> Option<Caret> {
        let row = self
            .lines
            .partition_point(|l| l.start <= byte)
            .checked_sub(1)?;
        let line = &self.lines[row];
        let mut end = None;
        for c in &line.cells {
            if c.bytes.start == byte {
                return Some(self.stop(row, byte, c.from));
            }
            if c.bytes.end == byte {
                end = Some(self.stop(row, byte, c.to));
            }
        }
        end.or_else(|| (byte == line.start).then(|| self.stop(row, byte, 0.)))
    }

    /// 输入相对于文字左上角。沿视觉顺序查找最近的插入点。
    pub fn hit(&self, point: [f32; 2]) -> Option<Caret> {
        if !point.iter().all(|x| x.is_finite()) {
            return None;
        }
        let row = ((point[1] / self.line_height).floor() as usize).min(self.lines.len() - 1);
        let line = &self.lines[row];
        if line.cells.is_empty() {
            return Some(self.stop(row, line.start, 0.));
        }
        let i = line.cells.partition_point(|c| c.from.max(c.to) <= point[0]);
        let c = &line.cells[i.min(line.cells.len() - 1)];
        if (point[0] - c.from).abs() <= (point[0] - c.to).abs() {
            Some(self.stop(row, c.bytes.start, c.from))
        } else {
            Some(self.stop(row, c.bytes.end, c.to))
        }
    }
}

impl Fonts {
    /// 安装界面、等宽与随包补充字体。系统候选延迟到真正缺字时解析。
    pub fn new(
        ui: &'static [u8],
        code: &'static [u8],
        fallback: &'static [u8],
        loaders: &[LoadFont],
    ) -> Result<Self, String> {
        let parse = |data| Face::parse(data).ok_or("Cannot load a bundled editor font.");
        let bundled = [parse(ui)?, parse(code)?, parse(fallback)?];
        if !bundled[0].supports(" \u{fffd}")
            || !bundled[1].shaping.is_monospaced()
            || !bundled[1].supports(" M")
        {
            return Err("The editor needs a replacement glyph and a fixed-width code font.".into());
        }
        let system = loaders
            .iter()
            .map(|&load| LazyFace {
                load,
                face: OnceLock::new(),
            })
            .collect();
        Ok(Self {
            id: Arc::new(()),
            bundled,
            system,
        })
    }

    fn face(&self, index: usize) -> Option<&Face> {
        if index < self.bundled.len() {
            return Some(&self.bundled[index]);
        }
        let lazy = self.system.get(index - self.bundled.len())?;
        lazy.face
            .get_or_init(|| (lazy.load)().and_then(Face::parse))
            .as_ref()
    }

    pub fn system_queries(&self) -> usize {
        self.system
            .iter()
            .filter(|l| l.face.get().is_some())
            .count()
    }

    fn choose(&self, style: Style, cluster: &str) -> (usize, Coverage) {
        let primary = usize::from(style == Style::Code);
        if cluster == "\t" || self.bundled[primary].supports(cluster) {
            return (primary, Coverage::Primary);
        }
        for index in [2, 1 - primary] {
            if self.bundled[index].supports(cluster) {
                return (index, Coverage::Bundled);
            }
        }
        for index in self.bundled.len()..self.bundled.len() + self.system.len() {
            if self.face(index).is_some_and(|face| face.supports(cluster)) {
                return (index, Coverage::System);
            }
        }
        (0, Coverage::Missing)
    }

    pub fn coverage(&self, style: Style, grapheme: &str) -> Coverage {
        self.choose(style, grapheme).1
    }

    /// 供控件树的单行测量回调使用。无效度量沿用布局器的拒绝路径。
    pub fn measure(&self, text: &str, px: f64) -> [f64; 2] {
        self.layout(text, px as f32, Style::Ui)
            .map_or([f64::NAN; 2], |t| t.size().map(f64::from))
    }
}
