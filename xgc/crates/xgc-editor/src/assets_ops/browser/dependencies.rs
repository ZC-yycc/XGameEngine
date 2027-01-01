//! 显式查看文件时检查静态依赖。绘制、筛选和复制复用同一份快照，不读取模型的二进制外链。
use super::{AssetKind, Binding, Browser, EditorState, Hit, Library, Picker, Target};
use crate::{assets_ops::visible_file, authoring::SceneToken};
use std::{collections::BTreeSet, fs, path::Path, sync::Arc};

#[cfg(test)]
mod tests;

pub const SCOPE: &str =
    "Indexed glTF files, Lua literals and supported fields. Check other uses before removal.";
pub const LIMITS: &str = "Dynamic Lua paths are unknown. A literal does not prove use.";
const STALE: &str = "Dependencies changed. Rescan before continuing.";
const PLAY: &str = "Stop Play to inspect project dependencies.";

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd)]
pub enum Status {
    Indexed,
    OutsideFolders,
    Missing,
    SceneField,
}

#[derive(Eq, PartialEq, Ord, PartialOrd)]
pub struct Link {
    pub path: String,
    pub detail: String,
    pub status: Status,
}

impl Link {
    pub fn label(&self) -> String {
        match self.status {
            Status::Missing => format!("Missing   {}", self.path),
            Status::OutsideFolders => format!("{}   Outside indexed folders", self.path),
            _ => self.path.clone(),
        }
    }
}

#[derive(Clone, Copy)]
pub enum Side {
    Inputs,
    Users,
}

/// 只记录按下时可导航的路径。显式重扫即使得到相同排序，也要废弃上次的行。
pub struct Destination {
    view: Arc<()>,
    path: String,
}

pub struct Review {
    pub path: String,
    pub inputs: Vec<Link>,
    pub users: Vec<Link>,
    pub issues: BTreeSet<String>,
    pub indexed: bool,
    field: Option<(Binding, String)>,
    view: Arc<()>,
    edit: Option<Arc<()>>,
    revision: u64,
}

impl Review {
    pub fn destination(&self, side: Side, row: usize) -> Option<Destination> {
        let link = match side {
            Side::Inputs => self.inputs.get(row),
            Side::Users => self.users.get(row),
        }?;
        (link.status == Status::Indexed).then(|| Destination {
            view: self.view.clone(),
            path: link.path.clone(),
        })
    }

    pub fn has_references(&self) -> bool {
        self.field.is_some()
    }

    pub fn stale(&self, state: &EditorState) -> bool {
        state.is_playing()
            || self
                .edit
                .as_ref()
                .is_none_or(|edit| !Arc::ptr_eq(edit, &state.edit_context))
            || self.revision != state.world().revision()
    }

    fn read(state: &EditorState, path: String, origin: Option<&Library>) -> Result<Self, String> {
        if state.is_playing() {
            return Err(PLAY.into());
        }
        let (library, files) = state.resource_index()?;
        let root = state.project_root().ok_or("Open a project first.")?;
        let listed = |name: &str| {
            files
                .binary_search_by(|f| f.path.as_str().cmp(name))
                .is_ok()
        };
        let indexed = listed(&path);
        let mut inputs = BTreeSet::new();
        let mut users = BTreeSet::new();
        let mut issues = BTreeSet::new();
        let mut field = None;
        if !indexed {
            issues.insert(format!("File no longer indexed   {path}"));
        } else if let Some(slot) = binding(AssetKind::from_path(&path)) {
            match library.reference(&path) {
                Ok(id) => {
                    if origin.is_some_and(|old| !old.same_identity(&library, &path)) {
                        return Err("File changed. Refresh Content Browser.".into());
                    }
                    field = Some((slot, id.to_owned()));
                }
                Err(_) => {
                    issues.insert("Cannot verify asset identity. Check the metadata.".into());
                }
            }
            let refs = state.resource_references(slot, &library, &files);
            for row in refs.rows(Some(&path)) {
                users.insert(Link {
                    path: row.source.clone(),
                    detail: format!(
                        "#{} {}    {}",
                        row.entity.raw(),
                        row.name,
                        row.slot.qualified()
                    ),
                    status: if row.prefab && listed(&row.source) {
                        Status::Indexed
                    } else {
                        Status::SceneField
                    },
                });
            }
            issues.extend(refs.errors);
        }

        for file in &files {
            let detail = match file.kind {
                AssetKind::Script => "Lua literal",
                AssetKind::Model if file.path.to_ascii_lowercase().ends_with(".gltf") => {
                    "glTF external file"
                }
                _ => continue,
            };
            let refs = match paths(root, &file.path, file.kind, &library) {
                Ok(list) => list,
                Err(reason) => {
                    issues.insert(format!("{reason}   {}", file.path));
                    continue;
                }
            };
            for other in refs {
                if other == path {
                    users.insert(Link {
                        path: file.path.clone(),
                        detail: detail.into(),
                        status: Status::Indexed,
                    });
                }
                if file.path == path {
                    let status = if !visible_file(root, &other) {
                        Status::Missing
                    } else if listed(&other) {
                        Status::Indexed
                    } else {
                        Status::OutsideFolders
                    };
                    inputs.insert(Link {
                        path: other,
                        detail: detail.into(),
                        status,
                    });
                }
            }
        }

        Ok(Self {
            path,
            indexed,
            field,
            issues,
            inputs: inputs.into_iter().collect(),
            users: users.into_iter().collect(),
            view: Arc::new(()),
            edit: Some(state.edit_context.clone()),
            revision: state.world().revision(),
        })
    }
}

fn binding(kind: AssetKind) -> Option<Binding> {
    match kind {
        AssetKind::Model => Some(Binding::Model),
        AssetKind::Script => Some(Binding::Script(None)),
        AssetKind::Material => Some(Binding::Material),
        AssetKind::Audio => Some(Binding::Audio),
        _ => None,
    }
}

fn paths(
    root: &Path,
    path: &str,
    kind: AssetKind,
    library: &Library,
) -> Result<Vec<String>, &'static str> {
    if !visible_file(root, path) {
        return Err("Source unavailable");
    }
    let bytes = fs::read(root.join(path)).map_err(|_| "Cannot read source")?;
    if kind == AssetKind::Model {
        return xgc_asset::gltf_external_paths(path, &bytes)
            .map_err(|_| "Invalid glTF document or external path");
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "Script is not UTF-8")?;
    Ok(xgc_asset::script_asset_references(text)
        .map(|literal| {
            if AssetKind::from_path(&literal) == AssetKind::Audio {
                if let Some(resolved) = library.resolve(Binding::Audio, &literal) {
                    return resolved.to_owned();
                }
            }
            literal
        })
        .collect())
}

/// 依赖页的导航不改变资源浏览器、选区或放置目标。只保留历史路径，返回时重建结果。
pub struct Session {
    scene: SceneToken,
    review: Review,
    back: Vec<String>,
    forward: Vec<String>,
}

impl Browser {
    pub fn dependencies(&self, state: &EditorState, hit: &Hit) -> Result<Session, String> {
        self.check(state)?;
        let path = self.target(hit)?.path.clone();
        Ok(Session {
            scene: state.scene_context.clone(),
            review: Review::read(state, path, Some(&self.index.library))?,
            back: Vec::new(),
            forward: Vec::new(),
        })
    }
}

impl Session {
    pub fn view(&self, state: &EditorState) -> Result<&Review, &'static str> {
        self.scene.check(state)?;
        if state.is_playing() {
            return Err(PLAY);
        }
        Ok(&self.review)
    }

    fn current(&self, state: &EditorState) -> Result<&Review, &'static str> {
        let view = self.view(state)?;
        if view.stale(state) {
            return Err(STALE);
        }
        Ok(view)
    }

    pub fn report(&self, state: &EditorState) -> Result<String, &'static str> {
        let view = self.current(state)?;
        let mut lines = vec![view.path.clone(), SCOPE.into(), LIMITS.into()];
        lines.extend(view.issues.iter().cloned());
        for (title, links) in [("Used by", &view.users), ("Uses", &view.inputs)] {
            lines.push(format!("{title} {}", links.len()));
            lines.extend(
                links
                    .iter()
                    .map(|link| format!("{}   {}", link.label(), link.detail)),
            );
        }
        Ok(lines.join("\n"))
    }

    pub fn rescan(&mut self, state: &EditorState) -> Result<(), String> {
        let path = self.view(state)?.path.clone();
        // 重扫未完成时仍显示原路径，旧结果不再允许复制、跳转或打开引用。
        self.review.edit = None;
        self.review = Review::read(state, path, None)?;
        Ok(())
    }

    fn push(&mut self, next: Review) {
        if self.review.path != next.path {
            if self.back.len() == 100 {
                self.back.remove(0);
            }
            self.back.push(std::mem::take(&mut self.review.path));
            self.forward.clear();
        }
        self.review = next;
    }

    pub fn follow(&mut self, state: &EditorState, to: Destination) -> Result<(), String> {
        if !Arc::ptr_eq(&self.current(state)?.view, &to.view) {
            return Err(STALE.into());
        }
        self.push(Review::read(state, to.path, None)?);
        Ok(())
    }

    pub fn use_selection(&mut self, state: &EditorState, browser: &Browser) -> Result<(), String> {
        self.view(state)?;
        browser.check(state)?;
        let selected = browser
            .selected()
            .ok_or("Select a visible file in Content Browser.")?;
        self.push(Review::read(
            state,
            selected.path.clone(),
            Some(&browser.index.library),
        )?);
        Ok(())
    }

    pub fn can_navigate(&self, forward: bool) -> bool {
        if forward {
            !self.forward.is_empty()
        } else {
            !self.back.is_empty()
        }
    }

    pub fn navigate(&mut self, state: &EditorState, forward: bool) -> Result<(), String> {
        self.current(state)?;
        let (from, to) = if forward {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        let path = from.last().ok_or("No more files in history.")?;
        let next = Review::read(state, path.clone(), None)?;
        from.pop();
        to.push(std::mem::replace(&mut self.review, next).path);
        Ok(())
    }

    pub fn references(&self, state: &mut EditorState) -> Result<Picker, String> {
        let view = self.current(state)?;
        let (slot, expected) = view.field.as_ref().ok_or("Select an indexed resource.")?;
        state.ensure_resources_ready()?;
        let (library, files) = state.resource_index()?;
        if library.reference(&view.path)? != expected
            || library.resolve(*slot, &view.path) != Some(&view.path)
        {
            return Err(STALE.into());
        }
        Ok(Picker::open(
            state,
            &library,
            &files,
            Target::References(*slot),
            Some(&view.path),
        )?)
    }
}
