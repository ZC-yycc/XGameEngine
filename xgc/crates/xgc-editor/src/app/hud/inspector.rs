//! 布局只展示当前画幅的求解结果。每个语言行都用游戏字库检查，可整行切换预览。
use super::*;
use crate::ComponentRow;
use xgc_render::GlyphCoverage;

pub(in crate::app) fn label(id: u32, path: &str) -> Option<&'static str> {
    if id != UiElement::ID.0 {
        return None;
    }
    Some(match path {
        "anchor_min" => "左上锚点",
        "anchor_max" => "右下锚点",
        "offset_min" => "左上偏移",
        "offset_max" => "右下偏移",
        "visible" => "显示",
        "kind" => "类型",
        "interactable" => "允许交互",
        "clip_children" => "裁剪子项",
        "text" => "文本",
        "text_size" => "字号 (px)",
        "text_color" => "文字颜色",
        "text_align" => "水平对齐",
        "text_valign" => "垂直对齐",
        "bold" => "粗体",
        "wrap" => "自动换行",
        "padding" => "内边距 (px)",
        "border_width" => "边框 (px)",
        "border_color" => "边框颜色",
        "corner_radius" => "圆角 (px)",
        "background" => "背景色",
        "image_path" => "图片",
        "image_mode" => "缩放方式",
        "image_slice" => "九宫格边距",
        "image_tint" => "着色",
        "image_fill" => "填充比例",
        _ => return None,
    })
}

pub(in crate::app) fn prepare(row: &mut ComponentRow) {
    for field in &mut row.fields {
        let s = &mut field.schema;
        s.group = Some(
            match s.name.as_str() {
                "anchor_min" | "anchor_max" | "offset_min" | "offset_max" | "clip_children" => {
                    "布局"
                }
                "kind" | "interactable" | "visible" => "元素",
                "background" | "corner_radius" | "border_width" | "border_color" | "padding" => {
                    "外观"
                }
                k if k.starts_with("image_") => "图片",
                _ => "文字",
            }
            .into(),
        );
        if s.name == "text_size" {
            s.min = Some(1.);
            s.max = Some(512.);
            s.step = Some(1.);
        }
    }
    row.fields.sort_by_key(|f| match f.schema.group.as_deref() {
        Some("布局") => 0,
        Some("文字") => 1,
        _ => 2,
    });
}

pub(super) fn geometry_issue(layout: UiLayout, size: [u32; 2]) -> Option<&'static str> {
    let r = rect(layout.rect);
    if !layout.visible {
        Some("已隐藏")
    } else if !r.is_positive() {
        Some("尺寸无效")
    } else if !Rect::from_min_size(Pos2::ZERO, vec2(size[0] as f32, size[1] as f32))
        .contains_rect(r)
    {
        Some("超出画布")
    } else if !rect(layout.clip).contains_rect(r) {
        Some("父级裁剪")
    } else {
        None
    }
}

impl Canvas {
    fn translations(&mut self, ui: &mut Ui, element: &UiElement, layout: UiLayout) {
        let localized = element.text.starts_with(xgc_asset::localization::PREFIX);
        for lang in Language::ALL {
            let translation = self
                .text
                .catalog
                .resolve(&element.text, lang, &self.text.bindings);
            let warning = match (&translation, &mut self.font) {
                (Err(_), _) => Some("词条错误"),
                (_, None) => Some("字库不可用"),
                (Ok(value), Some(atlas)) => {
                    let (content, glyphs) = atlas.layout_element(element, layout.rect, value);
                    // 与发布场景字形验收一致，整数像素对齐允许一个像素误差。
                    let safe = rect(content).expand(1.);
                    if value
                        .chars()
                        .any(|ch| FontAtlas::coverage(ch) == GlyphCoverage::Missing)
                    {
                        Some("缺字")
                    } else if glyphs
                        .iter()
                        .any(|g| !safe.contains_rect(rect([g.x, g.y, g.width, g.height])))
                    {
                        Some("文字溢出")
                    } else {
                        None
                    }
                }
            };
            if !localized {
                if let Some(issue) = warning {
                    ui.colored_label(GOLD, issue);
                }
                break;
            }
            let display = translation.unwrap_or_else(|e| e);
            let (r, response) =
                ui.allocate_exact_size(vec2(ui.available_width(), 21.), egui::Sense::click());
            let response = response.on_hover_text(format!("{}  {display}", lang.native_name()));
            if response.clicked() {
                self.text.language = lang;
            }
            let p = ui.painter();
            if self.text.language == lang || response.hovered() || response.has_focus() {
                p.rect_filled(
                    r,
                    3.,
                    if self.text.language == lang {
                        ACTIVE
                    } else {
                        BORDER
                    },
                );
            }
            let font = egui::TextStyle::Body.resolve(ui.style());
            let left = r.left_center() + vec2(5., 0.);
            p.text(
                left,
                egui::Align2::LEFT_CENTER,
                lang.code(),
                font.clone(),
                INK,
            );
            let mut right = r.right() - 3.;
            if let Some(issue) = warning {
                right = p
                    .text(
                        pos2(right, left.y),
                        egui::Align2::RIGHT_CENTER,
                        issue,
                        font.clone(),
                        GOLD,
                    )
                    .left()
                    - 6.;
            }
            let label = Rect::from_min_max(pos2(left.x + 52., r.top()), pos2(right, r.bottom()));
            let galley = egui::WidgetText::from(display).into_galley(
                ui,
                Some(egui::TextWrapMode::Truncate),
                label.width().max(1.),
                egui::TextStyle::Body,
            );
            p.galley(
                label.left_center() - vec2(0., galley.size().y / 2.),
                galley,
                INK,
            );
        }
    }
}

impl EditorApp<'_> {
    pub(in crate::app) fn hud_inspector(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        rows: &mut [ComponentRow],
    ) {
        if self.hud.is_none()
            && tool(ui, Icon::Image, "HUD 画布", BLUE, false)
                .on_hover_text("编辑屏幕布局，按游戏字体检查六语")
                .clicked()
        {
            match Canvas::new(&self.state) {
                Ok(canvas) => {
                    self.hud = Some(canvas);
                    self.status = None;
                }
                Err(e) => self.status = Some(format!("无法打开画布  {e}")),
            }
        }
        let size = self.hud.as_ref().map_or(DEFAULT_UI_VIEWPORT, |h| h.size);
        let mut tree = UiLayoutTree::default();
        let world = self
            .hud
            .as_ref()
            .map_or_else(|| self.state.world(), |h| h.world(&self.state));
        tree.resolve(world, size.map(|v| v as f32));
        let Some(layout) = tree.get(id) else { return };
        // ui.layout 在场景里可能只有默认值，不能把它当作实际矩形或让编辑覆盖派生结果。
        if let Some(row) = rows.iter_mut().find(|r| r.id == UiLayout::ID.0) {
            for f in &mut row.fields {
                if let Some(value) = layout.get_field(&f.schema.name) {
                    f.value = value;
                }
            }
        }
        let Some(canvas) = &mut self.hud else { return };
        let [x, y, w, h] = layout.rect;
        ui.horizontal(|ui| {
            ui.colored_label(MUTED, format!("X {x:.0}   Y {y:.0}     {w:.0} × {h:.0} px"));
            if let Some(warning) = geometry_issue(layout, size) {
                ui.colored_label(GOLD, warning);
            }
        });
        if let Some(e) = element(self.state.world(), id).filter(|e| !e.text.is_empty()) {
            canvas.translations(ui, e, layout);
        }
    }
}
