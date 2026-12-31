//! 工作区允许在选择文件时继续编辑。刷新只能更新文件信息，不能把旧的写入意图移到新槽位。
use super::*;

impl Picker {
    pub(in crate::app) fn named(&self) -> bool {
        matches!(&self.selection.target, Target::Create(draft) if !draft.name.is_empty())
    }

    fn file_list(&mut self, ui: &mut Ui, state: &EditorState, library: &Library) {
        let slot = self.selection.slot();
        let filter = search(
            ui,
            &mut self.selection.query,
            &format!("Search {} paths", slot.label()),
        );
        let paths = self.selection.paths(library);
        if paths.is_empty() {
            ui.colored_label(MUTED, format!("No matching {} files", slot.label()));
        }
        let mut list = egui::ScrollArea::vertical()
            .id_salt(("resources", slot))
            .auto_shrink([false, false]);
        if filter.changed() {
            list = list.vertical_scroll_offset(0.);
        }
        ui.spacing_mut().item_spacing.y = 2.;
        list.show_rows(ui, 22., paths.len(), |ui, range| {
            for &path in &paths[range] {
                let label = if slot.affects_viewport() {
                    filename(path)
                } else {
                    path.to_owned()
                };
                let chosen = self.selection.path() == Some(path);
                if ui
                    .add_sized(
                        vec2(ui.available_width(), 22.),
                        egui::Button::new(label).selected(chosen).truncate(),
                    )
                    .on_hover_text(path)
                    .clicked()
                {
                    self.reset_preview();
                    self.selection.choose(state, library, path.to_owned());
                }
            }
        });
    }

    fn caption(&self, ui: &mut Ui, state: &EditorState, action: &mut Option<Action>) {
        let slot = self.selection.slot();
        icon(ui, icon_for(slot), BLUE);
        match &self.selection.target {
            Target::References(_) => {
                ui.strong(format!("{} References", slot.label()));
                ui.colored_label(BLUE, "Read-only");
                egui::ComboBox::from_id_salt("reference-kind")
                    .width(98.)
                    .selected_text(slot.label())
                    .show_ui(ui, |ui| {
                        for other in [
                            Binding::Material,
                            Binding::Model,
                            Binding::Audio,
                            Binding::Script(None),
                        ] {
                            if ui.selectable_label(slot == other, other.label()).clicked()
                                && other != slot
                            {
                                *action = Some(Action::Browse(other));
                            }
                        }
                    });
            }
            Target::Create(_) => {
                ui.strong("Add Model");
            }
            Target::Bind(field) => {
                let id = field.entity;
                ui.strong(format!("Select {}", slot.label()));
                let name = state
                    .world()
                    .key(id)
                    .map(|k| state.entity_row(id, k).name)
                    .unwrap_or_default();
                let label = format!("#{id} {name}    {}", slot.qualified());
                ui.add(egui::Label::new(RichText::new(&label).color(MUTED)).truncate())
                    .on_hover_text(label);
            }
        }
    }

    pub(super) fn draw(
        &mut self,
        ui: &mut Ui,
        state: &EditorState,
        library: &Library,
    ) -> Option<Action> {
        // 阅读占用原停靠区，留住候选和原槽位，避免在源码中寻找文字时触发替换或移除。
        if let (Some(reader), Some(path), Some(Ok(Preview::Script(script)))) = (
            &mut self.reader,
            self.selection.path(),
            self.selection.preview(),
        ) {
            let (back, refresh) = reader.draw(ui, path, script);
            if back {
                self.reader = None;
            }
            return refresh.then_some(Action::Refresh);
        }
        let mut action = None;
        let creating = matches!(self.selection.target, Target::Create(_));
        let binding = self.selection.target.entity().is_some();
        let slot = self.selection.slot();
        let target = self.selection.original();
        let clearable = target.is_some_and(|s| !s.is_empty());
        let missing = target
            .filter(|s| !s.is_empty() && library.resolve(slot, s).is_none())
            .map(|s| format!("File missing or not indexed    {s}"));
        let blocked = self.selection.blocked(state);
        let ready = blocked.is_none() && self.selection.ready() && self.error.is_none();
        let wide = ui.available_width() >= 1000.;
        if !wide {
            ui.horizontal(|ui| self.caption(ui, state, &mut action));
        }
        ui.horizontal(|ui| {
            if tool(ui, Icon::Refresh, "Refresh", INK, false).clicked() {
                action = Some(Action::Refresh);
            }
            if !creating
                && self.selection.path().is_some()
                && tool(ui, Icon::Search, "Find Broken", GOLD, false).clicked()
            {
                self.reset_preview();
                self.selection.find_broken();
            }
            if clearable {
                let label = if matches!(slot, Binding::Script(_)) {
                    "Remove Script"
                } else {
                    "Clear Reference"
                };
                if ui
                    .add_enabled_ui(blocked.is_none(), |ui| {
                        tool(ui, Icon::Close, label, GOLD, false)
                    })
                    .inner
                    .clicked()
                {
                    action = Some(Action::Clear);
                }
            }
            if wide {
                ui.separator();
                let width =
                    (ui.available_width() - if binding || creating { 265. } else { 4. }).max(160.);
                ui.allocate_ui(vec2(width, 27.), |ui| self.caption(ui, state, &mut action));
            }
            if !wide && (binding || creating) {
                return;
            }
            if binding || creating {
                self.submit(ui, ready, &mut action);
            }
        });
        if !wide && (binding || creating) {
            ui.horizontal(|ui| self.submit(ui, ready, &mut action));
        }
        let stale = self.selection.stale(state);
        if let Some(e) = blocked
            .as_ref()
            .or(self.error.as_ref())
            .or(missing.as_ref())
        {
            warning(ui, e);
        }
        let area = ui.available_rect_before_wrap();
        if !area.is_positive() {
            return action;
        }
        let mut files = area;
        let mut preview = area;
        let mut refs = None;
        if area.width() >= 740. {
            files.set_width((area.width() * if creating { 0.32 } else { 0.245 }).clamp(235., 420.));
            preview.min.x = files.right() + 14.;
            if wide && !creating {
                let mut r = area;
                r.min.x = (area.right() - area.width() * 0.31).max(preview.left() + 442.);
                preview.max.x = r.left() - 14.;
                refs = Some(r);
            }
        } else {
            files.set_height((area.height() * 0.32).clamp(88., 206.));
            preview.min.y = files.bottom() + 10.;
        }
        let child = |ui: &mut Ui, rect: egui::Rect, tag: &str| {
            let mut column =
                ui.new_child(egui::UiBuilder::new().id_salt((tag, slot)).max_rect(rect));
            column.shrink_clip_rect(rect);
            column
        };
        self.file_list(&mut child(ui, files, "files"), state, library);
        let mut enter = false;
        let mut details = child(ui, preview, "details");
        egui::ScrollArea::vertical()
            .id_salt("viewer")
            .auto_shrink([false, false])
            .show(&mut details, |ui| {
                if let Some((name, hint)) = self.selection.model_input() {
                    ui.label("Object name");
                    enter = super::super::scene_prompt::line_input(ui, name, hint, false);
                }
                self.details(ui, state);
                if !creating && refs.is_none() {
                    action = self.references(ui, state, stale).or(action.take());
                }
            });
        if let Some(rect) = refs {
            action = self
                .references(&mut child(ui, rect, "references"), state, stale)
                .or(action.take());
        }
        if ready && enter {
            return Some(Action::Apply);
        }
        action
    }

    fn references(&mut self, ui: &mut Ui, state: &EditorState, stale: bool) -> Option<Action> {
        if stale {
            ui.colored_label(GOLD, "Scene changed. Refresh to update references.");
            None
        } else {
            self.usage(ui, state)
        }
    }

    fn submit(&self, ui: &mut Ui, ready: bool, action: &mut Option<Action>) {
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let creating = matches!(self.selection.target, Target::Create(_));
            let label = if creating {
                "Create Object".to_owned()
            } else {
                format!("Apply {}", self.selection.slot().label())
            };
            if ui
                .add_enabled_ui(ready, |ui| {
                    tool(ui, icon_for(self.selection.slot()), &label, BLUE, true)
                })
                .inner
                .clicked()
            {
                *action = Some(Action::Apply);
            }
            if tool(ui, Icon::Close, "Cancel", MUTED, false).clicked() {
                *action = Some(Action::Close);
            }
        });
    }
}
