//! 工程级导出配置、启动者授权和构建进程。后台任务不随窗口显示状态改变。
use crate::EditorState;
use std::{
    os::windows::process::CommandExt,
    path::Path,
    process::{Command, Output},
    sync::Arc,
};
use xgc_asset::game::BuildReport;
use xgc_base::scene_catalog::SceneCatalog;
use xgc_host::{build::WindowsBuild, native::NativePluginTrust};
use xgc_store::{
    project::{ProfileDocument, WindowsProfile},
    ProjectSession,
};

pub mod locate;
pub mod progress;
use progress::{Job, Progress};

pub const INVALID: &str = "Cannot read export.windows.json. Fix it and reload.";

#[derive(Clone, Copy)]
pub enum Details {
    Order,
    Dependencies,
}

pub struct Export {
    project: Arc<()>,
    pub(crate) details: Option<Details>,
    pub(crate) document: Option<ProfileDocument>,
    pub(crate) draft: Option<WindowsProfile>,
    pub(crate) defaults: Option<(String, SceneCatalog)>,
    pub(crate) preview: Option<Result<WindowsBuild, String>>,
    pub(crate) path: String,
    pub(crate) job: Option<Job>,
    pub(crate) result: Option<Outcome>,
    pub(crate) message: Option<String>,
}

pub enum Action {
    Check,
    Build,
}

pub struct Outcome {
    pub ok: bool,
    pub title: &'static str,
    pub log: String,
    pub lines: Vec<String>,
    pub path: Option<String>,
    pub report: Option<BuildReport>,
    pub changes: bool,
    pub progress: Progress,
}

impl Export {
    pub fn outcome(&self) -> Option<&Outcome> {
        self.result.as_ref()
    }

    pub fn running(&self) -> bool {
        self.job.is_some()
    }
    pub fn dirty(&self) -> bool {
        self.draft
            .as_ref()
            .zip(self.document.as_ref())
            .is_some_and(|(d, base)| d != base.profile())
    }

    pub fn open(state: &EditorState) -> Option<Self> {
        let session = state.project.as_ref()?;
        let mut panel = Self {
            project: state.project_context.clone(),
            document: session.windows_profile().ok(),
            details: None,
            draft: None,
            defaults: None,
            preview: None,
            path: String::new(),
            job: None,
            result: None,
            message: None,
        };
        panel.refresh(session);
        Some(panel)
    }

    fn session<'a>(&self, state: &'a EditorState) -> Result<&'a ProjectSession, &'static str> {
        if !Arc::ptr_eq(&self.project, &state.project_context) {
            return Err("Project changed. Cancel and reopen Export Game.");
        }
        state.project.as_ref().ok_or("Open a project first.")
    }

    pub fn source<'a>(
        &self,
        state: &'a EditorState,
    ) -> Result<&'a crate::scene_ops::project::Location, &'static str> {
        self.session(state)?;
        state.project_location().ok_or("Open a project first.")
    }

    pub fn edit_profile(&mut self) {
        if !self.running() && self.draft.is_none() {
            self.draft = self.document.as_ref().map(|d| d.profile().clone());
            self.message = None;
            self.result = None;
        }
    }

    pub fn refresh(&mut self, session: &ProjectSession) {
        let m = session.manifest();
        self.defaults = Some((m.name.clone(), m.scene_catalog.clone()));
        self.preview = self
            .document
            .as_ref()
            .map(|d| WindowsBuild::resolve(session, d.profile()));
    }

    pub fn save(&mut self, state: &EditorState) -> Result<(), String> {
        if self.running() || state.is_playing() {
            return Err("Stop Play or wait for export to edit".into());
        }
        let session = self.session(state)?;
        let document = self.document.as_ref().ok_or(INVALID)?;
        let draft = self.draft.as_ref().ok_or("Edit a profile first.")?;
        let plan = WindowsBuild::resolve(session, draft)?;
        if !document
            .matches_disk(session)
            .map_err(|_| "Project changed on disk. Reopen it before saving.")?
        {
            return Err("Profile changed on disk. Cancel and reload.".into());
        }
        self.document = Some(session.save_windows_profile(document, draft).map_err(|e| {
            if e.is_project_conflict() {
                "Project changed on disk. Reopen it before saving."
            } else {
                "Could not save the profile. Check the file and retry."
            }
        })?);
        self.details = None;
        self.preview = Some(Ok(plan));
        self.draft = None;
        self.message = None;
        self.result = None;
        Ok(())
    }

    pub fn poll(&mut self) {
        if self
            .job
            .as_ref()
            .is_some_and(|job| job.worker.is_finished())
        {
            match self.job.take().unwrap().worker.join() {
                Ok(Ok(result)) => {
                    // 只有实际发布成功才消费本次路径。体检与失败重试继续保留输入。
                    if result.ok && result.path.is_some() {
                        self.path.clear();
                    }
                    self.result = Some(result);
                }
                Ok(Err(message)) => self.message = Some(message),
                Err(_) => self.message = Some("Build interrupted.".into()),
            }
        }
    }

    pub fn start(
        &mut self,
        state: &EditorState,
        action: Action,
        trust: NativePluginTrust<'_>,
        pending: Option<&'static str>,
    ) -> Result<(), String> {
        state.ensure_name_ready()?;
        if state.is_playing() || state.is_dirty() || self.draft.is_some() || self.running() {
            return Err("Stop Play and save your work first.".into());
        }
        if let Some(message) = pending {
            return Err(message.into());
        }
        let session = self.session(state)?;
        let document = self.document.as_ref().ok_or(INVALID)?;
        if !document
            .matches_disk(session)
            .map_err(|_| "Project changed on disk. Reopen it before exporting.")?
        {
            return Err("Profile changed on disk. Reload before exporting.".into());
        }
        let exe = std::env::current_exe().map_err(|_| "Cannot locate the editor.")?;
        #[cfg(test)]
        let exe = std::env::var_os("XGC_PLAYER")
            .map(std::path::PathBuf::from)
            .unwrap_or(exe);
        let cli = exe.with_file_name("xgc.exe");
        if !cli.is_file() {
            return Err("xgc.exe is missing. Build xgc-cli with the editor.".into());
        }
        let mut cmd = Command::new(cli);
        cmd.creation_flags(0x08000000);
        let source = session
            .manifest_path()
            .parent()
            .ok_or("Missing project folder.")?;
        match action {
            Action::Check => {
                cmd.arg("check").arg(source).arg("--editor-report");
            }
            Action::Build => {
                cmd.arg("export-game").arg(source);
                let output = self.path.trim();
                if !output.is_empty() {
                    if !Path::new(output).is_absolute() {
                        return Err("Use an absolute output path or leave it blank.".into());
                    }
                    cmd.arg(output);
                }
                cmd.arg("--expect-settings").arg(document.revision(session));
                // 授权只取编辑器启动者明确提供的集合。体检无需执行这些插件。
                let plugins = &session.manifest().native_plugins;
                trust.check(plugins).map_err(|_| {
                    "Native plugin permission required. Reopen with verified grants."
                })?;
                for plugin in plugins {
                    cmd.arg("--trust-native-plugin").arg(format!(
                        "{}:{}",
                        plugin.library_sha256, plugin.metadata_sha256
                    ));
                }
            }
        }
        self.job = Some(Job::new(cmd, action));
        Ok(())
    }
}

impl Outcome {
    fn read(output: Output, action: Action, progress: Progress) -> Result<Self, String> {
        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        let ok = output.status.success();
        let title = match (ok, &action) {
            (true, Action::Check) => "Project check passed",
            (false, Action::Check) => "Project check failed",
            (true, Action::Build) => "Launch verified",
            (false, Action::Build) => "Export failed",
        };
        let mut lines = Vec::new();
        let mut path = None;
        let mut report = None;
        let mut warnings = 0;
        for line in stdout.lines() {
            if let Some(data) = line
                .strip_prefix("export-report: ")
                .filter(|_| ok && matches!(action, Action::Build))
            {
                report = serde_json::from_str(data).ok();
            } else if let Some(file) = line
                .strip_prefix("export-game: ")
                .filter(|_| ok && matches!(action, Action::Build))
            {
                path = Some(file.to_owned());
            } else if let Some(summary) = line.strip_prefix("check: project=") {
                if let Some((_, counts)) = summary.rsplit_once(" scenes=") {
                    let counts = format!("scenes={counts}");
                    let values: Vec<_> = counts
                        .split_whitespace()
                        .filter_map(|field| {
                            let (name, raw) = field.split_once('=')?;
                            let value = raw.parse::<usize>().ok()?;
                            let mut field = name.to_string();
                            field.get_mut(..1)?.make_ascii_uppercase();
                            Some(format!("{field}  {value}"))
                        })
                        .collect();
                    lines.push(values.join("    "));
                }
            } else if line.starts_with("  warning: [text.system_font] ") {
                warnings += 1;
            }
        }
        if ok && !progress.completed(&action) {
            return Err(
                "Incomplete build progress. Check the CLI version and output before retrying."
                    .into(),
            );
        }
        if ok && matches!(action, Action::Build) && (path.is_none() || report.is_none()) {
            return Err(
                "Missing build report. Check the output and CLI version before retrying.".into(),
            );
        }
        if warnings != 0 {
            lines.push(format!(
                "System font required for {warnings} characters. Test on the target machine."
            ));
        }
        if !ok {
            let hint = if stderr.contains("settings.changed") {
                "Settings changed. Reload the profile or reopen the project."
            } else if lines.is_empty() {
                "Check the output folder, template and project files. Copy the log for details."
            } else {
                "Fix the reported files, then retry. Copy the log for details."
            };
            lines.insert(0, hint.into());
        }
        Ok(Self {
            ok,
            title,
            log: format!("{stdout}\n{stderr}"),
            lines,
            path,
            report,
            changes: false,
            progress,
        })
    }
}

#[cfg(test)]
mod tests;
