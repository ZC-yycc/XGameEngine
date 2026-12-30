//! 树缓存实体 ID 和展开状态，显示时按当前世界重取句柄。
use super::{theme::*, EditorApp, EntityId, MeshRenderer};
use eframe::egui::{self, pos2, vec2};
use std::collections::HashSet;
use xgc_world::{Camera, Name, Parent, PrefabInstance, UiElement, World};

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
    rename: Option<naming::Rename>,
    root_closed: bool,
    removal: Option<crate::hierarchy::Removal>,
    flags: visibility::Flags,
    saved_flags: Option<visibility::Flags>,
    pub(super) clipboard: Option<xgc_world::SceneBranch>,
    instances: instances::Instances,
    stamp: Option<(u64, Option<u64>)>,
    rows: Vec<(EntityId, usize, bool)>,
    collapsed: HashSet<EntityId>,
    visible: Vec<usize>,
    search: Option<search::Search>,
    visits: Vec<parents::Visit>,
    hide_id: bool,
    input: Option<egui::Id>,
    pub(super) menu_open: bool,
}

// 离开场景只保留显示选项和搜索起点。重新打开时从新世界构造树行和搜索命中。
pub(super) struct TreeView {
    root_closed: bool,
    collapsed: HashSet<EntityId>,
    flags: visibility::Flags,
    hide_id: bool,
    origin: Option<EntityId>,
}

impl Tree {
    pub(super) fn take_view(&mut self) -> TreeView {
        TreeView {
            root_closed: self.root_closed,
            collapsed: std::mem::take(&mut self.collapsed),
            flags: std::mem::take(&mut self.flags),
            hide_id: self.hide_id,
            origin: self.search.as_ref().and_then(|s| s.origin),
        }
    }

    pub(super) fn restore_view(&mut self, view: TreeView, filtering: bool) {
        self.root_closed = view.root_closed;
        self.collapsed = view.collapsed;
        self.flags = view.flags;
        self.hide_id = view.hide_id;
        if filtering {
            self.search.get_or_insert_default().origin = view.origin;
        }
    }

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
                self.search = None;
                self.collapsed.clear();
                self.visits.clear();
                self.root_closed = false;
                self.removal = None;
                // Play 首次进入从编辑状态继承开关，切关后隔离同号实体，退出时归还编辑状态。
                if stamp.1.is_none() {
                    self.flags = self.saved_flags.take().unwrap_or_default();
                } else if self.saved_flags.is_none() {
                    self.saved_flags = Some(self.flags.clone());
                } else {
                    self.flags = Default::default();
                }
            }
            if let Some(search) = &mut self.search {
                search.revision = None;
            }
            self.rebuild(world, stamp);
        }
    }

    /// 原始行按深度优先排列。搜索和折叠只影响 visible，不能裁掉选中分支的后代。
    pub(super) fn branch(&mut self, state: &super::EditorState, root: EntityId) -> Vec<EntityId> {
        self.refresh(state);
        crate::hierarchy::branch(&self.rows, root)
    }

    /// 按完整树顺序扫描一次，父子同选不重复。无论是否过滤或折叠，复制和取景使用相同成员。
    pub(super) fn selected_branches(
        &mut self,
        state: &super::EditorState,
        selection: &[EntityId],
    ) -> Result<Vec<Vec<EntityId>>, String> {
        let mut roots = state
            .world()
            .selection_roots(selection)?
            .into_iter()
            .collect::<HashSet<_>>();
        self.refresh(state);
        let mut result = Vec::with_capacity(roots.len());
        let mut rows = self.rows.iter().peekable();
        while let Some(&(id, depth, _)) = rows.next() {
            if roots.remove(&id) {
                let mut branch = vec![id];
                while let Some(&(member, _, _)) = rows.next_if(|row| row.1 > depth) {
                    branch.push(member);
                }
                result.push(branch);
            }
        }
        if !roots.is_empty() {
            return Err("Scene selection changed. Select the objects again.".into());
        }
        Ok(result)
    }

    fn rebuild(&mut self, world: &World, stamp: (u64, Option<u64>)) {
        crate::hierarchy::rebuild(&mut self.rows, world);
        self.flags.rebuild(&self.rows);
        self.stamp = Some(stamp);
    }

    fn unfiltered(&mut self, world: &World, reveal: Option<EntityId>) {
        if let Some(mut id) = reveal {
            for _ in 0..self.rows.len() {
                let Some(parent) = world.key(id).and_then(|k| world.get::<Parent>(k)) else {
                    break;
                };
                id = parent.entity;
                self.collapsed.remove(&id);
            }
        }
        self.visible.clear();
        let mut hidden_below = usize::MAX;
        for (i, &(id, depth, branch)) in self.rows.iter().enumerate() {
            if depth > hidden_below {
                continue;
            }
            hidden_below = if branch && self.collapsed.contains(&id) {
                depth
            } else {
                usize::MAX
            };
            self.visible.push(i);
        }
    }
}

impl EditorApp<'_> {
    pub(super) fn select_from_scene(&mut self, ids: Vec<EntityId>) {
        if !ids.is_empty() {
            self.tree.search = None;
            self.object_query.clear();
            self.tree.root_closed = false;
            // 展开框内物体的父链，否则下一帧树会清掉被折叠分支中的多选。
            if !self.tree.collapsed.is_empty() {
                let mut seen = HashSet::new();
                for &id in &ids {
                    let mut child = id;
                    while seen.insert(child) {
                        let world = self.state.world();
                        let Some(parent) = world.key(child).and_then(|k| world.get::<Parent>(k))
                        else {
                            break;
                        };
                        child = parent.entity;
                        self.tree.collapsed.remove(&child);
                    }
                }
            }
        }
        self.state.select_many(ids);
    }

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
        self.tree.clear_search(&mut self.state);
        self.object_query.clear();
        // 还原上次查看的位置，即使选择位于折叠分支里，也不在清空时展开它。
        self.last_selection = self.state.selected();
    }

    pub(super) fn reveal_object(&mut self, id: EntityId) {
        if self.state.world().key(id).is_some() {
            self.object_query.clear();
            self.tree.search = None;
            self.state.select(Some(id));
            self.last_selection = None;
        }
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
        let was_searching = self.tree.search.is_some();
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
        let query = self.object_query.trim().to_lowercase();
        if query.is_empty() {
            // 视口拾取和资产定位也会清空搜索，此时应保留外部指定的新对象。
            self.tree.search = None;
            return None;
        }
        let changed = self.tree.search(&self.state, &query);
        let selected = self.state.selected();
        if enter {
            if let Some(target) = self.tree.enter_target(selected) {
                self.reveal_object(target);
                edit.surrender_focus();
                return None;
            }
        }
        if up || down {
            if let Some(id) = self.tree.next_hit(selected, down) {
                self.state.select(Some(id));
                return Some(id);
            }
        }
        // 工具栏删除、预制体写回等命令都读取当前选择，不允许操作已被筛掉的对象。
        if selected.is_some_and(|id| !self.tree.visible.iter().any(|&i| self.tree.rows[i].0 == id))
        {
            self.state.select(None);
        }
        if changed {
            self.tree.visible.first().map(|&i| self.tree.rows[i].0)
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
        let count_area = heading_with(
            ui,
            Icon::Layers,
            self.windows
                .panel_title(super::windows::Tab::Hierarchy, title),
            |ui| {
                ui.add_enabled_ui(
                    !self.state.is_playing() && self.tree.removal.is_none(),
                    |ui| {
                        ui.menu_button("New", |ui| {
                            creating = true;
                            self.create_menu(ui);
                        });
                    },
                );
            },
        );
        if self.removal_review(ui) {
            return;
        }
        self.name_controls(ui);
        let target = self.object_filter(ui).or_else(|| self.name_target());
        if self.tree.isolating() {
            ui.horizontal(|ui| {
                icon(ui, Icon::Eye, GOLD);
                ui.colored_label(GOLD, "Isolated");
                if ui
                    .button("Exit Isolation")
                    .on_hover_text("Restore Scene visibility    Shift+H")
                    .clicked()
                {
                    self.toggle_isolation();
                }
            });
        }
        self.tree.menu_open |= creating;
        let selected = self.state.selected();
        let reveal = target.or_else(|| selected.filter(|_| selected != self.last_selection));
        self.last_selection = selected;
        let total = self.tree.rows.len();
        let filtering = self.tree.search.is_some();
        let count = if let Some(search) = &self.tree.search {
            format!("{} / {total}", search.hits.len())
        } else {
            self.tree.unfiltered(self.state.world(), reveal);
            total.to_string()
        };
        let group = self.visible_group();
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
        if self.tree.visible.is_empty() {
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
            if let Some(i) = self
                .tree
                .visible
                .iter()
                .position(|&idx| self.tree.rows[idx].0 == id)
            {
                area = area.vertical_scroll_offset(
                    (i as f32 * stride - ui.available_height() * 0.5).max(0.),
                );
            }
        }
        let mut action = None;
        area.show_rows(ui, stride, self.tree.visible.len(), |ui, rows| {
            for &i in &self.tree.visible[rows] {
                let (id, depth, has_children) = self.tree.rows[i];
                let Some(key) = self.state.world().key(id) else {
                    continue;
                };
                if let Some(draft) = self.tree.rename.as_mut().filter(|draft| draft.id == id) {
                    draft.inline(ui, stride);
                    continue;
                }
                let row = self.state.entity_row(id, key);
                let context = self
                    .tree
                    .search
                    .as_ref()
                    .is_some_and(|s| s.hits.binary_search(&i).is_err());
                let entry = row::Entry {
                    state: &self.state,
                    row,
                    depth,
                    stride,
                    context,
                    selected: selected == Some(id) || group.contains(&id),
                    collapsed: (has_children && !filtering)
                        .then(|| self.tree.collapsed.contains(&id)),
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
                row::Action::Toggle(column) => self.tree.toggle(id, column),
                row::Action::Fold => {
                    if !self.tree.collapsed.remove(&id) {
                        self.tree.collapsed.insert(id);
                    }
                }
                row::Action::Choose { focus } => {
                    self.choose_row(id, ui.input(|i| i.modifiers));
                    // 树内点击后保持行的位置，双击的第二次按下仍命中同一个对象。
                    self.last_selection = self.state.selected();
                    if focus && !self.state.is_playing() && self.state.selected() == Some(id) {
                        self.focus_selection();
                    }
                }
                row::Action::Copy => self.copy_object(Some(id)),
                row::Action::Duplicate => self.duplicate_objects(Some(id)),
                row::Action::Group => self.group_objects(),
                row::Action::Isolate => self.toggle_isolation(),
                row::Action::LockPicking(locked) => self.lock_picking(locked),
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
