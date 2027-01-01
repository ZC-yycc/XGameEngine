use super::{Cached, Cursor, Face, Frame, Op, WidgetId};
use crate::{
    draw::{Color, Rect},
    input::Draft,
    layout::Pixels,
    text::{Style, TextLayout},
};
use std::rc::Rc;
use unicode_segmentation::UnicodeSegmentation;

impl Frame<'_> {
    fn shape(
        &mut self,
        key: (WidgetId, usize),
        input: &str,
        size: f32,
        width: Option<f32>,
    ) -> Result<Rc<TextLayout>, String> {
        let line = if let Some(hit) = self
            .old
            .remove(&key)
            .filter(|c| c.input == input && c.size == size && c.width == width)
        {
            hit
        } else {
            let layout = self.fit(input, size, width)?;
            Cached {
                input: input.to_owned(),
                size,
                width,
                layout: Rc::new(layout),
            }
        };
        let layout = Rc::clone(&line.layout);
        self.lines.insert(key, line);
        Ok(layout)
    }

    fn fit(&self, s: &str, size: f32, width: Option<f32>) -> Result<TextLayout, String> {
        let shape = |text: &str| self.fonts.layout(text, size, Style::Ui);
        let original = shape(s)?;
        let Some(w) = width.filter(|w| *w < original.size()[0]) else {
            return Ok(original);
        };
        // 仅在字素边界截断，重新排版保留前缀的实际字距。
        let mut best = shape("…")?;
        if best.size()[0] > w {
            return shape("");
        }
        let ends: Vec<_> = s.grapheme_indices(true).map(|(i, _)| i).collect();
        let (mut a, mut b) = (1, ends.len());
        while a < b {
            let mid = (a + b) / 2;
            let candidate = shape(&format!("{}…", &s[..ends[mid]]))?;
            if candidate.size()[0] <= w {
                best = candidate;
                a = mid + 1;
            } else {
                b = mid;
            }
        }
        Ok(best)
    }

    pub(super) fn label(
        &mut self,
        key: (WidgetId, usize),
        s: &str,
        r: Rect,
        face: Face,
        ink: Color,
        center: bool,
    ) -> Result<(), String> {
        let w = r.max[0] - r.min[0];
        if w <= 0. || s.is_empty() {
            return Ok(());
        }
        let size =
            self.theme.font_size as f32 * self.scale * if face == Face::Title { 1.18 } else { 1. };
        let line = self.shape(key, s, size, Some(w))?;
        let [width, height] = line.size();
        let x = r.min[0] + if center { (w - width) * 0.5 } else { 0. };
        let y = (r.min[1] + r.max[1] - height) * 0.5;
        self.push(Op::Text(line, [x.round(), y.round()], ink));
        Ok(())
    }

    pub(super) fn draft(&mut self, id: WidgetId, d: &Draft, r: Rect) -> Result<(), String> {
        let previous = self.clip;
        self.clip = previous.intersect(pixels(r));
        if self.clip.size().contains(&0) {
            self.clip = previous;
            return Ok(());
        }
        let c = self.theme.colors;
        let mut selected = d.selection();
        let mut cursor = d.cursor();
        let mut input = d.text().to_owned();
        if let Some((preedit, offset)) = d.preedit() {
            input.replace_range(selected.clone(), preedit);
            selected.end = selected.start + preedit.len();
            cursor = selected.start + offset.map_or(preedit.len(), |(_, end)| end);
        }
        let line = self.shape(
            (id, 0),
            &input,
            self.theme.font_size as f32 * self.scale,
            None,
        )?;
        let x = |byte| line.caret(byte).map_or(0., |caret| caret.position[0]);
        let caret = x(cursor);
        let width = self.scale.round().max(1.);
        let left = r.min[0].max(self.clip.min[0] as f32);
        let right = r.max[0].min(self.clip.max[0] as f32);
        let origin = [
            left.min(right - width - caret).round(),
            ((r.min[1] + r.max[1] - line.size()[1]) * 0.5).round(),
        ];
        let y = origin[1] + line.size()[1];
        let a = origin[0] + x(selected.start);
        let b = origin[0] + x(selected.end);
        if !selected.is_empty() {
            let top = if d.composing() { y - width } else { origin[1] };
            self.push(Op::Box(
                Rect {
                    min: [a.min(b), top],
                    max: [a.max(b), y],
                },
                if d.composing() { c.focus } else { c.pressed },
            ));
        }
        self.push(Op::Text(Rc::clone(&line), origin, c.ink));
        let x = (origin[0] + caret).round();
        let bar = Rect {
            min: [x, origin[1]],
            max: [x + width, y],
        };
        self.push(Op::Box(bar, c.ink));
        self.cursor = Some(Cursor {
            layout: line,
            origin,
            area: self.clip.intersect(pixels(bar)),
        });
        self.clip = previous;
        Ok(())
    }
}
fn pixels(r: Rect) -> Pixels {
    Pixels {
        min: r.min.map(|v| v.round() as u32),
        max: r.max.map(|v| v.round() as u32),
    }
}
