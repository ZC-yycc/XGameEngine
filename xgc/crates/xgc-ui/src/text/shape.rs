//! 先划分字素，再按双向顺序、字面与书写系统分段。整形后仍保留原文下标。
use super::{Cell, Coverage, Fonts, GlyphKey, Line, Placed, Style, TextLayout};
use ab_glyph::Font;
use rustybuzz::{Direction, UnicodeBuffer};
use unicode_bidi::ParagraphBidiInfo;
use unicode_script::{Script, UnicodeScript};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

struct Cluster<'a> {
    start: usize,
    text: &'a str,
    face: usize,
    script: Script,
    missing: bool,
}

struct Typesetter<'a> {
    fonts: &'a Fonts,
    style: Style,
    px64: u32,
    cell: f32,
    baseline: f32,
    layout: TextLayout,
}

impl Fonts {
    pub fn layout(&self, text: &str, px: f32, style: Style) -> Result<TextLayout, String> {
        if !px.is_finite()
            || px < 1. / 64.
            || px * 64. >= u32::MAX as f32
            || text.len() > u32::MAX as usize
        {
            return Err("Invalid text length or font size.".into());
        }
        let px64 = (px * 64.).round() as u32;
        let px = px64 as f32 / 64.;
        let mono = &self.bundled[1];
        let cell = mono
            .outlines
            .h_advance_unscaled(mono.outlines.glyph_id('M'))
            * mono.scale(px);
        let mut above = 0.0_f32;
        let mut below = 0.0_f32;
        for face in &self.bundled {
            above = above.max(face.outlines.ascent_unscaled() * face.scale(px));
            below = below.max(-face.outlines.descent_unscaled() * face.scale(px));
        }
        let line_height = above.ceil() + below.ceil();
        let mut job = Typesetter {
            fonts: self,
            style,
            px64,
            cell,
            baseline: above.ceil(),
            layout: TextLayout {
                fonts: self.id.clone(),
                size: [0.; 2],
                line_height,
                lines: Vec::new(),
                glyphs: Vec::new(),
                missing: Vec::new(),
            },
        };
        let mut start = 0;
        for (index, c) in text.match_indices(['\r', '\n', '\u{2028}', '\u{2029}']) {
            if index < start {
                continue;
            }
            job.line(&text[start..index], start);
            start = index + c.len();
            if c == "\r" && text[start..].starts_with('\n') {
                start += 1;
            }
        }
        job.line(&text[start..], start);
        Ok(job.layout)
    }
}

impl Typesetter<'_> {
    fn line(&mut self, text: &str, start: usize) {
        self.layout.lines.push(Line {
            start,
            cells: Vec::new(),
        });
        self.layout.size[1] += self.layout.line_height;
        if text.is_empty() {
            return;
        }
        let mut clusters = Vec::new();
        for (offset, g) in text.grapheme_indices(true) {
            let (face, coverage) = self.fonts.choose(self.style, g);
            let missing = coverage == Coverage::Missing;
            if missing {
                self.layout
                    .missing
                    .push(start + offset..start + offset + g.len());
            }
            let script = g
                .chars()
                .map(|c| c.script())
                .find(|s| !matches!(s, Script::Inherited | Script::Common | Script::Unknown))
                .unwrap_or(Script::Common);
            clusters.push(Cluster {
                start: start + offset,
                text: g,
                face,
                script,
                missing,
            });
        }
        let bidi = ParagraphBidiInfo::new(text, None);
        let (levels, runs) = bidi.visual_runs(0..text.len());
        let mut x = 0.;
        for run in runs {
            let lo = clusters.partition_point(|g| g.start < start + run.start);
            let hi = clusters.partition_point(|g| g.start < start + run.end);
            let rtl = levels[run.start].is_rtl();
            let mut groups = Vec::new();
            let mut first = lo;
            while first < hi {
                let mut script = clusters[first].script;
                let mut next = first + 1;
                while next < hi {
                    let g = &clusters[next];
                    if g.face != clusters[first].face
                        || g.text == "\t"
                        || clusters[first].text == "\t"
                    {
                        break;
                    }
                    if script == Script::Common {
                        script = g.script;
                    }
                    if g.script != Script::Common && g.script != script {
                        break;
                    }
                    next += 1;
                }
                groups.push(&clusters[first..next]);
                first = next;
            }
            if rtl {
                groups.reverse();
            }
            for group in groups {
                x = self.run(group, rtl, x);
            }
        }
        self.layout.size[0] = self.layout.size[0].max(x);
    }

    fn run(&mut self, group: &[Cluster<'_>], rtl: bool, mut x: f32) -> f32 {
        let line = self.layout.lines.last_mut().unwrap();
        if group[0].text == "\t" {
            let end = ((x / (4. * self.cell)).floor() + 1.) * 4. * self.cell;
            let start = group[0].start;
            let (from, to) = if rtl { (end, x) } else { (x, end) };
            line.cells.push(Cell {
                bytes: start..start + 1,
                from,
                to,
            });
            return end;
        }
        let index = group[0].face;
        let face = self.fonts.face(index).unwrap();
        let scale = face.scale(self.px64 as f32 / 64.);
        let mut buf = UnicodeBuffer::new();
        for (i, g) in group.iter().enumerate() {
            let s = if g.missing { "\u{fffd}" } else { g.text };
            for c in s.chars() {
                buf.add(c, i as u32);
            }
        }
        buf.set_direction(if rtl {
            Direction::RightToLeft
        } else {
            Direction::LeftToRight
        });
        buf.guess_segment_properties();
        let result = rustybuzz::shape(&face.shaping, &[], buf);
        let infos = result.glyph_infos();
        let positions = result.glyph_positions();
        let y = self.layout.size[1] - self.layout.line_height + self.baseline;
        let mut previous = group.len();
        let mut first = 0;
        while first < infos.len() {
            let start = infos[first].cluster as usize;
            let mut next = first + 1;
            while next < infos.len() && infos[next].cluster == start as u32 {
                next += 1;
            }
            let end = if rtl {
                previous
            } else {
                infos.get(next).map_or(group.len(), |g| g.cluster as usize)
            };
            let span = &group[start..end];
            let natural = positions[first..next]
                .iter()
                .map(|p| p.x_advance as f32 * scale)
                .sum::<f32>();
            let fixed = self.style == Style::Code;
            let columns = |g: &Cluster<'_>| g.text.width() as f32 * self.cell;
            let width = if fixed {
                span.iter().map(columns).sum()
            } else {
                natural
            };
            let mut pen = x + (width - natural) * 0.5;
            for i in first..next {
                let p = &positions[i];
                let key = GlyphKey {
                    face: index,
                    id: infos[i].glyph_id as u16,
                    px64: self.px64,
                };
                self.layout.glyphs.push(Placed {
                    key,
                    at: [
                        pen + p.x_offset as f32 * scale,
                        y - p.y_offset as f32 * scale,
                    ],
                });
                pen += p.x_advance as f32 * scale;
            }
            // 连字可能合并多个字素。保留中间插入点，组合字符内部没有停靠点。
            let mut left = x;
            for j in 0..span.len() {
                let g = &span[if rtl { span.len() - j - 1 } else { j }];
                let right = if j + 1 == span.len() {
                    x + width
                } else if fixed {
                    left + columns(g)
                } else {
                    x + width * (j + 1) as f32 / span.len() as f32
                };
                let (from, to) = if rtl { (right, left) } else { (left, right) };
                line.cells.push(Cell {
                    bytes: g.start..g.start + g.text.len(),
                    from,
                    to,
                });
                left = right;
            }
            x += width;
            first = next;
            previous = start;
        }
        x
    }
}
