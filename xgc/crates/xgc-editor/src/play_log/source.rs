//! 历史只保存报错行和摘要。查看、刷新、复制与外部打开均从当前工程核对原始定位。
use super::{EditorState, Issue};
use crate::{
    resource_ops::ScriptPreview,
    scene_ops::display_path,
    script_editor::{self, ScriptEditor},
};
use std::{fs, path::PathBuf, sync::Arc};

pub(crate) struct SourceView {
    project: Arc<()>,
    reference: String,
    pub path: String,
    pub line: Option<usize>,
    recorded: Option<String>,
    pub excerpt: Option<String>,
    pub disk: Option<(ScriptPreview, String)>,
    pub reveal: bool,
    pub message: Option<(&'static str, bool)>,
}

impl SourceView {
    pub fn new(state: &EditorState, issue: &Issue) -> Result<Self, &'static str> {
        let event = issue.script.as_deref();
        let mut view = Self {
            project: state.project_context.clone(),
            reference: issue.reference.clone(),
            path: issue.source.clone().ok_or("No readable script location")?,
            line: issue.line,
            recorded: event
                .and_then(|s| s.attempted.as_ref().or(s.active.as_ref()))
                .cloned(),
            excerpt: event.and_then(|s| s.line_text.clone()),
            disk: None,
            reveal: true,
            message: None,
        };
        view.refresh(state);
        Ok(view)
    }

    fn file(&self, state: &EditorState) -> Result<PathBuf, &'static str> {
        const MISSING: &str = "File unavailable. Restore it and refresh.";
        const CHANGED: &str = "Script reference changed. Check the project and refresh.";
        if !Arc::ptr_eq(&self.project, &state.project_context) {
            return Err("Project changed. Reopen the log.");
        }
        let root = state.asset_root().ok_or(MISSING)?;
        if !crate::assets_ops::visible_file(root, &self.path) {
            return Err(MISSING);
        }
        let file = root.join(&self.path);
        // 相同内容可能来自副本。GUID 不能按遍历顺序选第一份，路径也不能被新的搜索命中替换。
        if self.reference.starts_with("guid://") {
            let catalog = xgc_asset::scan(root).map_err(|_| MISSING)?;
            if catalog
                .resolve_unique(&self.reference)
                .map_err(|_| CHANGED)?
                != file
            {
                return Err(CHANGED);
            }
        } else if state
            .asset_paths()
            .resolve(&self.reference)
            .map_err(|_| MISSING)?
            != file
        {
            return Err(CHANGED);
        }
        Ok(file)
    }

    pub fn refresh(&mut self, state: &EditorState) {
        self.reveal = true;
        self.message = None;
        self.disk = self.file(state).ok().and_then(|file| {
            let script = ScriptPreview::read(&self.path, &file).ok()?;
            let digest = xgc_asset::content_digest(script.source.as_bytes());
            Some((script, digest))
        });
    }

    pub fn differs(&self) -> Option<bool> {
        self.disk
            .as_ref()
            .zip(self.recorded.as_ref())
            .map(|((_, hash), original)| hash != original)
    }

    pub fn location(&self, state: &EditorState) -> Result<String, &'static str> {
        script_editor::location(&display_path(&self.file(state)?), self.line)
    }

    pub fn launch(&self, state: &EditorState, editor: &ScriptEditor) -> Result<(), &'static str> {
        let file = self.file(state)?;
        let (script, _) = self.disk.as_ref().ok_or("Refresh before opening.")?;
        let data =
            fs::read(&file).map_err(|_| "Cannot read this script. Check access and refresh.")?;
        if data != script.source.as_bytes() {
            return Err("File changed. Refresh before opening.");
        }
        let line = self.line.filter(|n| (1..=script.lines.len()).contains(n));
        editor.open(&display_path(&file), line)
    }
}
