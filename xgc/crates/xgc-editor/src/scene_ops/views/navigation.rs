//! 层级导航只保存位置与输入目标。行数据、检索和选区始终取自当前场景。
use super::View;
use crate::{
    hierarchy::parenting::ParentTrail, scene_view::flags::Column, workspace_input::Clicks,
    EditorState,
};
use std::sync::Arc;
use xgc_base::{EntityId, EntityKey};
use xgc_world::World;

#[derive(Default)]
pub(super) struct Navigation {
    first: usize,
    page: Option<usize>,
    origin: Option<(usize, Option<EntityId>)>,
    trail: ParentTrail,
    clicks: Clicks,
    press: Arc<()>,
    hide_ids: bool,
}

impl Navigation {
    pub(super) fn interrupt(&mut self) {
        self.clicks = Clicks::default();
        Arc::make_mut(&mut self.press);
    }

    pub(super) fn park(&mut self) {
        self.interrupt();
        self.trail.clear();
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Row {
    pub id: EntityId,
    pub depth: usize,
    pub branch: bool,
    pub collapsed: bool,
    pub context: bool,
}

impl Row {
    /// 剪贴板使用完整整数。它与是否绘制编号、名称是否省略及当前选区无关。
    pub fn copy_id(self) -> String {
        self.id.raw().to_string()
    }
}

impl View {
    /// first 是整棵可见树中的行序，slot 是视口内的行序。布局层只取当前页。
    pub fn set_hierarchy_window(&mut self, first: usize, capacity: usize) {
        let first = first.min(self.outline.visible.len().saturating_sub(capacity));
        let nav = &mut self.navigation;
        if nav.page != Some(capacity) || nav.first != first {
            nav.interrupt();
        }
        nav.page = Some(capacity);
        nav.first = first;
    }

    pub fn first_row(&self) -> usize {
        self.navigation.first.min(
            self.outline
                .visible
                .len()
                .saturating_sub(self.navigation.page.unwrap_or(usize::MAX)),
        )
    }

    pub fn row(&self, slot: usize) -> Option<Row> {
        if self.navigation.page.is_some_and(|count| slot >= count) {
            return None;
        }
        let index = *self
            .outline
            .visible
            .get(self.first_row().checked_add(slot)?)?;
        let (id, depth, branch) = self.outline.rows[index];
        Some(Row {
            id,
            depth,
            branch,
            collapsed: self.objects.is_empty() && self.outline.collapsed(id),
            context: self.outline.context_row(index),
        })
    }

    pub fn show_ids(&mut self, visible: bool) {
        self.navigation.hide_ids = !visible;
    }

    pub fn row_id_label(&self, slot: usize) -> Option<String> {
        if self.navigation.hide_ids {
            return None;
        }
        self.row(slot).map(|r| format!("#{}", r.id))
    }

    pub fn interrupt_row_clicks(&mut self) {
        self.navigation.interrupt();
    }

    pub(super) fn remember_browse_position(&mut self) {
        self.navigation.origin = Some((self.first_row(), self.row(0).map(|r| r.id)));
    }

    pub(super) fn restore_browse_position(&mut self) {
        if let Some((offset, anchor)) = self.navigation.origin.take() {
            self.navigation.first = anchor
                .and_then(|id| self.outline.index(id))
                .unwrap_or(offset);
        }
    }

    pub(super) fn scroll_to_start(&mut self) {
        self.navigation.first = 0;
    }

    fn ensure_visible(&mut self, id: EntityId) {
        let Some(index) = self.outline.index(id) else {
            return;
        };
        let Some(page) = self.navigation.page.filter(|&p| p != 0) else {
            return;
        };
        let first = self.first_row();
        if index < first || index - first >= page {
            self.navigation.first = index.saturating_sub(page / 2);
        }
    }

    pub(super) fn reveal(&mut self, world: &World, id: Option<EntityId>) {
        self.navigation.park();
        self.navigation.origin = None;
        self.objects.clear();
        self.outline.leave_search();
        self.sync_rows(world);
        self.outline.unfiltered(world, id);
        if let Some(id) = id {
            self.ensure_visible(id);
        }
    }
}

impl EditorState {
    /// 搜索方向键只预览真实命中，不把祖先上下文当作结果。
    pub fn preview_object(&mut self, forward: bool) -> Option<EntityId> {
        self.edit_view(|state, view| {
            let id = view.outline.next_hit(state.selected(), forward)?;
            state.select(Some(id));
            view.navigation.park();
            view.ensure_visible(id);
            Some(id)
        })?
    }

    pub fn accept_object_search(&mut self) -> Option<EntityId> {
        self.edit_view(|state, view| {
            let id = view.outline.enter_target(state.selected())?;
            state.select(Some(id));
            view.reveal(state.world(), Some(id));
            Some(id)
        })?
    }

    /// 视口或其他面板定位时保留新选择，展开祖先并结束搜索预览。
    pub fn reveal_object(&mut self, id: Option<EntityId>) -> bool {
        if id.is_some_and(|id| self.world().key(id).is_none()) {
            return false;
        }
        self.select(id);
        if self.is_playing() {
            return true;
        }
        let mut view = self.take_view();
        view.reveal(self.world(), id);
        self.views.active = Some(view);
        true
    }

    /// 使用已注册的组件全名，原有名称和编号条件仍然有效。
    pub fn toggle_object_component(&mut self, name: &str) -> Result<(), String> {
        if self.is_playing() || self.component_registry().by_name(name).is_none() {
            return Err("Select a registered component outside Play.".into());
        }
        let token = format!("t:{name}");
        let query = self.views.active.as_deref().map_or("", View::object_query);
        let mut parts = query.split_whitespace().collect::<Vec<_>>();
        if parts.iter().any(|p| p.eq_ignore_ascii_case(&token)) {
            parts.retain(|p| !p.eq_ignore_ascii_case(&token));
        } else {
            parts.push(&token);
        }
        let query = parts.join(" ");
        self.search_objects(&query);
        Ok(())
    }

    pub fn visit_parent(&mut self) -> bool {
        self.edit_view(|state, view| {
            if !view.navigation.trail.up(state, &mut view.field_query) {
                return false;
            }
            view.follow_selection(state);
            true
        })
        .unwrap_or(false)
    }

    pub fn return_to_child(&mut self) -> bool {
        self.edit_view(|state, view| {
            let Some(query) = view.navigation.trail.back(state) else {
                return false;
            };
            view.field_query = query;
            view.follow_selection(state);
            true
        })
        .unwrap_or(false)
    }
}

impl View {
    fn follow_selection(&mut self, state: &EditorState) {
        let Some(id) = state.selected() else { return };
        self.navigation.interrupt();
        if self.objects.is_empty() {
            self.outline.unfiltered(state.world(), Some(id));
        }
        self.ensure_visible(id);
    }
}

/// 成员菜单绑定当时显示的行。滚动、切换筛选或打开另一个菜单后不能沿用旧命令。
pub struct InstanceMenu {
    member: crate::properties::Draft<EntityId>,
    press: Arc<()>,
    slot: usize,
}

impl EditorState {
    pub fn instance_menu(&mut self, slot: usize) -> Option<InstanceMenu> {
        self.with_scene_view(|state, view| {
            view.interrupt_row_clicks();
            let id = view.row(slot)?.id;
            state
                .world()
                .get::<xgc_world::PrefabInstance>(state.world().key(id)?)?;
            Some(InstanceMenu {
                member: crate::properties::Draft::new(state, id),
                press: view.navigation.press.clone(),
                slot,
            })
        })?
    }
}

impl InstanceMenu {
    pub(crate) fn member(self, state: &EditorState) -> Result<EntityId, &'static str> {
        const STALE: &str = "Object changed. Reopen the prefab menu.";
        let id = self.member.take(state).ok_or(STALE)?;
        let view = state.views.active.as_deref().ok_or(STALE)?;
        if !Arc::ptr_eq(&self.press, &view.navigation.press)
            || view.row(self.slot).is_none_or(|row| row.id != id)
        {
            return Err(STALE);
        }
        Ok(id)
    }

    pub fn select_root(self, state: &mut EditorState) -> Result<EntityId, &'static str> {
        let id = self.member(state)?;
        let root = state
            .world()
            .prefab_root(id)
            .map_err(|_| "Instance root unavailable.")?;
        if !state.reveal_object(Some(root)) {
            return Err("Instance root unavailable.");
        }
        Ok(root)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum RowPart {
    Body,
    Fold,
    Flag(Column),
}

/// 只在主键确实松开时传入。取消、失焦和拖动直接丢弃按下凭证。
pub struct RowClick {
    pub point: [f32; 2],
    pub time: f64,
    pub delay: f64,
    pub distance: f32,
    pub toggle: bool,
    pub range: bool,
}

pub struct RowPress {
    row: Row,
    part: RowPart,
    key: EntityKey,
    context: Arc<()>,
    press: Arc<()>,
    slot: usize,
    first: usize,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RowAction {
    Selected,
    Focus,
    Fold,
    Flag,
}

impl EditorState {
    pub fn press_hierarchy_row(&mut self, slot: usize, part: RowPart) -> Option<RowPress> {
        self.with_scene_view(|state, view| {
            Arc::make_mut(&mut view.navigation.press);
            let row = view.row(slot)?;
            if !view.accepts(row, part) {
                return None;
            }
            Some(RowPress {
                row,
                part,
                key: state.world().key(row.id)?,
                context: state.edit_context.clone(),
                press: view.navigation.press.clone(),
                slot,
                first: view.first_row(),
            })
        })?
    }
}

impl View {
    fn accepts(&self, row: Row, part: RowPart) -> bool {
        match part {
            RowPart::Body => true,
            RowPart::Fold => row.branch && self.objects.is_empty(),
            RowPart::Flag(col) => !self.flags.inherited(col, row.id),
        }
    }
}

impl RowPress {
    /// 消耗一次按下。实体槽复用、换场、重选、滚动或落在相邻开关上均不能提交。
    pub fn release(
        self,
        state: &mut EditorState,
        slot: usize,
        part: RowPart,
        click: RowClick,
    ) -> Option<RowAction> {
        // 过期释放不属于当前按下，不能同步或取消另一份视图中的新手势。
        let active = state.views.active.as_ref()?;
        if !Arc::ptr_eq(&self.press, &active.navigation.press) {
            return None;
        }
        state.edit_view(|state, view| {
            let id = self.row.id;
            if self.slot != slot
                || self.part != part
                || self.first != view.first_row()
                || view.row(slot) != Some(self.row)
                || !view.accepts(self.row, part)
                || !Arc::ptr_eq(&self.context, &state.edit_context)
                || state.world().key(id) != Some(self.key)
                || !click.point.into_iter().all(f32::is_finite)
                || !click.time.is_finite()
            {
                view.navigation.interrupt();
                return None;
            }
            let nav = &mut view.navigation;
            nav.clicks.advance();
            match part {
                RowPart::Body => {
                    nav.trail.clear();
                    let focus = !click.toggle
                        && !click.range
                        && nav.clicks.twice(
                            id.raw(),
                            click.point,
                            click.time,
                            false,
                            click.delay,
                            click.distance,
                        );
                    view.outline.choose(state, id, click.toggle, click.range);
                    if focus {
                        view.orbit.focus_selection(state);
                        Some(RowAction::Focus)
                    } else {
                        Some(RowAction::Selected)
                    }
                }
                RowPart::Fold => {
                    view.fold(id);
                    Some(RowAction::Fold)
                }
                RowPart::Flag(col) => {
                    view.toggle_flag(id, col);
                    Some(RowAction::Flag)
                }
            }
        })?
    }
}
