//! 工作区允许在选择文件时继续编辑。刷新只能更新文件信息，不能把旧的写入意图移到新槽位。
use super::*;
use xgc_world::Script;

#[derive(PartialEq)]
pub(super) struct BindingSnapshot {
    pub(super) id: EntityId,
    revision: Option<u64>,
    raw: Option<String>,
    mounts: Option<Vec<String>>,
}

impl BindingSnapshot {
    pub(super) fn read(state: &EditorState, slot: Binding, id: EntityId) -> Self {
        let world = state.world();
        let mounts = if matches!(slot, Binding::Script(_)) {
            world
                .key(id)
                .and_then(|key| world.get::<Script>(key))
                .map(|s| s.paths.clone())
        } else {
            None
        };
        Self {
            id,
            revision: world.entity_revision(id),
            raw: slot.current(state, id).map(str::to_owned),
            mounts,
        }
    }

    pub(super) fn current(&self, state: &EditorState, slot: Binding) -> bool {
        let id = self.id;
        let world = state.world();
        self.raw.is_some()
            && self.revision == world.entity_revision(id)
            && self.raw.as_deref() == slot.current(state, id)
            && self.mounts.as_ref().is_none_or(|paths| {
                world
                    .key(id)
                    .and_then(|key| world.get::<Script>(key))
                    .is_some_and(|s| s.paths == *paths)
            })
    }
}

impl Picker {
    pub(in crate::app) fn draft(&self) -> Option<(&'static str, &'static str)> {
        if self.script.as_ref().is_some_and(create::Draft::dirty) {
            Some(("Script draft", "Create or discard the script draft first"))
        } else if matches!(&self.target,Target::Create{name} if !name.is_empty()) {
            Some(("Model draft", "Create or cancel the model draft first"))
        } else {
            None
        }
    }

    pub(super) fn can_reselect(&self, state: &EditorState) -> bool {
        let rows = self.target.bindings();
        rows.len() > 1
            && !state.is_playing()
            && state.inspector_pin().is_none()
            && rows.iter().all(|row| row.current(state, self.slot))
    }

    pub(super) fn blocked(&self, state: &EditorState) -> Option<String> {
        if state.is_playing() && !matches!(self.target, Target::References) {
            return Some("Read-only during Play".into());
        }
        let Target::Bind(rows) = &self.target else {
            return None;
        };
        if let Some(row) = rows.iter().find(|row| !row.current(state, self.slot)) {
            return Some(format!(
                "Target #{} changed. Reopen the field in Inspector.",
                row.id
            ));
        }
        if let [row] = rows.as_slice() {
            if state.inspected() != Some(row.id)
                || (state.inspector_pin().is_none() && !state.group().is_empty())
            {
                return Some(format!(
                    "Select #{} in Inspector to apply this change.",
                    row.id
                ));
            }
        } else {
            // 重选相同对象允许顺序不同。数量相等本身不能证明写入目标相同。
            let selected = state.group();
            if state.inspector_pin().is_some() {
                return Some("Unlock Inspector to restore the original selection.".into());
            }
            if rows.len() != selected.len()
                || !rows.iter().map(|r| r.id).eq(selected.iter().copied()) && {
                    let ids: std::collections::HashSet<_> = selected.iter().copied().collect();
                    !rows.iter().all(|r| ids.contains(&r.id))
                }
            {
                return Some(format!(
                    "Select the original {} objects in Inspector.",
                    rows.len()
                ));
            }
        }
        None
    }

    fn file_list(&mut self, ui: &mut Ui, state: &EditorState, library: &Library) {
        let slot = self.slot;
        if matches!(slot, Binding::Script(_))
            && self.target.entity().is_some()
            && !state.is_playing()
            && ui
                .add_sized(
                    vec2(ui.available_width(), 24.),
                    egui::Button::new("New Lua Script"),
                )
                .clicked()
        {
            self.script = Some(create::Draft::default());
        }
        let filter = search(
            ui,
            &mut self.query,
            &format!("Search {} paths", slot.label()),
        );
        let query = self.query.trim().to_lowercase();
        let paths: Vec<_> = library
            .paths(slot)
            .filter(|p| query.is_empty() || p.to_lowercase().contains(&query))
            .collect();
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
                let chosen = self.path.as_deref() == Some(path);
                if ui
                    .add_sized(
                        vec2(ui.available_width(), 22.),
                        egui::Button::new(label).selected(chosen).truncate(),
                    )
                    .on_hover_text(path)
                    .clicked()
                {
                    self.choose(state, path.to_owned());
                }
            }
        });
    }

    fn caption(&self, ui: &mut Ui, state: &EditorState, action: &mut Option<Action>) {
        let slot = self.slot;
        icon(ui, icon_for(slot), BLUE);
        match &self.target {
            Target::References => {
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
                            Binding::Clip,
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
            Target::Create { .. } => {
                ui.strong("Add Model");
            }
            Target::Bind(rows) => {
                let [row] = rows.as_slice() else {
                    let label = match slot {
                        Binding::Script(Some(i)) => format!("Script {}", i + 1),
                        Binding::Script(None) => "Add Script".into(),
                        _ => format!("Select {}", slot.label()),
                    };
                    ui.strong(label);
                    ui.menu_button(format!("{} objects", rows.len()), |ui| {
                        ui.set_width(244.);
                        ui.label(slot.qualified());
                        egui::ScrollArea::vertical().max_height(180.).show_rows(
                            ui,
                            ui.spacing().interact_size.y,
                            rows.len(),
                            |ui, range| {
                                for row in &rows[range] {
                                    let id = row.id;
                                    let name = state
                                        .world()
                                        .key(id)
                                        .map(|k| state.entity_row(id, k).name)
                                        .unwrap_or_else(|| "Missing".into());
                                    let line = format!("#{id}  {name}");
                                    ui.add(egui::Label::new(&line).truncate())
                                        .on_hover_text(line);
                                }
                            },
                        );
                    });
                    return;
                };
                let id = row.id;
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
        if self.script.is_some() {
            return self.draw_script(ui, state);
        }
        // 阅读占用原停靠区，留住候选和原槽位，避免在源码中寻找文字时触发替换或移除。
        if let (Some(reader), Some(path), Some(Ok(Preview::Script(script)))) =
            (&mut self.reader, &self.path, &self.preview)
        {
            let (back, refresh) = reader.draw(ui, path, script);
            if back {
                self.reader = None;
            }
            return refresh.then_some(Action::Refresh);
        }
        let mut action = None;
        let creating = matches!(self.target, Target::Create { .. });
        let binding = matches!(self.target, Target::Bind(_));
        let slot = self.slot;
        let mut values = self
            .target
            .bindings()
            .iter()
            .filter_map(|b| b.raw.as_deref())
            .filter(|s| !s.is_empty());
        let clearable =
            values.clone().next().is_some() || binding && matches!(slot, Binding::Script(Some(_)));
        let missing = values
            .find(|s| library.resolve(slot, s).is_none())
            .map(|s| format!("File missing or not indexed    {s}"));
        let blocked = self.blocked(state);
        let ready = blocked.is_none()
            && self
                .preview
                .as_ref()
                .is_some_and(|p| p.as_ref().is_ok_and(|p| p.error().is_none()))
            && self
                .path
                .as_deref()
                .is_some_and(|p| library.reference(p).is_ok())
            && self.error.is_none();
        let wide = ui.available_width() >= 1000.;
        if !wide {
            ui.horizontal(|ui| self.caption(ui, state, &mut action));
        }
        ui.horizontal(|ui| {
            if tool(ui, Icon::Refresh, "Refresh", INK, false).clicked() {
                action = Some(Action::Refresh);
            }
            if !creating
                && self.path.is_some()
                && tool(ui, Icon::Search, "Find Broken", GOLD, false).clicked()
            {
                self.audition = Default::default();
                self.groups = Default::default();
                self.path = None;
                self.preview = None;
                self.lit = None;
                self.geometry = Default::default();
                self.error = None;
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
        let stale = !creating && !state.is_playing() && self.revision != state.world().revision();
        if let Some(e) = blocked
            .as_ref()
            .or(self.error.as_ref())
            .or(missing.as_ref())
        {
            if blocked.is_some() && self.can_reselect(state) {
                ui.horizontal(|ui| {
                    let tip = "Clear the Hierarchy search and restore the original selection";
                    if ui.button("Reselect").on_hover_text(tip).clicked() {
                        action = Some(Action::Reselect);
                    }
                    ui.colored_label(GOLD, e);
                });
            } else {
                warning(ui, e);
            }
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
                if let Target::Create { name } = &mut self.target {
                    ui.label("Object name");
                    enter = super::super::scene_prompt::line_input(
                        ui,
                        name,
                        self.path.as_deref().map(model_name).unwrap_or_default(),
                        false,
                    );
                }
                self.details(ui, state, library);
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
            return Some(Action::Create);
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
            let creating = matches!(self.target, Target::Create { .. });
            let label = if creating {
                "Create Object".to_owned()
            } else {
                format!("Apply {}", self.slot.label())
            };
            if ui
                .add_enabled_ui(ready, |ui| {
                    tool(ui, icon_for(self.slot), &label, BLUE, true)
                })
                .inner
                .clicked()
            {
                *action = Some(if creating {
                    Action::Create
                } else {
                    Action::Apply
                });
            }
            if tool(ui, Icon::Close, "Cancel", MUTED, false).clicked() {
                *action = Some(Action::Close);
            }
        });
    }
}
