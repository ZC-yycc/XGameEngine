//! 同一工程中各场景的创作视图。切场只保存作者的选择和显示设置，返回时从已验证的世界重建派生数据。
use super::LeaveScene;
use crate::{
    hierarchy::outline::Outline,
    resource_ops::Usage,
    scene_view::{
        flags::{Column, SceneFlags},
        Orbit,
    },
    EditorState,
};
use std::{collections::HashMap, path::PathBuf};
use xgc_base::EntityId;
use xgc_world::World;

#[derive(Default)]
pub(crate) struct Session {
    active: Option<Box<View>>,
    saved: HashMap<PathBuf, Bookmark>,
    changed: bool,
}

impl Session {
    /// 独占写入或替换整个世界后，新旧层级的版本号可能相同。
    pub(crate) fn invalidate_hierarchy(&mut self) {
        if let Some(view) = self.active.as_mut() {
            view.epoch = None;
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
            outline: Outline::default(),
            flags: SceneFlags::default(),
            epoch: None,
        }
    }

    fn park(&mut self) {
        self.orbit = self.orbit.bookmark();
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

    fn sync(&mut self, state: &EditorState) {
        let rebuild = self.sync_rows(state.world());
        if !self.objects.is_empty() {
            self.outline.search(state, &self.objects);
        } else if rebuild {
            self.outline.refresh_visible();
        }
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
    pub fn fold(&mut self, id: EntityId) {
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

    /// 仅在创作时借出当前场景的视图，试玩世界不能覆盖它。
    pub fn scene_view(&mut self) -> Option<&mut View> {
        if self.is_playing() {
            return None;
        }
        let mut view = self.take_view();
        view.sync(self);
        Some(self.views.active.insert(view).as_mut())
    }

    pub fn scene_view_changed_on_disk(&self) -> bool {
        self.views.changed
    }

    pub fn search_objects(&mut self, query: &str) {
        if self.is_playing() {
            return;
        }
        let mut view = self.take_view();
        if query.trim().is_empty() {
            view.objects.clear();
            view.outline.clear_search(self);
            view.sync_rows(self.world());
            view.outline.refresh_visible();
        } else {
            query.clone_into(&mut view.objects);
            view.sync(self);
        }
        self.views.active = Some(view);
    }

    pub(super) fn leave_view(&mut self, discard: bool) {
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
            self.focus_usage(row);
        }
    }

    /// 跨场定位沿用普通切场的草稿保护。有改动时由离开确认携带原引用再验证。
    pub fn locate_resource(&mut self, row: &Usage) -> Result<(), String> {
        if self.is_playing() || row.prefab {
            return Err("Select a scene reference outside Play.".into());
        }
        if self.current_scene() != Some(row.source.as_str()) {
            return self.replace_scene(&row.source, LeaveScene::RequireClean, Some(row));
        }
        row.validate(&self.world)?;
        self.focus_usage(row);
        Ok(())
    }

    pub(super) fn focus_usage(&mut self, row: &Usage) {
        self.select(Some(row.entity));
        let mut view = self.take_view();
        view.objects.clear();
        view.outline.leave_search();
        view.sync_rows(self.world());
        view.outline.unfiltered(self.world(), Some(row.entity));
        if self.inspector_pin.is_none_or(|id| id == row.entity) {
            view.field_query = row.slot.component_name().into();
        }
        self.views.active = Some(view);
    }
}
