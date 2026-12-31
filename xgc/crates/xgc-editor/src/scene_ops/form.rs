//! 创建和打开共用只读检查。路径输入、模板选择和浏览目录都不产生工程文件。
use super::{
    display_path,
    project::{creation_target, Action, Identity, Preview, ProjectRequest, Template},
    recent,
};
use std::path::{Path, PathBuf};
use xgc_store::project::RecentProjects;

#[derive(Default)]
pub(crate) struct ProjectForm {
    pub(crate) opening: bool,
    pub(crate) path: String,
    other_path: String,
    pub(crate) invalid_name: Option<String>,
    pub(crate) browse: Option<Browser>,
    pub(crate) preview: Option<Preview>,
    pub(crate) focus: bool,
    pub(crate) first: String,
    pub(crate) template: Template,
    pub(crate) replaced: Option<PathBuf>,
    pub(crate) recent: recent::List,
    pub(crate) opening_target: Option<Identity>,
    pub(crate) error: Option<String>,
    pub(crate) pressed: Option<ProjectRequest>,
}

impl ProjectForm {
    pub(crate) fn new(history: &RecentProjects) -> Self {
        let mut form = Self {
            focus: true,
            ..Self::default()
        };
        form.recent.load(history);
        form
    }

    pub(crate) fn drop_path(&mut self, path: &Path) {
        if path.file_name().is_some_and(|name| name == "project.xgc") && !self.opening {
            self.mode(true, None);
        }
        self.set_path(display_path(path));
    }

    pub(crate) fn set_name(&mut self, name: String) {
        self.preview = None;
        if name.contains(['/', '\\']) {
            self.invalid_name = Some(name);
        } else {
            self.invalid_name = None;
            let start = self.name_start();
            self.path.replace_range(start.., &name);
        }
    }

    pub(crate) fn name_start(&self) -> usize {
        self.path.rfind(['/', '\\']).map_or(0, |i| i + 1)
    }

    pub(crate) fn mode(&mut self, opening: bool, replaced: Option<PathBuf>) {
        if opening != self.opening {
            std::mem::swap(&mut self.other_path, &mut self.path);
        }
        if opening && (replaced.is_some() || self.replaced.is_some()) {
            self.path.clear();
        }
        self.opening = opening;
        self.replaced = replaced;
        self.pressed = None;
        self.browse = None;
        self.error = None;
        self.focus = true;
        self.preview = None;
    }

    fn first_scene(&self) -> &str {
        if self.first.trim().is_empty() {
            "Main"
        } else {
            self.first.trim()
        }
    }

    pub(crate) fn set_path(&mut self, path: String) {
        if !self.opening {
            self.invalid_name = None;
        }
        self.path = path;
        self.pressed = None;
        self.browse = None;
        self.preview = None;
        self.error = None;
    }

    pub(crate) fn refresh(&mut self) {
        let path = Path::new(&self.path);
        self.error = None;
        self.opening_target = None;
        self.preview = Some(if !self.opening && self.invalid_name.is_some() {
            Err("Use a single folder name.")
        } else if !path.is_absolute() {
            Err("Enter an absolute path or choose Browse.")
        } else if self.opening {
            match Identity::read(path) {
                Ok(identity) => {
                    self.opening_target = Some(identity);
                    Ok((path.to_owned(), String::new()))
                }
                Err("Missing") => Err("Choose a project folder or its project.xgc file."),
                Err(_) => {
                    Err("Cannot read the project manifest. Check the folder and file format.")
                }
            }
        } else {
            creation_target(path, self.first_scene())
        });
    }

    pub(crate) fn request(&self) -> Option<ProjectRequest> {
        if self.browse.is_some() {
            return None;
        }
        let (path, _) = self.preview.as_ref()?.as_ref().ok()?;
        let action = if self.opening {
            Action::Open {
                replaced: self.replaced.clone(),
                identity: Box::new(self.opening_target.clone()?),
            }
        } else {
            Action::Create {
                first: self.first_scene().to_owned(),
                template: self.template,
            }
        };
        Some(ProjectRequest {
            path: path.clone(),
            action,
        })
    }

    /// 只提交用户按下时看到的目标。释放前换目录、切模板或换源都要重新确认。
    pub(crate) fn submit(&mut self, expected: ProjectRequest) -> Option<ProjectRequest> {
        self.refresh();
        let current = self.request()?;
        if current == expected {
            Some(current)
        } else {
            self.error = Some("Project changed. Review the destination and try again.".into());
            None
        }
    }
}

pub(crate) struct Browser {
    pub(crate) location: String,
    pub(crate) folder: PathBuf,
    pub(crate) children: Vec<PathBuf>,
    pub(crate) error: bool,
}

impl Browser {
    pub(crate) fn new(path: &Path) -> Self {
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

    pub(crate) fn read(&mut self, path: PathBuf) {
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
