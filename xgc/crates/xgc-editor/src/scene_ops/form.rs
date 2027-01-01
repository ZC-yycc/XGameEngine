//! 创建和打开共用只读检查。路径输入、模板选择和浏览目录都不产生工程文件。
use super::{
    display_path,
    project::{creation_target, Action, Identity, Press, ProjectRequest, Template},
    recent,
};
use std::path::{Path, PathBuf};
use xgc_store::project::RecentProjects;

#[derive(PartialEq, Eq)]
pub struct Target {
    path: PathBuf,
    scene: String,
    action: Action,
}

impl Target {
    pub fn path(&self) -> &Path {
        &self.path
    }
    pub fn scene(&self) -> &str {
        &self.scene
    }
    pub fn identity(&self) -> Option<&Identity> {
        match &self.action {
            Action::Open { identity, .. } => Some(identity),
            Action::Create { .. } => None,
        }
    }
}

#[derive(Default)]
pub struct ProjectForm {
    opening: bool,
    path: String,
    other_path: String,
    invalid_name: Option<String>,
    browse: Option<Browser>,
    preview: Option<Result<Target, &'static str>>,
    first: String,
    template: Template,
    replaced: Option<PathBuf>,
    pub recent: recent::List,
    key: Option<Press>,
}

impl ProjectForm {
    pub fn new(history: &RecentProjects) -> Self {
        let mut form = Self::default();
        form.recent.load(history);
        form
    }

    pub fn opening(&self) -> bool {
        self.opening
    }
    pub fn path(&self) -> &str {
        &self.path
    }
    pub fn first(&self) -> &str {
        &self.first
    }
    pub fn template(&self) -> Template {
        self.template
    }
    pub fn name(&self) -> &str {
        self.invalid_name
            .as_deref()
            .unwrap_or_else(|| &self.path[self.name_start()..])
    }
    pub fn preview(&self) -> Option<Result<&Target, &'static str>> {
        self.preview
            .as_ref()
            .map(|v| v.as_ref().map_err(|err| *err))
    }

    /// 离开工作页只保留作者输入。延迟到达的释放、保存或放弃都不能再切换工程。
    pub fn hide(&mut self) {
        self.browse = None;
        self.invalidate();
    }

    fn invalidate(&mut self) {
        if let Some(key) = self.key.take() {
            key.retire();
        }
        self.preview = None;
    }

    pub fn drop_path(&mut self, path: &Path) {
        if path.file_name().is_some_and(|name| name == "project.xgc") && !self.opening {
            self.mode(true, None);
        }
        self.set_path(display_path(path));
    }

    pub fn set_name(&mut self, name: String) {
        if self.opening {
            return;
        }
        self.hide();
        if name.contains(['/', '\\']) {
            self.invalid_name = Some(name);
        } else {
            self.invalid_name = None;
            let start = self.name_start();
            self.path.replace_range(start.., &name);
        }
    }

    fn name_start(&self) -> usize {
        self.path.rfind(['/', '\\']).map_or(0, |i| i + 1)
    }

    pub fn set_first(&mut self, first: String) {
        self.invalidate();
        self.first = first;
    }

    pub fn set_template(&mut self, template: Template) {
        self.invalidate();
        self.template = template;
    }

    pub fn mode(&mut self, opening: bool, replaced: Option<PathBuf>) {
        self.hide();
        if opening != self.opening {
            std::mem::swap(&mut self.other_path, &mut self.path);
        }
        if opening && (replaced.is_some() || self.replaced.is_some()) {
            self.path.clear();
        }
        self.opening = opening;
        self.replaced = replaced;
    }

    fn first_scene(&self) -> &str {
        if self.first.trim().is_empty() {
            "Main"
        } else {
            self.first.trim()
        }
    }

    pub fn set_path(&mut self, path: String) {
        self.hide();
        if !self.opening {
            self.invalid_name = None;
        }
        self.path = path;
    }

    pub fn browse(&mut self) {
        self.invalidate();
        self.browse = Some(Browser::new(Path::new(&self.path)));
    }

    pub fn browser(&self) -> Option<&Browser> {
        self.browse.as_ref()
    }

    pub fn read_folder(&mut self, folder: PathBuf) {
        if let Some(browser) = &mut self.browse {
            browser.read(folder);
        }
    }

    pub fn cancel_browse(&mut self) {
        self.browse = None;
    }

    pub fn use_folder(&mut self) -> Result<(), &'static str> {
        let folder = self.selected_folder()?.to_owned();
        self.set_path(display_path(&folder));
        self.refresh();
        Ok(())
    }

    pub fn new_here(&mut self) -> Result<(), &'static str> {
        if self.opening {
            return Err("Choose a project folder.");
        }
        let path = self.selected_folder()?.join("");
        self.set_path(display_path(&path));
        self.refresh();
        Ok(())
    }

    fn selected_folder(&self) -> Result<&Path, &'static str> {
        self.browser()
            .filter(|b| !b.error && b.folder.is_dir())
            .map(|b| b.folder.as_path())
            .ok_or("Choose an existing folder.")
    }

    fn evaluate(&self) -> Result<Target, &'static str> {
        let path = Path::new(&self.path);
        if !self.opening && self.invalid_name.is_some() {
            return Err("Use a single folder name.");
        }
        if !path.is_absolute() {
            return Err("Enter an absolute path or choose Browse.");
        }
        if self.opening {
            let identity = Identity::read(path).map_err(|err| match err {
                "Missing" => "Choose a project folder or its project.xgc file.",
                _ => "Cannot read the project manifest. Check the folder and file format.",
            })?;
            Ok(Target {
                path: path.to_owned(),
                scene: identity.entry.clone(),
                action: Action::Open {
                    replaced: self.replaced.clone(),
                    identity: Box::new(identity),
                },
            })
        } else {
            let first = self.first_scene();
            let (path, scene) = creation_target(path, first)?;
            Ok(Target {
                path,
                scene,
                action: Action::Create {
                    first: first.to_owned(),
                    template: self.template,
                },
            })
        }
    }

    pub fn refresh(&mut self) {
        self.invalidate();
        if self.browse.is_none() {
            let preview = self.evaluate();
            if preview.is_ok() {
                self.key = Some(Press::default());
            }
            self.preview = Some(preview);
        }
    }

    pub fn press(&self) -> Option<Press> {
        self.preview.as_ref()?.as_ref().ok()?;
        self.key.clone()
    }

    /// 释放时再读磁盘。移交后保留撤销能力，不再接受同次预览的第二次提交。
    pub fn submit(&mut self, pressed: Press) -> Option<ProjectRequest> {
        if !self.key.as_ref()?.matches(&pressed) {
            return None;
        }
        let expected = self.preview.take()?.ok()?;
        let current = self.evaluate();
        if current.as_ref().ok() != Some(&expected) {
            self.invalidate();
            self.preview = Some(Err(current
                .err()
                .unwrap_or("Project changed. Review the destination and try again.")));
            return None;
        }
        Some(ProjectRequest::new(expected.path, expected.action, pressed))
    }
}

pub struct Browser {
    pub(crate) location: String,
    pub(crate) folder: PathBuf,
    pub(crate) children: Vec<PathBuf>,
    pub(crate) error: bool,
}

impl Browser {
    pub fn new(path: &Path) -> Self {
        let start = path
            .ancestors()
            .find(|p| p.is_absolute() && p.is_dir())
            .map(Path::to_owned)
            .or_else(|| std::env::current_dir().ok())
            .unwrap_or_default();
        let mut browser = Self {
            location: String::new(),
            folder: PathBuf::new(),
            children: Vec::new(),
            error: false,
        };
        browser.read(start);
        browser
    }

    pub fn read(&mut self, path: PathBuf) {
        self.location = display_path(&path);
        self.error = true;
        if !path.is_absolute() {
            return;
        }
        let Ok(entries) = std::fs::read_dir(&path) else {
            return;
        };
        let mut children: Vec<_> = entries
            .flatten()
            .map(|e| e.path())
            .filter(|p| p.to_str().is_some() && p.is_dir())
            .collect();
        children.sort_unstable();
        self.children = children;
        self.folder = path;
        self.error = false;
    }
}
