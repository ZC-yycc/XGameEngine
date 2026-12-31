//! 工程设置草稿绑定打开它的会话。提交结果决定哪些预览需要重建。
use super::catalog::settings_error;
use crate::EditorState;
use std::sync::Arc;
use xgc_base::path::normalize_project_relative;
use xgc_sim::InputMap;
use xgc_store::{project::ProjectSettings, ProjectSession};

pub(crate) struct Draft {
    project: Arc<()>,
    base: ProjectSettings,
    pub(crate) values: ProjectSettings,
    pub(crate) error: Option<&'static str>,
    pub(crate) bindings: Option<Result<InputMap, &'static str>>,
    pub(crate) layer: u8,
}

pub(crate) struct Changes {
    pub(crate) graphics: bool,
    pub(crate) input: bool,
    pub(crate) folders: bool,
}

impl Draft {
    pub(crate) fn open(state: &EditorState) -> Option<Self> {
        let base = ProjectSettings::from(state.project.as_ref()?.manifest());
        Some(Self {
            project: state.project_context.clone(),
            values: base.clone(),
            base,
            error: None,
            bindings: None,
            layer: 0,
        })
    }
    pub(crate) fn dirty(&self) -> bool {
        self.base != self.values
    }
    pub(crate) fn save(
        &mut self,
        state: &mut EditorState,
        exporting: bool,
    ) -> Result<Changes, &'static str> {
        if state.is_playing() || exporting {
            return Err("Stop Play or wait for export to edit");
        }
        let session = state.project.as_mut().ok_or("Open a project first.")?;
        if !Arc::ptr_eq(&state.project_context, &self.project)
            || ProjectSettings::from(session.manifest()) != self.base
        {
            return Err("Project settings changed. Cancel and reopen Project Settings.");
        }
        if self.values.name.trim().is_empty() || self.values.name.chars().any(char::is_control) {
            return Err("Enter a project name without control characters.");
        }
        self.check_options(session)?;
        session
            .edit_settings(&self.values)
            .map_err(|err| settings_error(&err, false))?;
        let changes = Changes {
            graphics: self.values.exposure != self.base.exposure
                || self.values.lod_bias != self.base.lod_bias
                || self.values.tone_map != self.base.tone_map
                || self.values.quality != self.base.quality,
            input: self.base.input != self.values.input,
            folders: self.base.content != self.values.content
                || self.base.search_paths != self.values.search_paths,
        };
        self.base.clone_from(&self.values);
        self.error = None;
        Ok(changes)
    }
}
pub(crate) fn read_input(project: &ProjectSession, path: &str) -> Result<InputMap, &'static str> {
    let file = project
        .resolve_input_file(path)
        .map_err(|_| "Choose an input file inside the project.")?;
    InputMap::load(&file).map_err(|_| "Invalid input map. Fix the file and try again.")
}

impl Draft {
    // 预览仅供查阅。保存时重读候选映射，避免确认预览后文件已损坏。
    fn check_options(&self, project: &ProjectSession) -> Result<(), &'static str> {
        if self.values.input != self.base.input {
            if let Some(path) = &self.values.input {
                read_input(project, path)?;
            }
        }
        let a = &self.base.content;
        let b = &self.values.content;
        let valid = |path: &str| {
            normalize_project_relative(path)
                .is_ok_and(|dir| crate::assets_ops::plain_directory(project.root(), &dir))
        };
        let invalid = "Use an existing folder inside the project.";
        for (old, new) in [
            (&a.models, &b.models),
            (&a.audio, &b.audio),
            (&a.textures, &b.textures),
            (&a.prefabs, &b.prefabs),
            (&a.scripts, &b.scripts),
        ] {
            if old != new && !valid(new) {
                return Err(invalid);
            }
        }
        if a.shaders != b.shaders && b.shaders.as_deref().is_some_and(|s| !valid(s)) {
            return Err(invalid);
        }
        if self.base.search_paths != self.values.search_paths {
            let mut seen = std::collections::BTreeSet::new();
            for raw in &self.values.search_paths {
                if !valid(raw) {
                    return Err(invalid);
                }
                let mut path = normalize_project_relative(raw).map_err(|_| invalid)?;
                if cfg!(windows) {
                    path.make_ascii_lowercase();
                }
                if !seen.insert(path) {
                    return Err("Remove the duplicate search path.");
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests;
