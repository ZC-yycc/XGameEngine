//! 树缓存实体 ID 和展开状态，显示时按当前世界重取句柄。
use super::{theme::*, EditorApp, EntityId, MeshRenderer};
use crate::hierarchy::outline::Outline;
use eframe::egui::{self, pos2, vec2};
use xgc_world::{Camera, PrefabInstance, UiElement, World};

mod create;
pub(super) use create::NewObject;
mod instances;
mod naming;
mod parenting;
mod parents;
mod removal;
mod row;
mod search;
mod visibility;

fn scroll_style(ui: &mut egui::Ui) {
    let bar = &mut ui.spacing_mut().scroll;
    bar.floating_width = 3.;
    bar.bar_width = 8.;
    bar.dormant_handle_opacity = 0.45;
}

#[derive(Default)]
pub(super) struct Tree {
    rename: Option<naming::NameEditor>,
    root_closed: bool,
    removal: Option<crate::hierarchy::Removal>,
    pub(super) flags: crate::scene_view::flags::SceneFlags,
    clipboard: Option<crate::authoring::Clipboard>,
    pub(super) instances: crate::prefab_ops::instances::Instances,
    stamp: Option<(u64, Option<u64>)>,
    outline: Outline,
    pub(super) trail: crate::hierarchy::parenting::ParentTrail,
    hide_id: bool,
    input: Option<egui::Id>,
    pub(super) menu_open: bool,
}

impl Tree {
    pub(super) fn refresh_sources(&mut self) {
        self.instances = Default::default();
    }

    fn refresh(&mut self, state: &super::EditorState) {
        let world = state.world();
        let stamp = (world.hierarchy_epoch(), state.play_scene_generation());
        self.instances.refresh(state, self.stamp != Some(stamp));
        if self.stamp != Some(stamp) {
            if self
                .stamp
                .is_some_and(|(_, generation)| generation != stamp.1)
            {
                self.outline = Outline::default();
                self.trail.clear();
                self.root_closed = false;
                self.removal = None;
                self.flags.switch_scene(stamp.1.is_some());
            }
            self.outline.rebuild(world);
            self.flags.rebuild(&self.outline.rows);
            self.stamp = Some(stamp);
        }
    }

    /// 原始行按深度优先排列。搜索和折叠只影响 visible，不能裁掉选中分支的后代。
    pub(super) fn rows_for(&mut self, state: &super::EditorState) -> &[(EntityId, usize, bool)] {
        self.refresh(state);
        &self.outline.rows
    }

    pub(super) fn branch(&mut self, state: &super::EditorState, root: EntityId) -> Vec<EntityId> {
        crate::hierarchy::branch(self.rows_for(state), root)
    }
}

impl EditorApp<'_> {
    pub(super) fn show_tree(&mut self) {
        use super::windows::Tab;
        self.immersive = false;
        if !self.windows.visible(Tab::Hierarchy) {
            self.windows.restore();
            if self.windows.docked(Tab::Hierarchy) {
                self.open_tab(Tab::Hierarchy);
            } else {
                self.windows.reopen_tree();
            }
        }
    }

    pub(super) fn cancel_object_search(&mut self) {
        if self.tree.outline.matches().is_some() {
            self.tree.outline.clear_search(&mut self.state);
            self.tree.trail.clear();
        }
        self.object_query.clear();
        // 还原上次查看的位置，即使选择位于折叠分支里，也不在清空时展开它。
        self.last_selection = self.state.selected();
    }

    pub(super) fn reveal_object(&mut self, id: EntityId) {
        if self.state.world().key(id).is_some() {
            self.object_query.clear();
            self.tree.outline.leave_search();
            self.state.select(Some(id));
            self.last_selection = None;
        }
    }

    /// 层级可以选中其他实例，但不能把定位条件写入锁定对象。
    pub(super) fn reveal_inspected_object(&mut self, id: EntityId) -> bool {
        self.reveal_object(id);
        if let Some(pin) = self.state.inspector_pin().filter(|pin| *pin != id) {
            self.status = Some(format!(
                "Selected #{id}    Inspector locked to #{pin}. Unlock to follow selection."
            ));
            return false;
        }
        true
    }

    fn object_filter(&mut self, ui: &mut egui::Ui) -> Option<EntityId> {
        let key = |key| ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, key));
        let focused = !self.tree.menu_open
            && self
                .tree
                .input
                .is_some_and(|id| ui.memory(|m| m.has_focus(id)));
        let escape = focused && key(egui::Key::Escape);
        let enter = focused && key(egui::Key::Enter);
        let down = focused && key(egui::Key::ArrowDown);
        let up = focused && key(egui::Key::ArrowUp);
        let was_searching = self.tree.outline.matches().is_some();
        let edit = ui
            .horizontal(|ui| {
                let width = (ui.available_width() - 50.).max(56.);
                let mut edit = ui
                    .allocate_ui(vec2(width, 26.), |ui| {
                        ui.set_width(width);
                        search(ui, &mut self.object_query, "Search objects").on_hover_text(
                            "Name, #ID or t:component. Arrow keys preview, Enter selects, Esc returns.",
                        )
                    })
                    .inner;
                let previous = self.object_query.len();
                self.tree.menu_open = search::filter_menu(
                    ui,
                    &self.state,
                    &mut self.object_query,
                    &mut self.tree.hide_id,
                    &mut self.tree.flags,
                );
                if previous != 0 && self.object_query.is_empty() {
                    edit.mark_changed();
                }
                edit
            })
            .inner;
        self.tree.input = Some(edit.id);
        if escape || (was_searching && self.object_query.trim().is_empty() && edit.changed()) {
            edit.surrender_focus();
            self.cancel_object_search();
        }
        let query = self.object_query.trim();
        if query.is_empty() {
            // 视口拾取和资产定位也会清空搜索，此时应保留外部指定的新对象。
            self.tree.outline.leave_search();
            return None;
        }
        let changed = self.tree.outline.search(&self.state, query);
        let selected = self.state.selected();
        if enter {
            if let Some(target) = self.tree.outline.enter_target(selected) {
                self.reveal_object(target);
                edit.surrender_focus();
                return None;
            }
        }
        if up || down {
            if let Some(id) = self.tree.outline.next_hit(selected, down) {
                self.state.select(Some(id));
                return Some(id);
            }
        }
        // 工具栏删除、预制体写回等命令都读取当前选择，不允许操作已被筛掉的对象。
        self.tree.outline.clear_filtered_selection(&mut self.state);
        if changed {
            self.tree
                .outline
                .visible
                .first()
                .map(|&i| self.tree.outline.rows[i].0)
        } else {
            None
        }
    }

    pub(super) fn hierarchy(&mut self, ui: &mut egui::Ui) {
        self.hierarchy_rows(ui);
        self.finish_name(ui);
    }

    fn hierarchy_rows(&mut self, ui: &mut egui::Ui) {
        self.tree.refresh(&self.state);
        let mut creating = false;
        let title = if self.windows.visible(super::windows::Tab::Hierarchy) {
            "Objects"
        } else {
            "Hierarchy"
        };
        let count_area = heading(ui, Icon::Layers, title, |ui| {
            ui.add_enabled_ui(
                !self.state.is_playing() && self.tree.removal.is_none(),
                |ui| {
                    ui.menu_button("New", |ui| {
                        creating = true;
                        self.create_menu(ui);
                    });
                },
            );
        });
        if self.removal_review(ui) {
            return;
        }
        self.name_controls(ui);
        let target = self.object_filter(ui).or_else(|| self.name_target());
        self.tree.menu_open |= creating;
        let selected = self.state.selected();
        let reveal = target.or_else(|| selected.filter(|_| selected != self.last_selection));
        self.last_selection = selected;
        let total = self.tree.outline.rows.len();
        let filtering = self.tree.outline.matches().is_some();
        let count = if let Some(matches) = self.tree.outline.matches() {
            format!("{matches} / {total}")
        } else {
            self.tree.outline.unfiltered(self.state.world(), reveal);
            total.to_string()
        };
        let group = self.tree.outline.visible_group(&mut self.state);
        heading_count(
            ui,
            count_area,
            if group.is_empty() {
                count
            } else {
                format!("{} selected", group.len())
            },
        );
        if self.scene_root(ui, filtering) {
            self.blank_area(ui);
            return;
        }
        if self.tree.outline.visible.is_empty() {
            ui.colored_label(
                MUTED,
                if filtering {
                    "No matching objects"
                } else {
                    "Empty scene"
                },
            );
            self.blank_area(ui);
            return;
        }
        let stride = 24.;
        scroll_style(ui);
        ui.spacing_mut().item_spacing.y = 0.;
        let mut area = egui::ScrollArea::vertical()
            .id_salt(("objects", filtering, self.state.play_scene_generation()))
            .auto_shrink([false, true]);
        if let Some(id) = reveal {
            if let Some(i) = self.tree.outline.index(id) {
                area = area.vertical_scroll_offset(
                    (i as f32 * stride - ui.available_height() * 0.5).max(0.),
                );
            }
        }
        let mut action = None;
        area.show_rows(ui, stride, self.tree.outline.visible.len(), |ui, rows| {
            for &i in &self.tree.outline.visible[rows] {
                let (id, depth, has_children) = self.tree.outline.rows[i];
                let Some(key) = self.state.world().key(id) else {
                    continue;
                };
                if let Some(draft) = self
                    .tree
                    .rename
                    .as_mut()
                    .filter(|draft| draft.rename.id == id)
                {
                    draft.inline(ui, stride);
                    continue;
                }
                let row = self.state.entity_row(id, key);
                let context = self.tree.outline.context_row(i);
                let entry = row::Entry {
                    state: &self.state,
                    row,
                    depth,
                    stride,
                    context,
                    selected: selected == Some(id) || group.contains(&id),
                    collapsed: (has_children && !filtering)
                        .then(|| self.tree.outline.collapsed(id)),
                    instance: self
                        .state
                        .world()
                        .get::<PrefabInstance>(key)
                        .map(|link| self.tree.instances.describe(&self.state, id, link)),
                    symbol: row::symbol(self.state.world(), key),
                    hide_id: self.tree.hide_id,
                    // HUD 的独立画布不走场景拾取，纯界面行不提供无效的视口开关。
                    flags: (!self.state.world().has::<UiElement>(key)
                        || self.state.world().has::<MeshRenderer>(key))
                    .then_some(&self.tree.flags),
                };
                let (choice, menu_open) = entry.draw(ui, filtering, !self.state.is_playing());
                self.tree.menu_open |= menu_open;
                if let Some(request) = choice {
                    action = Some((id, request));
                }
            }
        });
        self.blank_area(ui);
        if let Some((id, request)) = action {
            match request {
                row::Action::Move(item) => self.drop_row(item, Some(id)),
                row::Action::Toggle(column) => {
                    self.tree.flags.toggle(id, column, &self.tree.outline.rows)
                }
                row::Action::Fold => self.tree.outline.fold(id),
                row::Action::Choose { focus } => {
                    let mods = ui.input(|i| {
                        super::clicks::releases(i)
                            .next_back()
                            .map_or(i.modifiers, |(_, mods)| mods)
                    });
                    self.tree.outline.choose(
                        &mut self.state,
                        id,
                        mods.command || mods.ctrl,
                        mods.shift,
                    );
                    // 树内点击后保持行的位置，双击的第二次按下仍命中同一个对象。
                    self.last_selection = self.state.selected();
                    if focus && !self.state.is_playing() && self.state.selected() == Some(id) {
                        self.focus_selection();
                    }
                }
                row::Action::Copy => self.copy_object(id),
                row::Action::Rename => self.begin_name(id),
                row::Action::Reveal => self.reveal_object(id),
                row::Action::Root => match self.state.world().prefab_root(id) {
                    Ok(root) => self.reveal_object(root),
                    Err(err) => self.status = Some(err),
                },
                row::Action::Source => self.locate_prefab(id),
            }
            ui.ctx().request_repaint();
        }
    }
}
