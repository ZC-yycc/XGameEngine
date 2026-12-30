//! HUD 和玩家菜单共用顺序实例流。源实体只读，模拟命中与绘制分别计算当帧布局。
use super::ui_batch::{Frame, Image, Quad, UiBatch};
use super::{scissor_rect, Renderer};
use crate::font::{FontAtlas, GlyphQuad};
use crate::gpu::{GpuContext, GpuError};
use crate::ui_draw::cover_uv;
use xgc_world::{UiElement, UiInteraction, UiLayout, World};

fn content_rect(element: &UiElement, rect: [f32; 4]) -> [f32; 4] {
    let inset = element.padding.max(0.) + element.border_width.max(0.);
    let [x, y, w, h] = rect;
    [
        x + inset,
        y + inset,
        (w - inset * 2.).max(1.),
        (h - inset * 2.).max(1.),
    ]
}

impl FontAtlas {
    /// 绘制与编辑器溢出检查共用同一次排版规则，返回内容框以及未裁剪的字形位置。
    pub fn layout_element(
        &mut self,
        element: &UiElement,
        rect: [f32; 4],
        text: &str,
        scale: xgc_asset::localization::TextScale,
    ) -> ([f32; 4], Vec<GlyphQuad>) {
        let content = content_rect(element, rect);
        let quads = self.layout(
            text,
            scale.pixels(element.text_size),
            [content[0], content[1]],
            [content[2], content[3]],
            element.wrap.then_some(content[2]),
            &element.text_align,
            &element.text_valign,
            element.bold,
        );
        (content, quads)
    }
}

impl Renderer {
    /// 返回逻辑绘制数（背景、焦点、每格图片、非空文本），与实际 GPU 合批数分开。
    pub fn render_ui(
        &mut self,
        context: &GpuContext,
        target: &wgpu::Texture,
        world: &World,
        catalog: &xgc_asset::localization::GameText,
    ) -> Result<usize, GpuError> {
        if let Some(batch) = self.ui_batch.as_mut() {
            batch.advance();
        }
        if world.count::<UiLayout>() == 0 {
            return Ok(0);
        }
        let viewport = [target.width() as f32, target.height() as f32];
        self.ui_layout.resolve(world, viewport);
        self.ui_order.clear();
        world.for_each::<UiLayout>(|key, _| {
            if let Some(id) = world.entity(key) {
                self.ui_order.push((id, key));
            }
        });
        self.ui_order.sort_unstable_by_key(|item| item.0);
        if self.ui_batch.as_ref().map(|b| b.format) != Some(target.format()) {
            self.ui_batch = Some(UiBatch::new(context.device(), target.format()));
        }
        let mut frame = Frame {
            gpu: context,
            target,
            batch: self.ui_batch.as_mut().unwrap(),
        };
        let mut draws = 0;
        for &(entity, key) in &self.ui_order {
            let Some(layout) = self
                .ui_layout
                .get(entity)
                .or_else(|| world.get::<UiLayout>(key).copied())
            else {
                continue;
            };
            if !layout.visible {
                continue;
            }
            let Some(clip) = scissor_rect(layout.clip, viewport) else {
                continue;
            };
            let rect = layout.rect;
            let Some(element) = world.get::<UiElement>(key) else {
                frame.push(
                    Quad {
                        rect,
                        color: [1.; 4],
                        ..Default::default()
                    },
                    clip,
                    None,
                    self.font.as_mut(),
                );
                draws += 1;
                continue;
            };
            let visible = element.background[3] > 0. || element.border_width > 0.;
            if !visible && element.text.is_empty() && element.image_path.is_empty() {
                continue;
            }
            if visible {
                frame.push(
                    Quad {
                        rect,
                        color: element.background,
                        border: element.border_color,
                        width: element.border_width,
                        radius: element.corner_radius,
                        ..Default::default()
                    },
                    clip,
                    None,
                    self.font.as_mut(),
                );
                draws += 1;
            }
            if world.get::<UiInteraction>(key).is_some_and(|i| i.focused) {
                let [x, y, w, h] = rect;
                frame.push(
                    Quad {
                        rect: [x - 1., y - 1., w + 2., h + 2.],
                        border: [1., 0.8, 0.2, 1.],
                        width: 2.,
                        radius: element.corner_radius + 1.,
                        ..Default::default()
                    },
                    clip,
                    None,
                    self.font.as_mut(),
                );
                draws += 1;
            }
            let content = content_rect(element, rect);
            if !element.image_path.is_empty() && element.image_fill > 0. {
                if let Some(image) = frame.batch.load(context, &self.meshes, &element.image_path) {
                    draws += image_quads(element, &image, content, |rect, [u, v, w, h]| {
                        // 保持原单位网格的纹理纵轴方向。
                        frame.push(
                            Quad {
                                rect,
                                color: element.image_tint,
                                uv: [u, v + h, w, -h],
                                ..Default::default()
                            },
                            clip,
                            Some(&image.binding),
                            self.font.as_mut(),
                        );
                    });
                }
            }
            if element.text.is_empty() {
                continue;
            }
            if self.font.is_none() {
                self.font = FontAtlas::load();
            }
            let Some(font) = self.font.as_mut() else {
                continue;
            };
            // 只有本地化引用需要分配译文，静态标签直接借用世界里的字符串。
            let localized = element
                .text
                .starts_with(xgc_asset::localization::PREFIX)
                .then(|| catalog.display(&element.text).ok())
                .flatten();
            let text = localized.as_deref().unwrap_or(&element.text);
            let mut any = false;
            font.visit(
                text,
                catalog.scale.pixels(element.text_size),
                [content[0], content[1]],
                [content[2], content[3]],
                element.wrap.then_some(content[2]),
                &element.text_align,
                &element.text_valign,
                element.bold,
                |page, glyph| {
                    if let Some(q) = glyph {
                        let [u, v, r, b] = q.uv;
                        frame.push(
                            Quad {
                                rect: [q.x, q.y, q.width, q.height],
                                color: element.text_color,
                                uv: [u, v, r - u, b - v],
                                ..Default::default()
                            },
                            clip,
                            None,
                            Some(page),
                        );
                        any = true;
                    } else {
                        frame.flush(Some(page));
                    }
                },
            );
            draws += usize::from(any);
        }
        frame.flush(self.font.as_mut());
        Ok(draws)
    }
}

fn image_quads(
    element: &UiElement,
    source: &Image,
    content: [f32; 4],
    mut draw: impl FnMut([f32; 4], [f32; 4]),
) -> usize {
    let mut draw_rect = content;
    let mut uv = [0.0, 0.0, 1.0, 1.0];
    let rect = content;
    if element.image_mode == "nine_slice" && element.image_slice > 0.0 {
        let slice_x = (element.image_slice / source.width as f32).min(0.5);
        let slice_y = (element.image_slice / source.height as f32).min(0.5);
        let px = element.image_slice.min(rect[2] * 0.5).max(0.0);
        let py = element.image_slice.min(rect[3] * 0.5).max(0.0);
        let u = [0.0, slice_x, 1.0 - slice_x, 1.0];
        let v = [0.0, slice_y, 1.0 - slice_y, 1.0];
        let xs = [
            rect[0],
            rect[0] + px,
            rect[0] + rect[2] - px,
            rect[0] + rect[2],
        ];
        let ys = [
            rect[1],
            rect[1] + py,
            rect[1] + rect[3] - py,
            rect[1] + rect[3],
        ];
        let mut draws = 0;
        for row in 0..3 {
            for col in 0..3 {
                let width = xs[col + 1] - xs[col];
                let height = ys[row + 1] - ys[row];
                if width <= 0.0 || height <= 0.0 {
                    continue;
                }
                let cell = [xs[col], ys[row], width, height];
                let cell_uv = [u[col], v[row], u[col + 1] - u[col], v[row + 1] - v[row]];
                draw(cell, cell_uv);
                draws += 1;
            }
        }
        return draws;
    }
    if element.image_mode == "preserve" {
        let source_aspect = source.width as f32 / source.height as f32;
        let target_aspect = rect[2] / rect[3];
        if source_aspect > target_aspect {
            let height = rect[2] / source_aspect;
            draw_rect[1] += (rect[3] - height) * 0.5;
            draw_rect[3] = height;
        } else {
            let width = rect[3] * source_aspect;
            draw_rect[0] += (rect[2] - width) * 0.5;
            draw_rect[2] = width;
        }
    } else if element.image_mode == "cover" {
        uv = cover_uv(
            [source.width as f32, source.height as f32],
            [rect[2], rect[3]],
        );
    }
    // 填充比例：从左往右裁剪，矩形与 UV 同步收窄，图案保持比例。
    // 九宫格与 fill 互斥（九宫格分支已提前 return），这里只剩普通拉伸 / 保持宽高比。
    if element.image_fill < 1.0 {
        draw_rect[2] *= element.image_fill;
        uv[2] *= element.image_fill;
    }

    draw(draw_rect, uv);
    1
}
