//! 字形在绘制前集中准备。列表借用图集期间不能重置页面。
use super::{Fonts, GlyphKey, TextLayout};
use crate::draw::{Atlas, Color, DrawList, Painter, Rect, Tile};
use ab_glyph::{Font, GlyphId};
use std::{collections::HashMap, sync::Arc};

const PAGE: u32 = 1024;
const MAX_PAGES: usize = 4;

struct Sprite {
    tile: Tile,
    page: usize,
    offset: [f32; 2],
    size: [u32; 2],
}

pub struct GlyphCache {
    fonts: Arc<()>,
    pages: Vec<Atlas>,
    entries: HashMap<GlyphKey, Option<Sprite>>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct GlyphStats {
    pub pages: usize,
    pub uploads: usize,
    pub resets: usize,
}

impl GlyphCache {
    pub fn new(fonts: &Fonts) -> Self {
        Self {
            fonts: fonts.id.clone(),
            pages: Vec::new(),
            entries: HashMap::new(),
        }
    }

    /// 一次传入本帧全部可见排版。若旧页占满，清除一次并只重建当前工作集。
    pub fn prepare(
        &mut self,
        fonts: &Fonts,
        painter: &Painter,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        layouts: &[&TextLayout],
    ) -> Result<GlyphStats, String> {
        if !Arc::ptr_eq(&self.fonts, &fonts.id)
            || layouts.iter().any(|t| !Arc::ptr_eq(&self.fonts, &t.fonts))
        {
            return Err("Use the fonts that shaped this text.".into());
        }
        let mut stats = GlyphStats::default();
        let had_old = !self.entries.is_empty();
        'retry: loop {
            for placed in layouts.iter().flat_map(|layout| layout.glyphs.iter()) {
                let key = placed.key;
                if self.entries.contains_key(&key) {
                    continue;
                }
                let face = fonts.face(key.face).unwrap();
                let scale = face.outlines.height_unscaled() * face.scale(key.px64 as f32 / 64.);
                let glyph = GlyphId(key.id).with_scale(scale);
                let Some(outline) = face.outlines.outline_glyph(glyph) else {
                    self.entries.insert(key, None);
                    continue;
                };
                let bounds = outline.px_bounds();
                let size = [bounds.width() as u32, bounds.height() as u32];
                if size.contains(&0) {
                    self.entries.insert(key, None);
                    continue;
                }
                if size.iter().any(|&n| n > PAGE - 2) {
                    return Err("The glyph exceeds the atlas page size.".into());
                }
                if self.pages.last().is_none_or(|p| !p.fits(size)) {
                    if self.pages.len() == MAX_PAGES {
                        if had_old && stats.resets == 0 {
                            self.entries.clear();
                            self.pages.clear();
                            stats.resets += 1;
                            continue 'retry;
                        }
                        return Err("Too many visible glyphs for the editor atlas.".into());
                    }
                    self.pages.push(Atlas::new(painter, device, [PAGE; 2])?);
                }
                let mut pixels = vec![255; (size[0] * size[1] * 4) as usize];
                for pixel in pixels.chunks_exact_mut(4) {
                    pixel[3] = 0;
                }
                outline.draw(|x, y, a| {
                    pixels[((y * size[0] + x) * 4 + 3) as usize] = (a * 255.).round() as u8;
                });
                let page = self.pages.len() - 1;
                let tile = self.pages[page].insert(queue, size, &pixels)?;
                let offset = [bounds.min.x, bounds.min.y];
                self.entries.insert(
                    key,
                    Some(Sprite {
                        page,
                        tile,
                        offset,
                        size,
                    }),
                );
                stats.uploads += 1;
            }
            stats.pages = self.pages.len();
            return Ok(stats);
        }
    }

    /// 以同一物理原点落字，整形和光标保留小数，字形覆盖区对齐到像素。
    pub fn draw<'a>(
        &'a self,
        list: &mut DrawList<'a>,
        layout: &TextLayout,
        origin: [f32; 2],
        color: Color,
    ) -> Result<(), String> {
        if !Arc::ptr_eq(&self.fonts, &layout.fonts)
            || layout
                .glyphs
                .iter()
                .any(|g| !self.entries.contains_key(&g.key))
        {
            return Err("Prepare all visible text before drawing.".into());
        }
        for glyph in &layout.glyphs {
            let Some(s) = &self.entries[&glyph.key] else {
                continue;
            };
            let min = std::array::from_fn(|i| (origin[i] + glyph.at[i]).round() + s.offset[i]);
            let max = std::array::from_fn(|i| min[i] + s.size[i] as f32);
            list.tile(Rect { min, max }, &self.pages[s.page], &s.tile, color)?;
        }
        Ok(())
    }
}
