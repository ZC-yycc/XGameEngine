//! 只重新核验原工程的文件。保留拒载时的原因及清单，切换工程不能借用新文件更新旧报告。
use super::{file_failure, imports, plugin_name, Issue, NativePluginTrust};
use crate::{authoring::SceneToken, EditorState};
use std::fmt::Write;
pub(crate) struct Item {
    pub(crate) name: String,
    pub(crate) grant: &'static str,
    pub(crate) library: String,
    pub(crate) descriptor: String,
    pub(crate) library_digest: String,
    pub(crate) descriptor_digest: String,
    pub(crate) imports: String,
}

pub(crate) struct Review {
    scene: SceneToken,
    pub(crate) issue: Issue,
    pub(crate) project: String,
    pub(crate) checked: Result<(), String>,
    pub(crate) items: Vec<Item>,
    pub(crate) index: usize,
}

impl Review {
    pub(crate) fn new(state: &EditorState, trust: NativePluginTrust<'_>, issue: Issue) -> Self {
        let mut review = Self {
            issue,
            project: String::new(),
            checked: Ok(()),
            items: vec![],
            index: 0,
            scene: state.scene_context.clone(),
        };
        let Some(project) = state.project.as_ref() else {
            return review;
        };
        review.project = crate::scene_ops::display_path(project.root());
        let declarations = &project.manifest().native_plugins;
        let report = trust.review(declarations);
        if let Ok(report) = &report {
            review.index = report.missing.first().copied().unwrap_or(0);
        }
        for (index, d) in declarations.iter().enumerate() {
            let grant = match &report {
                Err(_) => "Invalid declaration",
                Ok(r) if r.missing.contains(&index) => "Missing startup grant",
                Ok(_) => "Grant pair matched",
            };
            review.items.push(Item {
                name: plugin_name(project, index).to_owned(),
                grant,
                library: d.library.clone(),
                descriptor: d.metadata.clone(),
                library_digest: d.library_sha256.clone(),
                descriptor_digest: d.metadata_sha256.clone(),
                imports: String::new(),
            });
        }
        review.verify(state);
        review
    }

    pub(crate) fn current(&self, state: &EditorState) -> bool {
        self.scene.check(state).is_ok()
    }

    pub(crate) fn verify(&mut self, state: &EditorState) {
        if !self.current(state) {
            return;
        }

        let Some(project) = state.project.as_ref() else {
            return;
        };
        // 整组重验失败时，不能继续展示上次核对过的导入名。
        for item in &mut self.items {
            item.imports = "Direct imports unavailable".into();
        }
        if let Err(error) = crate::scene_ops::project::current_manifest(project) {
            self.checked = Err(error.into());
            return;
        }
        self.checked = project
            .native_plugin_files()
            .map(|mut files| {
                for (item, file) in self.items.iter_mut().zip(&mut files) {
                    item.imports = imports::imports(file);
                }
            })
            .map_err(|err| file_failure(project, &err.to_string()));
    }

    pub(crate) fn report(&self) -> String {
        let mut text = format!(
            "Native plugin   {}   Step 0\n{}\n{}\n{}\n",
            self.issue.scene,
            self.issue.message,
            self.project,
            self.checked
                .as_ref()
                .err()
                .map_or("Plugin files match", String::as_str)
        );
        for item in &self.items {
            let _ = writeln!(text, "{}   {}", item.name, item.grant);
            let _ = writeln!(
                text,
                "Library   {}\nSHA-256   {}",
                item.library, item.library_digest
            );
            let _ = writeln!(
                text,
                "Descriptor   {}\nSHA-256   {}",
                item.descriptor, item.descriptor_digest
            );
            let _ = writeln!(text, "Direct imports   {}", item.imports);
        }
        text
    }
}
