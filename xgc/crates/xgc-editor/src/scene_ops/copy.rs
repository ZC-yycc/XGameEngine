//! 副本只提交预览过的清单。磁盘出现冲突时必须明确选用编辑草稿，任何入口都不能跳过。
use super::draft::Draft;
use crate::EditorState;
use std::path::Path;
use xgc_store::project::CopyReview;

pub struct ProjectCopy {
    draft: Draft,
    pub(crate) plan: CopyReview,
    pub(crate) free: Option<u64>,
    pub(crate) accept_draft: bool,
}

impl ProjectCopy {
    pub fn current(&self, state: &EditorState) -> bool {
        state.pending_rename().is_none() && self.draft.current(state)
    }
    pub fn enough_space(&self) -> bool {
        self.free.is_none_or(|free| free >= self.plan.bytes())
    }
    pub fn can_save(&self) -> bool {
        self.enough_space() && (!self.plan.scene_conflict() || self.accept_draft)
    }
}

impl EditorState {
    /// 与单场景另存分开。只有副本能按原场景登记重新打开时，才替换整个编辑会话。
    pub fn save_project_as(
        &mut self,
        destination: impl AsRef<std::path::Path>,
    ) -> Result<(), String> {
        let review = self.review_project_copy(destination.as_ref())?;
        if review.plan.scene_conflict() {
            return Err("Scene changed on disk. Review the draft in Save Project As.".into());
        }
        self.accept_project_copy(&review)
    }

    pub fn review_project_copy(
        &self,
        destination: &std::path::Path,
    ) -> Result<ProjectCopy, String> {
        self.ensure_name_ready()?;
        if self.is_playing() {
            return Err("Stop Play before saving a project copy".into());
        }
        let (Some(project), Some(scene), Some(file)) = (&self.project, &self.scene, &self.file)
        else {
            return Err("Open a registered project scene first".into());
        };
        let draft = self.is_dirty().then(|| self.world.world_data());
        let plan = project
            .review_copy(destination, scene, &file.path, &file.bytes, draft.as_ref())
            .map_err(|err| err.to_string())?;
        Ok(ProjectCopy {
            draft: Draft::capture(self),
            free: plan.destination().parent().and_then(free_space),
            plan,
            accept_draft: false,
        })
    }

    pub fn accept_project_copy(&mut self, review: &ProjectCopy) -> Result<(), String> {
        self.ensure_name_ready()?;
        if self.is_playing() {
            return Err("Stop Play before saving a project copy".into());
        }
        let (Some(project), Some(scene), Some(file)) = (&self.project, &self.scene, &self.file)
        else {
            return Err("Open a registered project scene first".into());
        };
        let draft = self.is_dirty().then(|| self.world.world_data());
        if !review.current(self) {
            return Err("Scene changed. Review the copy again.".into());
        }
        if !review.can_save() {
            return Err("Check available space and confirm which draft to use.".into());
        }
        if review
            .plan
            .destination()
            .parent()
            .and_then(free_space)
            .is_some_and(|n| n < review.plan.bytes())
        {
            return Err("Not enough free space for the project copy.".into());
        }
        let copied = project
            .copy_project(&review.plan, scene, &file.path, &file.bytes, draft.as_ref())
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
}
#[cfg(windows)]
fn free_space(parent: &Path) -> Option<u64> {
    use std::os::windows::ffi::OsStrExt;
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetDiskFreeSpaceExW(
            path: *const u16,
            available: *mut u64,
            total: *mut u64,
            free: *mut u64,
        ) -> i32;
    }
    let path: Vec<_> = parent.as_os_str().encode_wide().chain([0]).collect();
    let mut available = 0;
    // 安全性说明。 父目录已经由存储层规范化。以零结尾的路径和可写计数器在同步调用内有效，
    // 只取当前用户可用的字节，两个不关心的卷总量参数按 Win32 约定传空。
    let ok = unsafe {
        GetDiskFreeSpaceExW(
            path.as_ptr(),
            &mut available,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
        )
    };
    (ok != 0).then_some(available)
}

#[cfg(unix)]
fn free_space(parent: &Path) -> Option<u64> {
    // POSIX 的 -P 固定列顺序。只在审核时查询，失败就标为未知，不臆测可用空间。
    let output = std::process::Command::new("/bin/df")
        .env("LC_ALL", "C")
        .arg("-Pk")
        .arg(parent)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let line = std::str::from_utf8(&output.stdout).ok()?.lines().nth(1)?;
    line.split_whitespace()
        .nth(3)?
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
}
#[cfg(not(any(windows, unix)))]
fn free_space(_: &Path) -> Option<u64> {
    None
}
