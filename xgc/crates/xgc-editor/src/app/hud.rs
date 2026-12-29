//! 在游戏画幅内检查静态 HUD。选语言和拖动预览不写场景，也不启动脚本宿主。
use super::{egui, fit_viewport, theme::*, EditorApp, EditorState, EntityId, DEFAULT_UI_VIEWPORT};
use egui::{pos2, vec2, Pos2, Rect, Ui};
use xgc_asset::localization::{GameText, TextCatalog};
use xgc_host::Language;
use xgc_reflect::Component;
use xgc_render::FontAtlas;
use xgc_world::{UiElement, UiLayout, UiLayoutTree, World};

mod handles;
mod inspector;
pub(super) use inspector::{label, prepare};

pub(super) struct Canvas {
    pub(super) size: [u32; 2],
    pub(super) text: GameText,
    font: Option<FontAtlas>,
    anchors: bool,
    original: bool,
    // 原大显示在切入或切换目标时取景一次，拖动中不跟随目标移动。
    center: Option<(EntityId, Pos2)>,
    drag: Option<handles::Drag>,
}

fn rect([x, y, w, h]: [f32; 4]) -> Rect {
    Rect::from_min_size(pos2(x, y), vec2(w, h))
}

fn element(world: &World, id: EntityId) -> Option<&UiElement> {
    let key = world.key(id)?;
    world.has::<UiLayout>(key).then(|| world.get(key))?
}

fn load_text(state: &EditorState, language: Language) -> Result<GameText, String> {
    if state.asset_root().is_none() {
        return Ok(GameText {
            language,
            ..Default::default()
        });
    }
    Ok(GameText {
        language,
        catalog: TextCatalog::load(&state.asset_paths())?,
        bindings: state
            .authored_input_map()?
            .as_ref()
            .map(xgc_host::binding_labels)
            .unwrap_or_default(),
    })
}

impl Canvas {
    fn new(state: &EditorState) -> Result<Self, String> {
        Ok(Self {
            size: DEFAULT_UI_VIEWPORT,
            text: load_text(state, Language::default())?,
            font: FontAtlas::load(),
            anchors: false,
            original: false,
            center: None,
            drag: None,
        })
    }

    pub(super) fn dragging(&self) -> bool {
        self.drag.is_some()
    }

    pub(super) fn world<'a>(&'a self, state: &'a EditorState) -> &'a World {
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
    }

    pub(super) fn hud_toolbar(&mut self, ui: &mut Ui) {
        let Some(canvas) = &mut self.hud else { return };
        let compact = ui.available_width() < 520.;
        ui.set_min_width(ui.available_width());
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            ui.set_min_height(28.);
            close = tool(
                ui,
                Icon::Cube,
                if compact { "场景" } else { "返回场景" },
                BLUE,
                false,
            )
            .on_hover_text("返回场景   Esc")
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
                .on_hover_text("预览分辨率");
            egui::ComboBox::from_id_salt("hud-language")
                .width(92.)
                .selected_text(canvas.text.language.native_name())
                .show_ui(ui, |ui| {
                    for lang in Language::ALL {
                        ui.selectable_value(&mut canvas.text.language, lang, lang.native_name());
                    }
                })
                .response
                .on_hover_text("预览语言，按键使用工程默认绑定");
            ui.toggle_value(&mut canvas.anchors, "锚点")
                .on_hover_text("拖动锚点保持元素位置。按住 Shift 拖动重合锚点可拆分右下角");
            if ui
                .toggle_value(&mut canvas.original, "原大")
                .on_hover_text("以实际像素查看所选对象，关闭后显示全幅")
                .changed()
            {
                canvas.center = None;
            }
            if tool(ui, Icon::Refresh, "", INK, false)
                .on_hover_text("重新读取词条和工程按键")
                .clicked()
            {
                match load_text(&self.state, canvas.text.language) {
                    Ok(text) => {
                        canvas.text = text;
                        self.status = None;
                    }
                    Err(e) => {
                        self.status = Some(format!("刷新失败，仍显示上次结果  {e}"));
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
        let response = ui.allocate_rect(area, egui::Sense::click_and_drag());
        let picked = canvas.interact(&response, &mut self.state, &tree, id, image)?;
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
            let world = canvas.world(&self.state);
            tree.resolve(world, canvas.size.map(|x| x as f32));
            canvas.handles(&painter, &tree, world, selected, image);
        }
        Ok(())
    }
}
