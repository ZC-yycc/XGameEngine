//! 布局只展示当前画幅的求解结果。每个语言行都用游戏字库检查，可整行切换预览。
use super::*;
use crate::ComponentRow;
use xgc_render::GlyphCoverage;

pub(in crate::app) fn label(id: u32, path: &str) -> Option<&'static str> {
    if id != UiElement::ID.0 {
        return None;
    }
    Some(match path {
        "anchor_min" => "Min anchor",
        "anchor_max" => "Max anchor",
        "offset_min" => "Min offset",
        "offset_max" => "Max offset",
        "visible" => "Visible",
        "kind" => "Type",
        "interactable" => "Interactable",
        "tab_index" => "Tab index",
        "clip_children" => "Clip children",
        "text" => "Text",
        "text_size" => "Font size (px)",
        "text_color" => "Text color",
        "text_align" => "Horizontal align",
        "text_valign" => "Vertical align",
        "bold" => "Bold",
        "wrap" => "Wrap text",
        "padding" => "Padding (px)",
        "border_width" => "Border (px)",
        "border_color" => "Border color",
        "corner_radius" => "Corner radius (px)",
        "background" => "Background",
        "image_path" => "Image",
        "image_mode" => "Scale mode",
        "image_slice" => "Slice inset",
        "image_tint" => "Tint",
        "image_fill" => "Fill",
        _ => return None,
    })
}

pub(in crate::app) fn prepare(row: &mut ComponentRow) {
    for field in &mut row.fields {
        let s = &mut field.schema;
        s.group = Some(
            match s.name.as_str() {
                "anchor_min" | "anchor_max" | "offset_min" | "offset_max" | "clip_children" => {
                    "Layout"
                }
                "kind" | "interactable" | "visible" | "tab_index" => "Element",
                "background" | "corner_radius" | "border_width" | "border_color" | "padding" => {
                    "Appearance"
                }
                k if k.starts_with("image_") => "Image",
                _ => "Typography",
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
        Some("Layout") => 0,
        Some("Typography") => 1,
        _ => 2,
    });
}

pub(super) fn geometry_issue(layout: UiLayout, size: [u32; 2]) -> Option<&'static str> {
    let r = rect(layout.rect);
    if !layout.visible {
        Some("Hidden")
    } else if !r.is_positive() {
        Some("Invalid size")
    } else if !Rect::from_min_size(Pos2::ZERO, vec2(size[0] as f32, size[1] as f32))
        .contains_rect(r)
    {
        Some("Outside canvas")
    } else if !rect(layout.clip).contains_rect(r) {
        Some("Clipped by parent")
    } else {
        None
    }
}

impl Canvas {
    fn translations(&mut self, ui: &mut Ui, element: &UiElement, layout: UiLayout) {
        let localized = element.text.starts_with(xgc_asset::localization::PREFIX);
        if localized
            && !Language::ALL
                .into_iter()
                .any(|lang| self.text.catalog.has_translation(&element.text, lang))
        {
            ui.colored_label(GOLD, "Invalid text key")
                .on_hover_text(&element.text);
            return;
        }
        for lang in Language::ALL {
            if localized && !self.text.catalog.has_translation(&element.text, lang) {
                continue;
            }
            let translation = self
                .text
                .catalog
                .resolve(&element.text, lang, &self.text.bindings);
            let warning = match (&translation, &mut self.font) {
                (Err(_), _) => Some("Invalid text key"),
                (_, None) => Some("Font unavailable"),
                (Ok(value), Some(atlas)) => {
                    let (content, glyphs) =
                        atlas.layout_element(element, layout.rect, value, self.text.scale);
                    // 与发布场景字形验收一致，整数像素对齐允许一个像素误差。
                    let safe = rect(content).expand(1.);
                    if value
                        .chars()
                        .any(|ch| FontAtlas::coverage(ch) == GlyphCoverage::Missing)
                    {
                        Some("Missing glyph")
                    } else if glyphs
                        .iter()
                        .any(|g| !safe.contains_rect(rect([g.x, g.y, g.width, g.height])))
                    {
                        Some("Overflow")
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
            let response = response.on_hover_text(format!("{}  {display}", lang.code()));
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
        if self.hud.is_none() {
            let (open, test) = ui
                .horizontal(|ui| {
                    let open = tool(ui, Icon::Image, "HUD Canvas", BLUE, false)
                        .on_hover_text("Edit layout and check game text in its own font")
                        .clicked();
                    let test = tool(ui, Icon::Focus, "Test Input", BLUE, false)
                        .on_hover_text("Inspect hit areas, focus order and scripts")
                        .clicked();
                    (open, test)
                })
                .inner;
            if open || test {
                match Canvas::new(&self.state).and_then(|mut canvas| {
                    if test {
                        canvas.probe =
                            Some(super::probe::Probe::new(&self.state, canvas.size, true)?);
                    }
                    Ok(canvas)
                }) {
                    Ok(canvas) => {
                        self.hud = Some(canvas);
                        self.status = None;
                    }
                    Err(e) => self.status = Some(format!("Cannot open canvas  {e}")),
                }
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
        if let Some(test) = &mut canvas.probe {
            let (target, add) = test.inspector(ui, id, rows);
            if let Err(msg) = test.edit_order(ui, &mut self.state, id) {
                self.status = Some(msg);
            }
            if let Some(name) = add {
                self.status = Some(self.attach_component(id, name.into()));
                ui.ctx().request_repaint();
            }
            if let Some(target) = target {
                self.reveal_object(target);
                ui.ctx()
                    .request_discard("Update the Inspector after selecting a focus target");
            }
        } else if let Some(e) = element(self.state.world(), id).filter(|e| !e.text.is_empty()) {
            canvas.translations(ui, e, layout);
        }
    }
}
