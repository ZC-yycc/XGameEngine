//! 项目场景切换：清单登记名 → 对应场景世界。
//!
//! 只有作者明确选择保存或放弃，才能离开有改动的场景。Play 期间一律拒绝。

use crate::{EditorState, SceneFile};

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
        self.replace_scene(scene, LeaveScene::RequireClean)
    }

    pub(super) fn replace_scene(&mut self, scene: &str, choice: LeaveScene) -> Result<(), String> {
        if self.is_playing() {
            return Err("Play 期间不能切换场景".into());
        }
        if self.is_dirty() && choice == LeaveScene::RequireClean {
            return Err("有未保存改动，先保存再切换场景".to_string());
        }
        let session = self
            .project
            .as_ref()
            .ok_or_else(|| "当前不是项目，无法切换场景".to_string())?;
        let (path, data, bytes) = session
            .load_scene_for_authoring(scene)
            .map_err(|err| format!("读取场景失败：{err}"))?;
        let mut world = session.project_components().create_world();
        world
            .restore_world_data(&data)
            .map_err(|err| format!("恢复世界失败：{err}"))?;
        xgc_sim::HierarchySystem::refresh_scene_globals(&mut world);
        // 目标损坏时连当前保存点也不移动。保存失败时同样保留选区和两侧历史。
        if choice == LeaveScene::Save {
            self.save()?;
        }
        self.world = world;
        self.file = Some(SceneFile { path, bytes });
        self.scene = Some(scene.to_string());
        self.selected = None;
        self.undo.clear();
        self.redo.clear();
        self.mark_saved();
        Ok(())
    }
}
