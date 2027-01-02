//! 同一工程中各场景的创作视图。切场只保存作者的选择和显示设置，返回时从已验证的世界重建派生数据。
use super::{
    draft::{Destination, Review},
    LeaveScene,
};
pub mod navigation;
use crate::{
    hierarchy::outline::Outline,
    resource_ops::{
        selection::{FieldTarget, Visit},
        Binding, Usage,
    },
    scene_view::{
        flags::{Column, SceneFlags},
        Orbit,
    },
    EditorState,
};
use std::{collections::HashMap, path::PathBuf, sync::Arc};
use xgc_base::EntityId;
use xgc_world::World;

#[derive(Default)]
pub(crate) struct Session {
    active: Option<Box<View>>,
    focus: Option<(FieldTarget, Arc<()>)>,
    saved: HashMap<PathBuf, Bookmark>,
    changed: bool,
}

impl Session {
    pub(crate) fn interrupt_row_clicks(&mut self) {
        if let Some(view) = self.active.as_mut() {
            view.interrupt_row_clicks();
        }
    }

    pub(crate) fn interrupt_navigation(&mut self) {
        if let Some(view) = self.active.as_mut() {
            view.navigation.park();
        }
    }

    /// 独占写入或替换整个世界后，新旧层级的版本号可能相同。
    pub(crate) fn invalidate_hierarchy(&mut self) {
        if let Some(view) = self.active.as_mut() {
            view.epoch = None;
            view.navigation.interrupt();
        }
    }
}

struct Bookmark {
    digest: String,
    selection: Vec<EntityId>,
    pin: Option<EntityId>,
    view: Option<Box<View>>,
}

pub struct View {
    pub orbit: Orbit,
    pub field_query: String,
    objects: String,
    navigation: navigation::Navigation,
    outline: Outline,
    flags: SceneFlags,
    epoch: Option<u64>,
}

impl View {
    fn new(world: &World) -> Self {
        Self {
            orbit: Orbit::from_world(world),
            field_query: String::new(),
            objects: String::new(),
            navigation: Default::default(),
            outline: Outline::default(),
            flags: SceneFlags::default(),
            epoch: None,
        }
    }

    fn park(&mut self) {
        self.orbit = self.orbit.bookmark();
        self.navigation.park();
        self.outline.park();
        self.flags.park();
        self.epoch = None;
    }

    fn sync_rows(&mut self, world: &World) -> bool {
        let epoch = world.hierarchy_epoch();
        let rebuild = self.epoch != Some(epoch);
        if rebuild {
            self.outline.rebuild(world);
            self.flags.rebuild(&self.outline.rows);
            self.epoch = Some(epoch);
        }
        rebuild
    }

    fn sync(&mut self, state: &mut EditorState) {
        let rebuild = self.sync_rows(state.world());
        if !self.objects.is_empty() {
            self.outline.search(state, &self.objects);
            self.outline.clear_filtered_selection(state);
        } else if rebuild {
            self.outline.refresh_visible();
        }
    }

    pub(crate) fn apply_scene_focus(
        &mut self,
        state: &EditorState,
        renderer: &mut xgc_render::Renderer,
        size: [u32; 2],
    ) -> Result<(), xgc_render::GpuError> {
        self.orbit
            .apply_focus(state, renderer, size, || &self.outline.rows)
    }

    pub fn object_query(&self) -> &str {
        &self.objects
    }
    pub fn outline(&self) -> &Outline {
        &self.outline
    }
    pub fn flags(&self) -> &SceneFlags {
        &self.flags
    }
    pub fn toggle_flag(&mut self, id: EntityId, column: Column) {
        self.flags.toggle(id, column, &self.outline.rows);
    }
    pub fn reset_flags(&mut self, col: Column) {
        self.flags.reset(col);
    }
    pub(crate) fn isolate(&mut self, roots: Vec<EntityId>) {
        self.flags.isolate(roots, &self.outline.rows);
    }
    pub(crate) fn lock_roots(&mut self, roots: &[EntityId], locked: bool) {
        self.flags.lock_roots(roots, locked, &self.outline.rows);
    }
    pub fn fold(&mut self, id: EntityId) {
        self.navigation.interrupt();
        self.outline.fold(id);
        if self.objects.is_empty() {
            self.outline.refresh_visible();
        }
    }
}

impl EditorState {
    fn take_view(&mut self) -> Box<View> {
        self.views
            .active
            .take()
            .unwrap_or_else(|| Box::new(View::new(self.world())))
    }

    fn take_synced_view(&mut self) -> Option<Box<View>> {
        if self.is_playing() {
            return None;
        }
        let mut view = self.take_view();
        view.sync(self);
        Some(view)
    }

    /// 试玩只读取原观察机位，不把运行世界同步到作者的视图中。
    pub(crate) fn play_observer(&self) -> Option<&Orbit> {
        self.views.active.as_ref().map(|view| &view.orbit)
    }

    /// 仅在创作时借出当前场景的视图，试玩世界不能覆盖它。
    pub fn scene_view(&mut self) -> Option<&mut View> {
        let view = self.take_synced_view()?;
        Some(self.views.active.insert(view).as_mut())
    }

    /// 视图与只读编辑世界必须来自同一次同步。观察机位和射线共用这份完整层级。
    pub fn with_scene_view<T>(&mut self, f: impl FnOnce(&Self, &mut View) -> T) -> Option<T> {
        self.edit_view(|state, view| f(state, view))
    }

    fn edit_view<T>(&mut self, f: impl FnOnce(&mut Self, &mut View) -> T) -> Option<T> {
        let mut view = self.take_synced_view()?;
        let result = f(self, &mut view);
        self.views.active = Some(view);
        Some(result)
    }

    /// 名称列可在两次视图更新之间被直接改写。删除操作必须再核对当下的可见选择。
    pub(crate) fn sync_filtered_selection(&mut self) {
        if self
            .views
            .active
            .as_ref()
            .is_some_and(|view| !view.objects.is_empty())
        {
            self.scene_view();
        }
    }

    pub fn scene_view_changed_on_disk(&self) -> bool {
        self.views.changed
    }

    pub fn search_objects(&mut self, query: &str) {
        if self.is_playing() {
            return;
        }
        let mut view = self.take_view();
        if query != view.objects {
            view.navigation.park();
        }
        if query.trim().is_empty() {
            view.objects.clear();
            view.outline.clear_search(self);
            view.sync_rows(self.world());
            view.outline.refresh_visible();
            view.restore_browse_position();
        } else {
            if view.objects.is_empty() {
                view.sync(self);
                view.remember_browse_position();
            }
            if query != view.objects {
                view.scroll_to_start();
            }
            query.clone_into(&mut view.objects);
            view.sync(self);
        }
        self.views.active = Some(view);
    }

    pub(super) fn leave_view(&mut self, discard: bool) {
        self.views.focus = None;
        let mut view = self.views.active.take();
        if discard || self.scene.is_none() {
            return;
        }
        let Some(file) = &self.file else { return };
        let selection = self.selection();
        if view.is_none() && selection.is_empty() && self.inspector_pin.is_none() {
            return;
        }
        if let Some(v) = &mut view {
            v.park();
        }
        // 保存并打开时使用刚写入的字节。外部改动不能替换当前选择所属的版本。
        self.views.saved.insert(
            file.path.clone(),
            Bookmark {
                digest: xgc_asset::content_digest(&file.bytes),
                selection,
                pin: self.inspector_pin,
                view,
            },
        );
    }

    pub(super) fn enter_view(&mut self, focus: Option<&Usage>) {
        self.views.changed = false;
        if let Some(file) = &self.file {
            if let Some(saved) = self.views.saved.remove(&file.path) {
                self.views.changed = saved.digest != xgc_asset::content_digest(&file.bytes);
                if !self.views.changed {
                    self.views.active = saved.view;
                    if focus.is_none() {
                        if saved
                            .selection
                            .iter()
                            .all(|&id| self.world.key(id).is_some())
                        {
                            self.select_many(saved.selection);
                        }
                        self.inspector_pin = saved.pin.filter(|&id| self.world.key(id).is_some());
                    }
                }
            }
        }
        if let Some(row) = focus {
            self.focus_resource(row.entity, row.slot);
        }
    }

    /// 选择器携带返回位置，跨场景时把原行交给已有的草稿审核。普通定位仍要求场景干净。
    pub fn locate_resource(&mut self, row: &Usage) -> Result<Visit, String> {
        row.begin_visit(self)?;
        if self.current_scene() != Some(row.source.as_str()) {
            if self.is_dirty() && self.can_return_to_references() {
                let next = Destination::Scene(row.source.clone(), Some(Box::new(row.clone())));
                return Ok(Visit::Confirm(Box::new(Review::new(next, self))));
            }
            self.replace_scene(&row.source, LeaveScene::RequireClean, Some(row))?;
        } else {
            row.check_visit(self)?;
            row.validate(&self.world)?;
            self.focus_resource(row.entity, row.slot);
        }
        if let Some(pin) = self.inspector_pin().filter(|&id| id != row.entity) {
            return Ok(Visit::InspectorLocked(pin));
        }
        Ok(Visit::Located)
    }

    pub(crate) fn focus_resource(&mut self, entity: EntityId, slot: Binding) {
        self.select(Some(entity));
        let mut view = self.take_view();
        view.reveal(self.world(), Some(entity));
        self.views.focus = None;
        if self.inspector_pin.is_none_or(|id| id == entity) {
            view.field_query = slot.component_name().into();
            self.views.focus = Some((
                FieldTarget::capture(self, slot, entity),
                self.edit_context.clone(),
            ));
        }
        self.views.active = Some(view);
    }

    /// 精确到脚本挂载序号。选区往返、撤销或后续编辑不能让旧焦点复活。
    pub fn focused_resource(&self) -> Option<(EntityId, Binding)> {
        let (field, edit) = self.views.focus.as_ref()?;
        (Arc::ptr_eq(edit, &self.edit_context)
            && self.inspected() == Some(field.entity)
            && self.views.active.as_ref()?.field_query == field.slot.component_name()
            && field.current(self))
        .then_some((field.entity, field.slot))
    }
}
