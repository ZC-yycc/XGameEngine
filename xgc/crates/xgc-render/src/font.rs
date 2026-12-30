//! 真字体文本：`ab_glyph` 光栅化 + shelf 字形图集 + 逐字形四边形。
//!
//! 使用 `ab_glyph`，系统字体逐字缺失时与设置菜单共用内置字库。
//! 排版只支持短文本的换行、对齐和等宽推进，不做复杂文字整形。
//!
//! 图集只保存单通道覆盖率，绘制时乘文本透明度。

use std::collections::HashMap;

use ab_glyph::{Font, FontRef, PxScale, ScaleFont};

mod system;
use system::Family;

/// 仅收录随引擎交付的界面和示例所需字形。更新方法见 tools/subset-font.py。
pub static UI_FALLBACK: &[u8] = include_bytes!("../fonts/XGCUIFallback.otf");

/// 体检区分随包可用、仅本机可见和无法绘制三种情况。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GlyphCoverage {
    Bundled,
    SystemOnly,
    Missing,
}

/// 中文字体候选。
const FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\msyh.ttc",
    r"C:\Windows\Fonts\Deng.ttf",
    r"C:\Windows\Fonts\simhei.ttf",
    r"C:\Windows\Fonts\simsun.ttc",
    "/System/Library/Fonts/PingFang.ttc",
    "/System/Library/Fonts/STHeiti Medium.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/wqy/wqy-microhei.ttc",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
];

/// 粗体缺失时退回常规字重。
const BOLD_FONT_CANDIDATES: &[&str] = &[
    r"C:\Windows\Fonts\msyhbd.ttc",
    r"C:\Windows\Fonts\Dengb.ttf",
    r"C:\Windows\Fonts\simhei.ttf",
    "/System/Library/Fonts/PingFang.ttc",
    "/usr/share/fonts/truetype/noto/NotoSansCJK-Bold.ttc",
    "/usr/share/fonts/truetype/dejavu/DejaVuSans-Bold.ttf",
];

const KOREAN: &[&str] = &[
    r"C:\Windows\Fonts\malgun.ttf",
    "/System/Library/Fonts/AppleSDGothicNeo.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
    "/usr/share/fonts/truetype/nanum/NanumGothic.ttf",
];
const KOREAN_BOLD: &[&str] = &[
    r"C:\Windows\Fonts\malgunbd.ttf",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Bold.ttc",
    "/usr/share/fonts/truetype/nanum/NanumGothicBold.ttf",
];
const JAPANESE: &[&str] = &[
    r"C:\Windows\Fonts\YuGothR.ttc",
    r"C:\Windows\Fonts\meiryo.ttc",
    "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
];
const JAPANESE_BOLD: &[&str] = &[
    r"C:\Windows\Fonts\YuGothB.ttc",
    r"C:\Windows\Fonts\meiryob.ttc",
    "/System/Library/Fonts/ヒラギノ角ゴシック W6.ttc",
];

/// 所有视口共享只读字面。贴图、缓存和字形位置仍由各自的图集管理。
struct Faces {
    regular: Vec<Family>,
    bold: Vec<Family>,
    bundled: FontRef<'static>,
}
impl Faces {
    fn system() -> Option<&'static Self> {
        static FACES: std::sync::OnceLock<Option<Faces>> = std::sync::OnceLock::new();
        FACES
            .get_or_init(|| {
                let regular = [
                    FONT_CANDIDATES,
                    KOREAN,
                    JAPANESE,
                    &[r"C:\Windows\Fonts\segoeui.ttf"],
                ]
                .into_iter()
                .map(Family::new)
                .collect::<Vec<_>>();
                let bold = [
                    BOLD_FONT_CANDIDATES,
                    KOREAN_BOLD,
                    JAPANESE_BOLD,
                    &[r"C:\Windows\Fonts\segoeuib.ttf"],
                ]
                .into_iter()
                .map(Family::new)
                .collect();
                Self::assemble(regular, bold)
            })
            .as_ref()
    }

    fn assemble(regular: Vec<Family>, bold: Vec<Family>) -> Option<Self> {
        Some(Self {
            regular,
            bold,
            bundled: FontRef::try_from_slice(UI_FALLBACK).ok()?,
        })
    }

    fn primary(&'static self) -> &'static FontRef<'static> {
        self.regular
            .iter()
            .find_map(Family::get)
            .unwrap_or(&self.bundled)
    }

    fn find(&'static self, ch: char, bold: bool) -> Option<&'static FontRef<'static>> {
        self.bold
            .iter()
            .take(if bold { self.bold.len() } else { 0 })
            .chain(self.regular.iter())
            .filter_map(Family::get)
            .chain([&self.bundled])
            .find(|font| font.glyph_id(ch).0 != 0)
    }
}

const ATLAS_MAX: u32 = 2048;
const ATLAS_MIN: u32 = 1024;
const GLYPH_PAD: u32 = 1;

/// 一个字形在屏幕上的落位（像素坐标，左上原点）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphQuad {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    /// 图集 uv：`[u0, v0, u1, v1]`
    pub uv: [f32; 4],
}

#[derive(Clone, Copy, Debug)]
struct GlyphSlot {
    uv: [f32; 4],
    width: f32,
    height: f32,
    left: f32,
    top: f32,
    advance: f32,
}

/// 字体 + 字形图集。
pub struct FontAtlas {
    faces: &'static Faces,
    size: u32,
    pixels: Vec<u8>,
    cursor_x: u32,
    cursor_y: u32,
    row_height: u32,
    cache: HashMap<(char, u32, bool), GlyphSlot>,
    // 左上与右下（不含）。单通道覆盖率在同一批内合并上传。
    dirty: Option<[u32; 4]>,
}

impl FontAtlas {
    /// 按候选顺序加载系统字体和内置字库。内置字库损坏时返回 `None`。
    pub fn load() -> Option<Self> {
        Some(Self::with_faces(Faces::system()?))
    }

    fn with_faces(faces: &'static Faces) -> Self {
        let size = ATLAS_MIN;
        Self {
            faces,
            size,
            pixels: vec![0; (size * size) as usize],
            cursor_x: 0,
            cursor_y: 0,
            row_height: 0,
            cache: HashMap::new(),
            dirty: None,
        }
    }

    pub fn size(&self) -> u32 {
        self.size
    }

    pub fn pixels(&self) -> &[u8] {
        &self.pixels
    }

    pub(crate) fn take_dirty(&mut self) -> Option<[u32; 4]> {
        self.dirty.take()
    }

    /// 行高以像素为单位，取 ascent - descent + line_gap。
    pub fn line_height(&self, size_px: f32) -> f32 {
        let scaled = self.faces.primary().as_scaled(PxScale::from(size_px));
        (scaled.ascent() - scaled.descent() + scaled.line_gap()).max(1.0)
    }

    /// 把 UTF-8 文本排进 `origin` 为左上角、`rect_size` 为内容框的区域。
    ///
    /// `align` / `valign` 取值与 `ui.element` 的字符串一致（left/center/right、
    /// top/middle/bottom）。`wrap_width = None` 表示不换行。
    #[allow(clippy::too_many_arguments)]
    pub fn layout(
        &mut self,
        text: &str,
        size_px: f32,
        origin: [f32; 2],
        rect_size: [f32; 2],
        wrap_width: Option<f32>,
        align: &str,
        valign: &str,
        bold: bool,
    ) -> Vec<GlyphQuad> {
        let mut quads = Vec::new();
        self.visit(
            text,
            size_px,
            origin,
            rect_size,
            wrap_width,
            align,
            valign,
            bold,
            |_, glyph| quads.extend(glyph),
        );
        quads
    }

    /// 逐个交付字形。换页前先送出 None，允许提交仍依赖当前像素和 UV 的批次。
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn visit(
        &mut self,
        text: &str,
        size_px: f32,
        origin: [f32; 2],
        rect_size: [f32; 2],
        wrap_width: Option<f32>,
        align: &str,
        valign: &str,
        bold: bool,
        mut emit: impl FnMut(&mut Self, Option<GlyphQuad>),
    ) {
        let mut lines: Vec<Vec<char>> = Vec::new();
        for hard in text.split('\n') {
            if let Some(width) = wrap_width {
                lines.extend(wrap_line(hard, width, &|ch| {
                    self.advance(ch, size_px, bold)
                }));
            } else {
                lines.push(hard.chars().collect());
            }
        }
        if lines.is_empty() {
            return;
        }
        let line_height = self.line_height(size_px);
        let ascent = self
            .faces
            .primary()
            .as_scaled(PxScale::from(size_px))
            .ascent();
        let total_height = line_height * lines.len() as f32;
        let block_top = match valign {
            "bottom" => rect_size[1] - total_height,
            "top" => 0.0,
            _ => (rect_size[1] - total_height) * 0.5,
        }
        .max(0.0);

        for (row, line) in lines.iter().enumerate() {
            let line_width: f32 = line
                .iter()
                .map(|ch| self.advance(*ch, size_px, bold))
                .sum::<f32>();
            let mut pen_x = match align {
                "center" => (rect_size[0] - line_width) * 0.5,
                "right" => rect_size[0] - line_width,
                _ => 0.0,
            }
            .max(0.0);
            let baseline = origin[1] + block_top + row as f32 * line_height + ascent;
            let mut previous: Option<(&FontRef<'_>, ab_glyph::GlyphId)> = None;
            for ch in line {
                let face = self.face(*ch, bold);
                let id = face.glyph_id(*ch);
                // 字形编号只在同一个字面内有意义。
                if let Some((last, prev)) = previous {
                    if std::ptr::eq(last, face) {
                        pen_x += face.as_scaled(PxScale::from(size_px)).kern(prev, id);
                    }
                }
                let slot = match self.glyph(*ch, size_px, bold, |page| emit(page, None)) {
                    Some(slot) => slot,
                    None => {
                        pen_x += self.advance(*ch, size_px, bold);
                        previous = None;
                        continue;
                    }
                };
                if slot.width > 0.0 && slot.height > 0.0 {
                    // 字形位图是 1:1 光栅化的：落点吸到整数像素，线性采样才不会
                    // 把每个字形糊成两份。
                    emit(
                        self,
                        Some(GlyphQuad {
                            x: (origin[0] + pen_x + slot.left).round(),
                            y: (baseline + slot.top).round(),
                            width: slot.width,
                            height: slot.height,
                            uv: slot.uv,
                        }),
                    );
                }
                pen_x += slot.advance;
                previous = Some((face, id));
            }
        }
    }

    /// 粗体字面是否可用。不可用时退回常规字重。
    pub fn has_bold(&self) -> bool {
        self.faces.bold.iter().any(|family| family.get().is_some())
    }

    /// 粗体可以回退到常规字面，只有粗体能画出的字符不满足常规要求。
    pub fn coverage(ch: char) -> GlyphCoverage {
        let Some(faces) = Faces::system() else {
            return GlyphCoverage::Missing;
        };
        if ch.is_whitespace() || faces.bundled.glyph_id(ch).0 != 0 {
            GlyphCoverage::Bundled
        } else if faces.find(ch, false).is_some() {
            GlyphCoverage::SystemOnly
        } else {
            GlyphCoverage::Missing
        }
    }

    fn face(&self, ch: char, bold: bool) -> &'static FontRef<'static> {
        self.faces
            .find(ch, bold)
            .unwrap_or_else(|| self.faces.primary())
    }

    fn advance(&self, ch: char, size_px: f32, bold: bool) -> f32 {
        let face = self.face(ch, bold);
        face.as_scaled(PxScale::from(size_px))
            .h_advance(face.glyph_id(ch))
    }

    /// 取（必要时光栅化并打包）一个字形。
    fn glyph(
        &mut self,
        ch: char,
        size_px: f32,
        bold: bool,
        before_reset: impl FnOnce(&mut Self),
    ) -> Option<GlyphSlot> {
        if ch.is_whitespace() {
            return Some(GlyphSlot {
                uv: [0.0, 0.0, 0.0, 0.0],
                width: 0.0,
                height: 0.0,
                left: 0.0,
                top: 0.0,
                advance: self.advance(ch, size_px, bold),
            });
        }
        // 光栅化与字距都使用小数字号。按整数缓存会让 19.5 和 20 像素的结果取决于访问顺序。
        let key = (ch, size_px.to_bits(), bold);
        if let Some(slot) = self.cache.get(&key) {
            return Some(*slot);
        }
        let advance = self.advance(ch, size_px, bold);
        let face = self.face(ch, bold);
        let glyph = face
            .glyph_id(ch)
            .with_scale_and_position(PxScale::from(size_px), ab_glyph::point(0.0, 0.0));
        let outlined = face.outline_glyph(glyph)?;
        let bounds = outlined.px_bounds();
        let width = bounds.width().ceil().max(0.0) as u32;
        let height = bounds.height().ceil().max(0.0) as u32;
        let slot = if width == 0 || height == 0 {
            GlyphSlot {
                uv: [0.0; 4],
                width: 0.0,
                height: 0.0,
                left: bounds.min.x,
                top: bounds.min.y,
                advance,
            }
        } else {
            if width > ATLAS_MAX - GLYPH_PAD || height > ATLAS_MAX - GLYPH_PAD {
                return None;
            }
            let (x, y) = self.allocate(width, height, before_reset);
            let pitch = self.size as usize;
            // 每个位置在本页只分配一次，直接写入零初始化的图集。
            outlined.draw(|px, py, value| {
                if px < width && py < height {
                    let i = (y + py) as usize * pitch + (x + px) as usize;
                    self.pixels[i] = self.pixels[i].max((value * 255.0).round() as u8);
                }
            });
            self.dirty = Some(match self.dirty {
                Some([l, t, r, b]) => [l.min(x), t.min(y), r.max(x + width), b.max(y + height)],
                None => [x, y, x + width, y + height],
            });
            let size = self.size as f32;
            GlyphSlot {
                uv: [
                    x as f32 / size,
                    y as f32 / size,
                    (x + width) as f32 / size,
                    (y + height) as f32 / size,
                ],
                width: width as f32,
                height: height as f32,
                left: bounds.min.x,
                top: bounds.min.y,
                advance,
            }
        };
        self.cache.insert(key, slot);
        Some(slot)
    }

    /// shelf 打包：返回字形在图集里的左上角。
    fn allocate(
        &mut self,
        width: u32,
        height: u32,
        before_reset: impl FnOnce(&mut Self),
    ) -> (u32, u32) {
        let width = width + GLYPH_PAD;
        let height = height + GLYPH_PAD;
        if self.cursor_x + width > self.size {
            self.cursor_x = 0;
            self.cursor_y += self.row_height;
            self.row_height = 0;
        }
        if width > self.size || self.cursor_y + height > self.size {
            before_reset(self);
            self.size = (self.size * 2).min(ATLAS_MAX);
            self.pixels.resize((self.size * self.size) as usize, 0);
            self.pixels.fill(0);
            self.dirty = None;
            self.cursor_x = 0;
            self.cursor_y = 0;
            self.row_height = 0;
            self.cache.clear();
        }
        let x = self.cursor_x;
        let y = self.cursor_y;
        self.cursor_x += width;
        self.row_height = self.row_height.max(height);
        (x, y)
    }
}

/// 供原生编辑器安装中文回退字体，跳过只有西文字形的候选。
pub fn load_system_cjk_font() -> Option<Vec<u8>> {
    font_candidates(FONT_CANDIDATES).find(|bytes| {
        FontRef::try_from_slice_and_index(bytes, 0).is_ok_and(|font| font.glyph_id('中').0 != 0)
    })
}

/// 中文候选常缺少谚文。窗口字体链单独补齐韩文，跳过同名但没有韩文字形的字体。
pub fn load_system_korean_font() -> Option<Vec<u8>> {
    font_candidates(KOREAN).find(|bytes| {
        FontRef::try_from_slice_and_index(bytes, 0).is_ok_and(|font| font.glyph_id('한').0 != 0)
    })
}

fn font_candidates<'a>(candidates: &'a [&str]) -> impl Iterator<Item = Vec<u8>> + 'a {
    candidates
        .iter()
        .filter_map(|path| std::fs::read(path).ok())
}

/// 贪心换行。CJK 按字断行，ASCII 尽量在空格处断。
fn wrap_line(text: &str, width: f32, advance: &impl Fn(char) -> f32) -> Vec<Vec<char>> {
    let mut lines = Vec::new();
    let mut current: Vec<char> = Vec::new();
    let mut current_width = 0.0f32;
    let mut last_space: Option<usize> = None;
    for ch in text.chars() {
        let step = advance(ch);
        if current_width + step > width && !current.is_empty() {
            if let Some(space) = last_space {
                let mut rest: Vec<char> = current.split_off(space + 1);
                lines.push(current);
                current = std::mem::take(&mut rest);
                current_width = current.iter().map(|ch| advance(*ch)).sum();
            } else {
                lines.push(std::mem::take(&mut current));
                current_width = 0.0;
            }
            last_space = None;
        }
        if ch == ' ' {
            last_space = Some(current.len());
        }
        current.push(ch);
        current_width += step;
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

#[cfg(test)]
#[path = "font/portable.rs"]
mod portable;

#[cfg(test)]
mod tests {
    use super::*;

    fn atlas() -> Option<FontAtlas> {
        FontAtlas::load()
    }

    #[test]
    fn fractional_hud_size_matches_a_fresh_atlas() {
        let mut warm = atlas().unwrap();
        let mut cold = atlas().unwrap();
        let original = warm.glyph('W', 20., false, |_| {}).unwrap();
        let scaled = warm.glyph('W', 19.5, false, |_| {}).unwrap();
        let expected = cold.glyph('W', 19.5, false, |_| {}).unwrap();
        assert_ne!(original.advance, expected.advance);
        assert_eq!(scaled.advance, expected.advance);
    }

    #[test]
    fn korean_hud_rasterizes_distinct_glyphs_at_both_weights() {
        let mut atlas = atlas().unwrap();
        for bold in [false, true] {
            let quads = atlas.layout(
                "한글",
                26.,
                [0.; 2],
                [90., 40.],
                None,
                "left",
                "middle",
                bold,
            );
            assert_eq!(quads.len(), 2);
            // 缺字方框也能生成四边形，必须直接对照覆盖率。
            let alpha = |q: &GlyphQuad| {
                let u = (q.uv[0] * atlas.size() as f32).round() as usize;
                let v = (q.uv[1] * atlas.size() as f32).round() as usize;
                let mut values = Vec::new();
                for row in v..v + q.height as usize {
                    for col in u..u + q.width as usize {
                        values.push(atlas.pixels()[row * atlas.size() as usize + col]);
                    }
                }
                values
            };
            assert!(
                alpha(&quads[0]) != alpha(&quads[1]),
                "韩文变成相同缺字符号，bold={bold}"
            );
        }
    }

    #[test]
    fn layout_advances_without_overlap() {
        let Some(mut atlas) = atlas() else {
            eprintln!("skip: 没有系统字体");
            return;
        };
        let quads = atlas.layout(
            "ABC",
            20.0,
            [0.0, 0.0],
            [200.0, 40.0],
            None,
            "left",
            "middle",
            false,
        );
        assert_eq!(quads.len(), 3);
        assert!(quads[1].x > quads[0].x + quads[0].width - 1.0);
        assert!(quads[2].x > quads[1].x);
    }

    #[test]
    fn center_alignment_centers_the_line() {
        let Some(mut atlas) = atlas() else {
            return;
        };
        let left = atlas.layout(
            "Hi",
            20.0,
            [0.0, 0.0],
            [200.0, 40.0],
            None,
            "left",
            "top",
            false,
        );
        let center = atlas.layout(
            "Hi",
            20.0,
            [0.0, 0.0],
            [200.0, 40.0],
            None,
            "center",
            "top",
            false,
        );
        let center_end = center.last().unwrap().x + center.last().unwrap().width;
        assert!(center[0].x - left[0].x > 20.0, "居中对齐应把整行右移");
        assert!(center_end < 200.0, "居中后不能超出内容框");
        assert!((left[0].y - center[0].y).abs() < 0.01, "对齐不应改变基线");
    }

    #[test]
    fn cjk_glyphs_rasterize_into_the_atlas() {
        let Some(mut atlas) = atlas() else {
            return;
        };
        let quads = atlas.layout(
            "点击",
            15.0,
            [0.0, 0.0],
            [80.0, 30.0],
            None,
            "left",
            "top",
            false,
        );
        assert_eq!(quads.len(), 2);
        assert!(quads[0].width > 5.0 && quads[0].height > 5.0);
        assert!(atlas.pixels().iter().any(|&value| value > 0 && value < 255));
    }

    #[test]
    fn bold_face_uses_the_bold_font_when_available() {
        let Some(mut atlas) = atlas() else {
            return;
        };
        if !atlas.has_bold() {
            eprintln!("skip: 没有系统粗体字面");
            return;
        }
        let regular = atlas.layout(
            "Bold",
            20.0,
            [0.0, 0.0],
            [200.0, 40.0],
            None,
            "left",
            "top",
            false,
        );
        let bold = atlas.layout(
            "Bold",
            20.0,
            [0.0, 0.0],
            [200.0, 40.0],
            None,
            "left",
            "top",
            true,
        );
        assert_eq!(regular.len(), bold.len());
        // 粗体字面通常更宽（advance 更大）或至少不同位置，不能与常规完全一致。
        assert!(
            regular != bold,
            "粗体字面必须与常规字面产生不同的字形四边形"
        );
    }

    #[test]
    fn wrap_splits_long_lines() {
        let Some(mut atlas) = atlas() else {
            return;
        };
        let quads = atlas.layout(
            "ABCABCABCABC",
            20.0,
            [0.0, 0.0],
            [300.0, 80.0],
            Some(40.0),
            "left",
            "top",
            false,
        );
        let rows: std::collections::BTreeSet<u32> = quads.iter().map(|q| q.y as u32).collect();
        assert!(rows.len() > 1, "换行后应出现多行");
    }
}
