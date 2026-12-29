//! 重命名草稿绑定原实体，不能在提交时再读取当前选择作为目标。
use super::{egui, EditorApp, EntityId, Name};
use crate::app::{theme::*, windows::Tab};
use xgc_reflect::{Component, Value};
use xgc_world::{Command, ComponentData};

pub(super) struct Rename {
    pub(super) id: EntityId,
    before: Option<String>,
    text: String,
    focus: bool,
    select_all: bool,
    submit: bool,
    error: Option<&'static str>,
}

impl Rename {
    fn widget(&self) -> egui::Id {
        egui::Id::new(("object-name", self.id))
    }

    pub(super) fn inline(&mut self, ui: &mut egui::Ui, stride: f32) {
        let (_, rect) = ui.allocate_space(egui::vec2(ui.available_width(), stride));
        let id = self.widget();
        let mut row =
            ui.new_child(egui::UiBuilder::new().max_rect(rect.shrink2(egui::vec2(2., 1.))));
        row.shrink_clip_rect(rect);
        // 右键菜单在行绘制后才发起改名。下一帧在处理首个文本事件前就要取得焦点及选区。
        if std::mem::take(&mut self.focus) {
            ui.memory_mut(|m| m.request_focus(id));
            if std::mem::take(&mut self.select_all) {
                use egui::text::{CCursor, CCursorRange};
                let mut state = egui::text_edit::TextEditState::default();
                state.cursor.set_char_range(Some(CCursorRange::two(
                    CCursor::new(0),
                    CCursor::new(self.text.chars().count()),
                )));
                state.store(ui.ctx(), id);
            }
        }
        let field = egui::TextEdit::singleline(&mut self.text)
            .id(id)
            .hint_text("Object name")
            .desired_width(f32::INFINITY)
            .show(&mut row);
        if field.response.changed() {
            self.error = None;
        }
    }

    fn apply(&self, state: &mut crate::EditorState) -> Result<(), &'static str> {
        if state.is_playing() {
            return Err("Stop Play before renaming");
        }
        if self.text.trim().is_empty() {
            return Err("Enter a non-empty name");
        }
        if self.text.chars().any(char::is_control) {
            return Err("Remove control characters");
        }
        let key = state
            .world()
            .key(self.id)
            .ok_or("Object no longer exists")?;
        let current = state
            .world()
            .get::<Name>(key)
            .map(|name| name.value.as_str());
        if current != self.before.as_deref() {
            return Err("Name changed. Cancel and retry.");
        }
        if current == Some(&self.text) {
            return Ok(());
        }
        // 新增名称与初始值必须是同一条命令。撤销后原来没有 Name 的对象仍然无名。
        let command = if current.is_some() {
            Command::SetField {
                entity: self.id,
                component: Name::ID,
                field: "value".into(),
                value: Value::String(self.text.clone()),
            }
        } else {
            Command::AddComponent {
                entity: self.id,
                component: ComponentData::from_component(&Name {
                    value: self.text.clone(),
                }),
            }
        };
        let plan = state.world().plan(vec![command]);
        state
            .apply_edit_plan(&plan)
            .map_err(|_| "Cannot apply this name")
    }
}

impl EditorApp<'_> {
    pub(in crate::app) fn pending_name(&self) -> bool {
        self.tree.rename.is_some()
    }

    // egui 在分发键盘事件前已把 Esc 对应的焦点清掉，按上一帧焦点隔离最大化和搜索的 Esc。
    pub(in crate::app) fn cancel_name_key(&mut self, ctx: &egui::Context) -> bool {
        let Some(draft) = &self.tree.rename else {
            return false;
        };
        if ctx.memory(|m| !m.any_popup_open() && m.had_focus_last_frame(draft.widget()))
            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape))
        {
            self.tree.rename = None;
            self.status = None;
            return true;
        }
        false
    }

    pub(in crate::app) fn show_name(&mut self) {
        self.immersive = false;
        if !self.windows.visible(Tab::Hierarchy) {
            self.windows.restore();
            if self.windows.docked(Tab::Hierarchy) {
                self.open_tab(Tab::Hierarchy);
            } else {
                self.windows.reopen_tree();
            }
        }
        if let Some(draft) = &mut self.tree.rename {
            draft.focus = true;
            self.tree.root_closed = false;
            // 搜索后仍可回到原行，不能借找回草稿把另一个对象变为写入目标。
            if self.tree.search.is_some()
                && !self
                    .tree
                    .visible
                    .iter()
                    .any(|&i| self.tree.rows[i].0 == draft.id)
            {
                self.object_query.clear();
                self.tree.search = None;
            }
        }
    }

    pub(in crate::app) fn name_ready(&mut self) -> bool {
        if self.pending_name() {
            self.show_name();
            self.status = Some("Apply or cancel the name draft first".into());
            false
        } else {
            true
        }
    }

    pub(in crate::app) fn begin_name(&mut self, id: EntityId) {
        if self.state.is_playing() || !self.name_ready() {
            return;
        }
        let world = self.state.world();
        let Some(key) = world.key(id) else {
            return;
        };
        let before = world.get::<Name>(key).map(|name| name.value.clone());
        self.tree.rename = Some(Rename {
            id,
            text: before.clone().unwrap_or_default(),
            before,
            focus: true,
            select_all: true,
            submit: false,
            error: None,
        });
        self.show_name();
    }

    pub(super) fn name_target(&self) -> Option<EntityId> {
        self.tree
            .rename
            .as_ref()
            .filter(|draft| draft.focus)
            .map(|draft| draft.id)
    }

    pub(super) fn name_controls(&mut self, ui: &mut egui::Ui) {
        let Some(mut draft) = self.tree.rename.take() else {
            return;
        };
        let id = draft.id;
        let edit = draft.widget();
        let focused = ui.memory(|m| m.has_focus(edit));
        let mut cancel = false;
        let mut submit =
            focused && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Enter));
        let mut reveal = false;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 4.;
            reveal = ui
                .link(format!("Rename #{id}"))
                .on_hover_text(format!("Show draft: {}", draft.text))
                .clicked();
            submit |= ui
                .button("Apply Name")
                .on_hover_text(format!("Enter  {}", draft.text))
                .clicked();
            cancel |= ui.button("Cancel").on_hover_text("Esc").clicked();
        });
        if let Some(error) = draft.error {
            ui.colored_label(GOLD, error);
        }
        if cancel {
            ui.memory_mut(|m| m.surrender_focus(edit));
            self.status = None;
            return;
        }
        draft.submit = submit;
        self.tree.rename = Some(draft);
        if reveal {
            self.show_name();
        }
    }

    pub(super) fn finish_name(&mut self, ui: &mut egui::Ui) {
        // IME 输入与 Enter 可能挤在同一帧。先让行内编辑器处理完文本再提交。
        if !self.tree.rename.as_ref().is_some_and(|d| d.submit) {
            return;
        }
        let mut draft = self.tree.rename.take().unwrap();
        let id = draft.id;
        draft.submit = false;
        ui.memory_mut(|m| m.surrender_focus(draft.widget()));
        ui.ctx().request_repaint();

        match draft.apply(&mut self.state) {
            Ok(()) => {
                if self.state.selected() == Some(id) {
                    self.reveal_object(id);
                }
                self.status = Some(format!("Renamed object #{id}"));
                return;
            }
            Err(error) => {
                draft.error = Some(error);
                draft.select_all = true;
            }
        }
        self.tree.rename = Some(draft);
        self.show_name();
    }

    pub(super) fn scene_root(&mut self, ui: &mut egui::Ui, filtering: bool) -> bool {
        let path = self.state.diagnostic_scene();
        if filtering {
            self.tree.root_closed = false;
            return false;
        }
        if self.state.selected().is_some() || self.name_target().is_some() {
            self.tree.root_closed = false;
        }
        let label = format!("Scene  {}", path.rsplit(['/', '\\']).next().unwrap_or(path));
        let row = ui.horizontal(|ui| {
            ui.add_space(2.);
            let (rect, _) = ui.allocate_exact_size(egui::vec2(14., 22.), egui::Sense::hover());
            ui.add(egui::Label::new(egui::RichText::new(&label).strong()).truncate())
                .on_hover_text(path);
            rect
        });
        let mut response = ui.interact(
            row.response.rect,
            ui.make_persistent_id("scene-root"),
            egui::Sense::click(),
        );
        response.rect = egui::Rect::from_center_size(row.inner.center(), egui::Vec2::splat(11.));
        egui::collapsing_header::paint_default_icon(
            ui,
            if self.tree.root_closed { 0. } else { 1. },
            &response,
        );
        if response.clicked() {
            self.tree.root_closed = !self.tree.root_closed;
            if self.tree.root_closed {
                self.state.select(None);
            }
        }
        self.tree.root_closed
    }
}
