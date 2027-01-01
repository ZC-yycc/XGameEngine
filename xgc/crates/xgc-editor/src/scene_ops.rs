//! 项目场景切换：清单登记名 → 对应场景世界。
//!
//! 只有作者明确选择保存或放弃，才能离开有改动的场景。Play 期间一律拒绝。

use crate::{EditorState, SceneFile};
pub mod catalog;
pub mod changes;
pub mod copy;
pub mod draft;
pub mod form;
pub mod project;
pub mod recent;
pub mod settings;
#[cfg(test)]
mod tests;
pub mod views;
use std::path::Path;

pub fn display_path(path: &Path) -> String {
    let text = path.to_string_lossy();
    if let Some(unc) = text.strip_prefix(r"\\?\UNC\") {
        return format!(r"\\{unc}");
    }
    text.strip_prefix(r"\\?\").unwrap_or(&text).to_owned()
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum LeaveScene {
    RequireClean,
    Save,
    Discard,
}

impl EditorState {
    /// 项目登记的全部场景；单场景打开时为空。
    pub fn scenes(&self) -> impl ExactSizeIterator<Item = &str> {
        let files = self.project.as_ref().map_or(&[][..], |session| {
            session.manifest().scene_catalog.files.as_slice()
        });
        files.iter().map(|file| file.world.as_str())
    }

    /// 当前场景在项目清单里的名字；单场景打开时为 None。
    pub fn current_scene(&self) -> Option<&str> {
        self.scene.as_deref()
    }

    /// 切换到清单登记的另一关。
    ///
    /// 没有交互确认的调用者不能放弃草稿。
    pub fn open_scene(&mut self, scene: &str) -> Result<(), String> {
        self.replace_scene(scene, LeaveScene::RequireClean, None)
    }

    pub(super) fn replace_scene(
        &mut self,
        scene: &str,
        choice: LeaveScene,
        focus: Option<&crate::resource_ops::Usage>,
    ) -> Result<(), String> {
        self.ensure_can_leave()?;
        if self.is_playing() {
            return Err("Stop Play before switching scenes".into());
        }
        if self.is_dirty() && choice == LeaveScene::RequireClean {
            return Err("Save pending changes before switching scenes".to_string());
        }
        let session = self
            .project
            .as_ref()
            .ok_or_else(|| "Scene switching requires a project".to_string())?;
        // 先由会话校验路径和登记，保留非法路径的具体原因。比较身份与记住当前场景都用清单里的规范名。
        session
            .scene_path(scene)
            .map_err(|err| format!("Cannot read scene. {err}"))?;
        let world_name =
            xgc_base::path::normalize_project_relative(scene).map_err(|_| "Invalid scene path.")?;
        let scene = world_name.as_str();
        self.check_scene_binding(Some(scene))?;
        if focus.is_some_and(|row| row.prefab || row.source != scene) {
            return Err("Reference belongs to a different scene.".into());
        }
        if let Some(row) = focus {
            row.check_visit(self)?;
        }
        // 再次打开当前登记场景时，预读磁盘得到的是保存前的旧值。验证定位后保留本次编辑世界和历史。
        if choice == LeaveScene::Save && self.current_scene() == Some(scene) {
            if let Some(row) = focus {
                row.validate(&self.world)?;
            }
            self.save()?;
            if let Some(row) = focus {
                self.focus_resource(row.entity, row.slot);
            }
            return Ok(());
        }
        let (path, data, bytes) = session
            .load_scene_for_authoring(scene)
            .map_err(|err| format!("Cannot read scene. {err}"))?;
        let mut world = session.project_components().create_world();
        world
            .restore_world_data(&data)
            .map_err(|err| format!("Cannot restore world. {err}"))?;
        xgc_sim::HierarchySystem::refresh_scene_globals(&mut world);
        if let Some(row) = focus {
            row.validate(&world)?;
        }
        // 目标损坏时连当前保存点也不移动。保存失败时同样保留选区和两侧历史。
        if choice == LeaveScene::Save {
            self.save()?;
        }
        self.leave_view(choice == LeaveScene::Discard || self.current_scene() == Some(scene));
        self.invalidate_previews();
        *self.placement = Default::default();
        self.leave = Default::default();
        self.project_copy = None;
        self.prefab_review = None;
        self.resource_picker = None;
        if focus.is_none() {
            self.reference_return = None;
        }
        self.scene_context = Default::default();
        self.world = world;
        self.file = Some(SceneFile { path, bytes });
        self.scene = Some(world_name);
        self.select(None);
        self.inspector_pin = None;
        self.undo.clear();
        self.redo.clear();
        self.mark_saved();
        self.enter_view(focus);
        Ok(())
    }
}
