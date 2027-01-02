//! 绘制直接读取保留树。仅缓存上一帧可见文字的排版，内容或物理字号变化时重排。
mod paint;
mod skin;
mod text;

use super::{WidgetId, WidgetTree};
use crate::{
    draw::{Color, DrawList, Icon, Painter, Rect},
    layout::{Pixels, Theme},
    text::{Fonts, GlyphCache, TextLayout},
};
pub use skin::{Face, Look, Palette};
use std::{collections::HashMap, rc::Rc};

/// 视口在控件自身之后、子控件与弹层之前合成。裁剪由控件树限定。
pub trait ViewportPaint {
    fn paint<'a>(&'a self, list: &mut DrawList<'a>, area: Pixels, theme: Theme);
}

impl ViewportPaint for crate::draw::Image {
    fn paint<'a>(&'a self, list: &mut DrawList<'a>, area: Pixels, _: Theme) {
        list.viewport(area, self);
    }
}

pub struct ControlPainter<'a> {
    fonts: &'a Fonts,
    glyphs: GlyphCache,
    lines: Lines,
}

type Lines = HashMap<(WidgetId, usize), Cached>;
struct Cached {
    input: String,
    size: f32,
    width: Option<f32>,
    layout: Rc<TextLayout>,
}

struct Frame<'a> {
    scale: f32,
    theme: Theme,
    fonts: &'a Fonts,
    old: &'a mut Lines,
    lines: Lines,
    clip: Pixels,
    ops: Vec<(Pixels, Op)>,
    cursor: Option<Cursor>,
}

struct Cursor {
    layout: Rc<TextLayout>,
    origin: [f32; 2],
    area: Pixels,
}

enum Op {
    Viewport(usize),
    Box(Rect, Color),
    Stroke([f32; 2], [f32; 2], f32, Color),
    Icon(Rect, Icon, Color),
    Text(Rc<TextLayout>, [f32; 2], Color),
}

impl<'a> ControlPainter<'a> {
    pub fn new(fonts: &'a Fonts) -> Self {
        Self {
            fonts,
            glyphs: GlyphCache::new(fonts),
            lines: Lines::new(),
        }
    }

    pub fn draw<'f, 's: 'f>(
        &'f mut self,
        tree: &mut WidgetTree,
        painter: &Painter,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        mut look: impl FnMut(WidgetId) -> Look<'s>,
    ) -> Result<DrawList<'f>, String> {
        let (size, scale, theme) = tree
            .view_metrics()
            .ok_or("Arrange controls before drawing.")?;
        let clip = Pixels {
            min: [0; 2],
            max: size,
        };
        let mut frame = Frame {
            scale: scale as f32,
            theme,
            fonts: self.fonts,
            old: &mut self.lines,
            lines: Lines::new(),
            clip,
            ops: Vec::new(),
            cursor: None,
        };
        frame.push(Op::Box(clip.into(), theme.colors.canvas));
        let mut images = Vec::new();
        let mut stack = vec![tree.root()];
        while let Some(id) = stack.pop() {
            let g = tree
                .geometry(id)
                .ok_or("Refresh the window layout before drawing.")?;
            if g.visible.size().contains(&0) {
                continue;
            }
            frame.clip = g.visible;
            let style = look(id);
            frame.control(tree, id, g, style)?;
            if let Some(image) = style.viewport {
                frame.clip = g.visible;
                frame.push(Op::Viewport(images.len()));
                images.push(image);
            }
            stack.extend(tree.children(id)?.iter().rev().copied());
        }
        if let Some(menu) = tree.menu_layout() {
            frame.clip = clip;
            frame.menu(tree, menu)?;
        }
        let layouts: Vec<_> = frame.lines.values().map(|v| v.layout.as_ref()).collect();
        self.glyphs
            .prepare(self.fonts, painter, device, queue, &layouts)?;
        let mut list = DrawList::new(size);
        for (clip, op) in frame.ops {
            let mut outcome = Ok(());
            list.clipped(clip, |out| match op {
                Op::Viewport(i) => images[i].paint(out, clip, theme),
                Op::Box(r, c) => out.rect(r, c),
                Op::Stroke(a, b, w, c) => out.line(a, b, w, c),
                Op::Icon(r, icon, c) => out.icon(r, icon, c),
                Op::Text(line, p, c) => outcome = self.glyphs.draw(out, &line, p, c),
            });
            outcome?;
        }
        if let Some(cursor) = frame.cursor {
            tree.field_layout(cursor.layout, cursor.origin, cursor.area);
        }
        self.lines = frame.lines;
        Ok(list)
    }
}

impl Frame<'_> {
    fn push(&mut self, op: Op) {
        self.ops.push((self.clip, op));
    }
}
