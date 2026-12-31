//! 项目场景切换：清单登记名 → 对应场景世界。
//!
//! 只有作者明确选择保存或放弃，才能离开有改动的场景。Play 期间一律拒绝。

use crate::{EditorState, SceneFile};
use std::path::Path;

pub(crate) fn display_path(path: &Path) -> String {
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
    /// 与单场景另存分开。只有副本能按原场景登记重新打开时，才替换整个编辑会话。
    pub fn save_project_as(
        &mut self,
        destination: impl AsRef<std::path::Path>,
    ) -> Result<(), String> {
        let review = self.review_project_copy(destination.as_ref())?;
        if review.scene_conflict() {
            return Err("Scene changed on disk. Review the draft in Save Project As.".into());
        }
        self.accept_project_copy(&review)
    }

    pub(crate) fn review_project_copy(
        &self,
        destination: &std::path::Path,
    ) -> Result<xgc_store::project::CopyReview, String> {
        if self.is_playing() {
            return Err("Stop Play before saving a project copy".into());
        }
        let (Some(project), Some(scene), Some(file)) = (&self.project, &self.scene, &self.file)
        else {
            return Err("Open a registered project scene first".into());
        };
        let draft = self.is_dirty().then(|| self.world.world_data());
        project
            .review_copy(destination, scene, &file.path, &file.bytes, draft.as_ref())
            .map_err(|err| err.to_string())
    }

    pub(crate) fn accept_project_copy(
        &mut self,
        review: &xgc_store::project::CopyReview,
    ) -> Result<(), String> {
        if self.is_playing() {
            return Err("Stop Play before saving a project copy".into());
        }
        let (Some(project), Some(scene), Some(file)) = (&self.project, &self.scene, &self.file)
        else {
            return Err("Open a registered project scene first".into());
        };
        let draft = self.is_dirty().then(|| self.world.world_data());
        let copied = project
            .copy_project(review, scene, &file.path, &file.bytes, draft.as_ref())
            .map_err(|err| format!("Cannot save project copy. {err}"))?;
        let next = Self::open(&copied)
            .map_err(|err| format!("Project copied but could not open. {err}"))?;
        if next.current_scene() != Some(scene) {
            return Err(
                "Scene registration changed in the copy. Original project still open.".into(),
            );
        }
        *self = next;
        Ok(())
    }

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
        self.invalidate_previews();
        self.scene_context = Default::default();
        self.world = world;
        self.file = Some(SceneFile { path, bytes });
        self.scene = Some(scene.to_string());
        self.select(None);
        self.inspector_pin = None;
        self.undo.clear();
        self.redo.clear();
        self.mark_saved();
        Ok(())
    }
}
