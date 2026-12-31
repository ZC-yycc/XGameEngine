//! 收藏只保存用户主动固定的项目相对目录。配置中的路径从不用于扫描或创建目录。
use super::Browser;
use crate::{personal, EditorState};
use std::{
    collections::BTreeSet,
    path::{Path, PathBuf},
};

const UNREADABLE: &str = "Cannot read favorites. Check the settings file and reopen the project.";

#[derive(Clone, Default, PartialEq, serde::Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
struct Pinned {
    folders: BTreeSet<String>,
}

impl Pinned {
    fn read(path: &Path) -> Result<Self, &'static str> {
        personal::load(path, |pins: &Self| {
            pins.folders.iter().all(|p| {
                !p.is_empty()
                    && xgc_base::path::normalize_project_relative(p).is_ok_and(|part| part == *p)
            })
        })
        .map(Option::unwrap_or_default)
        .map_err(|_| UNREADABLE)
    }
}

#[derive(Default)]
pub(super) struct Favorites {
    file: Option<PathBuf>,
    pins: Pinned,
}

impl Browser {
    /// 交互入口显式接入个人设置。未接入时收藏只属于这次浏览。
    pub fn enable_favorites(&mut self, state: &EditorState) -> Result<(), &'static str> {
        let dir = personal::directory().ok_or("No settings directory available.")?;
        self.read_favorites(state, &dir)
    }

    fn read_favorites(&mut self, state: &EditorState, dir: &Path) -> Result<(), &'static str> {
        self.check(state)?;
        let project = state.project.as_ref().ok_or("Open a project first.")?;
        if dir.starts_with(project.root()) {
            return Err("Use a settings directory outside the project.");
        }
        let path = dir.join(format!("asset-folders-{}.json", project.manifest().game_id));
        let pins = Pinned::read(&path);
        self.favorites = Favorites {
            file: Some(path),
            pins: Pinned::default(),
        };
        self.favorites.pins = pins?;
        Ok(())
    }

    pub fn favorites(&self) -> impl Iterator<Item = &str> {
        self.favorites
            .pins
            .folders
            .iter()
            .filter(|folder| self.index.folders.contains(*folder))
            .map(String::as_str)
    }

    pub fn toggle_favorite(&mut self, state: &EditorState) -> Result<bool, &'static str> {
        self.check(state)?;
        if self.folder.is_empty() || self.source.is_some() {
            return Err("Select a project folder first.");
        }
        let mut pins = self.favorites.pins.clone();
        let pin = !pins.folders.remove(&self.folder);
        if pin {
            pins.folders.insert(self.folder.clone());
        }
        if let Some(path) = &self.favorites.file {
            if Pinned::read(path)? != self.favorites.pins {
                return Err("Favorites changed. Reload them before editing.");
            }
            if !personal::save(path, &pins) {
                return Err("Cannot save favorites. Check the settings directory.");
            }
        }
        self.favorites.pins = pins;
        Ok(pin)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fixtures::static_project, scratch::Scratch};
    use std::fs;

    #[test]
    fn favorites_survive_reopening_and_do_not_overwrite_broken_or_changed_preferences() {
        let project = static_project();
        let personal = Scratch::new();
        let dir = project.0.join("Scripts/Kit");
        fs::create_dir_all(&dir).unwrap();
        let state = EditorState::open(&project.0).unwrap();
        let mut first = Browser::open(&state).unwrap();
        assert!(first.read_favorites(&state, &project.0).is_err());
        first.read_favorites(&state, &personal.0).unwrap();
        assert!(first.visit("Scripts/Kit"));
        assert!(first.toggle_favorite(&state).unwrap());
        let path = first.favorites.file.clone().unwrap();
        let original = fs::read(&path).unwrap();
        let next = EditorState::open(&project.0).unwrap();
        let mut reopened = Browser::open(&next).unwrap();
        reopened.read_favorites(&next, &personal.0).unwrap();
        assert_eq!(reopened.favorites().collect::<Vec<_>>(), ["Scripts/Kit"]);
        assert!(reopened.visit("Scripts/Kit"));
        assert!(first.toggle_favorite(&next).is_err());
        assert!(!reopened.toggle_favorite(&next).unwrap());
        let changed = fs::read(&path).unwrap();
        assert_ne!(changed, original);
        assert!(first.toggle_favorite(&state).is_err());
        assert_eq!(fs::read(&path).unwrap(), changed);
        for invalid in ["??", r#"{"folders":["../outside"]}"#, r#"["Scripts/Kit"]"#] {
            fs::write(&path, invalid).unwrap();
            assert_eq!(reopened.read_favorites(&next, &personal.0), Err(UNREADABLE));
            assert_eq!(reopened.toggle_favorite(&next), Err(UNREADABLE));
            assert_eq!(fs::read_to_string(&path).unwrap(), invalid);
        }
        fs::write(&path, &original).unwrap();
        reopened.read_favorites(&next, &personal.0).unwrap();
        fs::remove_dir(dir).unwrap();
        reopened.refresh(&next).unwrap();
        assert_eq!(reopened.favorites().count(), 0);
        assert_eq!(fs::read(path).unwrap(), original);
        assert!(!next.can_undo() && !next.is_dirty());
    }
}
