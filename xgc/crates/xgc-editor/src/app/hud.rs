//! 在游戏画幅内检查静态 HUD。选语言和拖动预览不写场景，也不启动脚本宿主。
use super::{egui, fit_viewport, theme::*, EditorApp, EditorState, EntityId, DEFAULT_UI_VIEWPORT};
use egui::{pos2, vec2, Pos2, Rect, Ui};
use xgc_asset::localization::{GameText, TextCatalog, TextScale};
use xgc_host::Language;
use xgc_reflect::Component;
use xgc_render::FontAtlas;
use xgc_world::{UiElement, UiLayout, UiLayoutTree, World};

mod create;
mod handles;
mod inspector;
mod probe;
pub(super) use inspector::{label, prepare};

pub(super) struct Canvas {
    pub(super) size: [u32; 2],
    pub(super) text: GameText,
    languages: Vec<Language>,
    font: Option<FontAtlas>,
    anchors: bool,
    original: bool,
    // 原大显示在切入或切换目标时取景一次，拖动中不跟随目标移动。
    center: Option<(EntityId, Pos2)>,
    drag: Option<handles::Drag>,
    probe: Option<probe::Probe>,
}

pub(super) fn rect([x, y, w, h]: [f32; 4]) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

// 实体快照不含场景光照。拖动和试按时保留同一环境，避免预览临时切回默认灯光。
fn preview_world(source: &World) -> Result<World, String> {
    let mut world = source.empty_with_same_components();
    world.restore_snapshot(&source.snapshot())?;
    world.set_environment(source.environment().clone());
    Ok(world)
}

fn element(world: &World, id: EntityId) -> Option<&UiElement> {
    let key = world.key(id)?;
    world.has::<UiLayout>(key).then(|| world.get(key))?
}

pub(super) fn load_text(state: &EditorState, language: Language) -> Result<GameText, String> {
    if state.asset_root().is_none() {
        return Ok(GameText {
            language,
            ..Default::default()
        });
    }
    Ok(GameText {
        language,
        catalog: TextCatalog::load(&state.asset_paths())?,
        scale: TextScale::default(),
        bindings: state
            .authored_input_map()?
            .as_ref()
            .map(xgc_host::binding_labels)
            .unwrap_or_default(),
    })
}

// 只显示项目提供的译文。单语工程也要正确标出预览的实际语言。
pub(super) fn preview_languages(text: &mut GameText) -> Vec<Language> {
    let languages: Vec<_> = Language::ALL
        .into_iter()
        .filter(|lang| {
            text.catalog
                .translations()
                .any(|(_, code, _)| code == lang.code())
        })
        .collect();
    if !languages.contains(&text.language) {
        if let Some(first) = languages.first() {
            text.language = *first;
        }
    }
    languages
}

#[test]
fn preview_uses_an_authored_language_even_without_an_english_entry() {
    let mut text = GameText {
        language: Language::English,
        catalog: TextCatalog::parse(r#"{"city":{"ja":"東京"}}"#.as_bytes()).unwrap(),
        ..Default::default()
    };
    assert_eq!(preview_languages(&mut text), [Language::Japanese]);
    assert_eq!(text.language, Language::Japanese);
    assert_eq!(text.display("loc://city").unwrap(), "東京");
}

impl Canvas {
    fn new(state: &EditorState) -> Result<Self, String> {
        let mut text = load_text(state, Language::English)?;
        Ok(Self {
            size: DEFAULT_UI_VIEWPORT,
            languages: preview_languages(&mut text),
            text,
            font: FontAtlas::load(),
            anchors: false,
            original: false,
            center: None,
            drag: None,
            probe: None,
        })
    }

    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(super) fn testing(&self) -> bool {
        self.probe.is_some()
    }

    pub(super) fn end_test(&mut self) -> bool {
        self.probe.take().is_some()
    }

    pub(super) fn world<'a>(&'a self, state: &'a EditorState) -> &'a World {
        if let Some(probe) = &self.probe {
            return &probe.world;
        }
        self.drag
            .as_ref()
            .map_or_else(|| state.world(), |d| &d.preview)
    }

    fn image(&mut self, ui: &Ui, area: Rect, id: EntityId, layout: UiLayout) -> Option<Rect> {
        if !self.original {
            return fit_viewport(area, self.size);
        }
        let scale = ui.ctx().pixels_per_point();
        let size = vec2(self.size[0] as f32, self.size[1] as f32) / scale;
        if self.center.is_none_or(|(current, _)| current != id) {
            self.center = Some((id, rect(layout.rect).center()));
        }
        let mut offset = self.center?.1.to_vec2() / scale;
        for i in 0..2 {
            let half = area.size()[i] / 2.;
            offset[i] = if size[i] > half * 2. {
                offset[i].clamp(half, size[i] - half)
            } else {
                size[i] * 0.5
            };
        }
        Some(Rect::from_min_size(area.center() - offset, size))
    }
}

impl EditorApp<'_> {
    pub(super) fn cancel_hud_drag(&mut self) {
        if let Some(hud) = &mut self.hud {
            hud.drag = None;
        }
    }

    pub(super) fn sync_hud(&mut self) {
        let Some(canvas) = &mut self.hud else { return };
        let selected = self.state.selected();
        if self.state.is_playing()
            || selected
                .and_then(|id| element(self.state.world(), id))
                .is_none()
        {
            self.hud = None;
            return;
        }
        if self.prompt.is_some()
            || canvas
                .drag
                .as_ref()
                .is_some_and(|drag| !drag.current(&self.state))
        {
            canvas.drag = None;
        }
        if let Some(test) = &mut canvas.probe {
            if self.prompt.is_some() {
                test.cancel_press();
            }
            if test.world.revision() != self.state.world().revision() || test.size != canvas.size {
                match probe::Probe::new(&self.state, canvas.size, false) {
                    Ok(next) => *test = next,
                    Err(err) => {
                        canvas.probe = None;
                        self.status = Some(err);
                    }
                }
            }
        }
    }

    pub(super) fn hud_toolbar(&mut self, ui: &mut Ui) {
        let Some(canvas) = &mut self.hud else { return };
        let compact = ui.available_width() < 520.;
        ui.set_min_width(ui.available_width());
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            // 给最长的语言代码预留同样的空间，避免切换译文时刷新按钮折行、画布跳动。
            ui.spacing_mut().item_spacing.x = 3.;
            ui.spacing_mut().button_padding.x = 4.;
            ui.set_min_height(28.);
            close = tool(
                ui,
                Icon::Cube,
                if compact { "Scene" } else { "Back to Scene" },
                BLUE,
                false,
            )
            .on_hover_text("Back to Scene   Esc")
            .clicked();
            let label = |[w, h]: [u32; 2]| format!("{w} × {h}");
            egui::ComboBox::from_id_salt("hud-size")
                .width(108.)
                .selected_text(label(canvas.size))
                .show_ui(ui, |ui| {
                    for size in [DEFAULT_UI_VIEWPORT, [1024, 768], [720, 1280], [1920, 1080]] {
                        if ui
                            .selectable_value(&mut canvas.size, size, label(size))
                            .changed()
                        {
                            canvas.center = None;
                            canvas.drag = None;
                        }
                    }
                })
                .response
                .on_hover_text("Preview resolution");
            if !canvas.languages.is_empty() {
                egui::ComboBox::from_id_salt("game-text-preview")
                    .width(134.)
                    .selected_text(format!("Game text  {}", canvas.text.language.code()))
                    .show_ui(ui, |ui| {
                        for &lang in &canvas.languages {
                            ui.selectable_value(&mut canvas.text.language, lang, lang.code());
                        }
                    })
                    .response
                    .on_hover_text("Preview game content with default key bindings");
            }
            egui::ComboBox::from_id_salt("hud-text-scale")
                .width(88.)
                .selected_text(format!("Text {}%", canvas.text.scale.percent()))
                .show_ui(ui, |ui| {
                    for scale in TextScale::ALL {
                        ui.selectable_value(&mut canvas.text.scale, scale, format!("{}%", scale.percent()));
                    }
                })
                .response
                .on_hover_text("Preview game text size without changing the scene or player preferences.");
            if !canvas.testing() {
                ui.toggle_value(&mut canvas.anchors, "Anchors")
                    .on_hover_text("Drag to reposition anchors without moving the element. Shift-drag to split joined anchors.");
            }
            if ui.button(if canvas.testing() { "Edit Layout" } else { "Test Input" })
                .on_hover_text("Test pointer and keyboard input without running scripts").clicked() {
                if !canvas.end_test() {
                    match probe::Probe::new(&self.state, canvas.size, true) {
                        Ok(test) => canvas.probe = Some(test),
                        Err(err) => self.status = Some(err),
                    }
                }
                ui.ctx().request_repaint();
            }
            if ui
                .toggle_value(&mut canvas.original, "1:1")
                .on_hover_text("View the selection at actual size. Toggle off to fit the canvas.")
                .changed()
            {
                canvas.center = None;
            }
            if tool(ui, Icon::Refresh, "", INK, false)
                .on_hover_text("Reload game text and default controls")
                .clicked()
            {
                match load_text(&self.state, canvas.text.language) {
                    Ok(mut text) => {
                        canvas.languages = preview_languages(&mut text);
                        text.scale = canvas.text.scale;
                        canvas.text = text;
                        self.status = None;
                    }
                    Err(e) => {
                        self.status = Some(format!("Refresh failed. Showing previous data. {e}"));
                    }
                }
            }
        });
        if close {
            self.hud = None;
        }
    }

    pub(super) fn hud_canvas(
        &mut self,
        ui: &mut Ui,
        area: Rect,
        texture: egui::TextureId,
    ) -> Result<(), String> {
        self.sync_hud();
        let Some(id) = self.state.selected() else {
            return Ok(());
        };
        let Some(canvas) = &mut self.hud else {
            return Ok(());
        };
        self.gizmo = None;
        let mut tree = UiLayoutTree::default();
        tree.resolve(canvas.world(&self.state), canvas.size.map(|x| x as f32));
        let Some(layout) = tree.get(id) else {
            return Ok(());
        };
        let Some(image) = canvas.image(ui, area, id, layout) else {
            return Ok(());
        };
        let picked = if let Some(test) = &mut canvas.probe {
            let response = ui.interact(
                area,
                egui::Id::new("hud-input-test"),
                egui::Sense::click_and_drag(),
            );
            test.input(&response, image, self.prompt.is_none())
        } else {
            let response = ui.allocate_rect(area, egui::Sense::click_and_drag());
            canvas.interact(&response, &mut self.state, &tree, id, image)?
        };
        if let Some(picked) = picked {
            self.reveal_object(picked);
        }
        self.render_viewport()?;
        let painter = ui.painter_at(area);
        painter.image(
            texture,
            image,
            Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
            egui::Color32::WHITE,
        );
        if let (Some(canvas), Some(selected)) = (&self.hud, self.state.selected()) {
            if let Some(test) = &canvas.probe {
                test.draw(&painter, selected, image);
            } else {
                let world = canvas.world(&self.state);
                tree.resolve(world, canvas.size.map(|x| x as f32));
                canvas.handles(&painter, &tree, world, selected, image);
            }
        }
        Ok(())
    }
}
