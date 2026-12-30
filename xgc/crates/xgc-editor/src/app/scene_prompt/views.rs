//! 场景页签只记本工程会话的观察状态。世界、文件和命令历史仍由当前场景独占。
use super::super::{navigation::Orbit, outliner::TreeView, EditorApp, EntityId};
use crate::SceneFile;
use std::{collections::HashMap, path::PathBuf};

#[derive(Default)]
pub(in crate::app) struct Views(HashMap<PathBuf, View>);

struct View {
    digest: String,
    orbit: Orbit,
    objects: String,
    fields: String,
    tree: TreeView,
    selection: Vec<EntityId>,
    pin: Option<EntityId>,
}

impl EditorApp<'_> {
    // 切换成功后才移交旧页状态。Save and Open 必须取保存后的字节，否则第一次返回就会失效。
    pub(super) fn remember_view(
        &mut self,
        file: SceneFile,
        selection: Vec<EntityId>,
        pin: Option<EntityId>,
    ) {
        self.scene_views.0.insert(
            file.path,
            View {
                digest: xgc_asset::content_digest(&file.bytes),
                orbit: self.orbit.bookmark(),
                objects: std::mem::take(&mut self.object_query),
                fields: std::mem::take(&mut self.field_query),
                tree: self.tree.take_view(),
                selection,
                pin,
            },
        );
    }

    pub(super) fn return_to_view(&mut self, locating: bool) {
        let Some(file) = &self.state.file else { return };
        let Some(view) = self.scene_views.0.remove(&file.path) else {
            return;
        };
        if view.digest != xgc_asset::content_digest(&file.bytes) {
            self.status = Some("Scene changed on disk. Opened with a fresh view.".into());
            return;
        }
        self.orbit = view.orbit;
        // 引用定位沿用该场景的拾取保护，旧查询和检查器锁不能挡住明确指定的新目标。
        self.tree
            .restore_view(view.tree, !locating && !view.objects.trim().is_empty());
        if locating {
            return;
        }
        self.object_query = view.objects;
        self.field_query = view.fields;
        if view
            .selection
            .iter()
            .all(|&id| self.state.world().key(id).is_some())
        {
            self.state.select_many(view.selection);
        }
        self.state.inspector_pin = view.pin.filter(|&id| self.state.world().key(id).is_some());
    }
}
