//! 资源行、目录树、资源标识和计数来自同一次显式扫描。界面传回当次可见行的标识，不能拿行号查另一份文件清单。
use super::{
    listing::{parent, Filter, Listing},
    previews, AssetEntry, AssetKind, Scan,
};
use crate::{
    prefab_ops::placement::{Action, Mode},
    resource_ops::{
        selection::{FieldTarget, Picker, Target},
        Binding, Library,
    },
    EditorState,
};
use std::{collections::BTreeSet, sync::Arc};

pub mod dependencies;
mod favorites;
#[cfg(test)]
mod tests;

const STALE: &str = "The asset list changed. Select the file again.";

/// 鼠标按下时或打开菜单时取得。筛选、刷新或重开工程后不能投递给后来的同名项。
pub struct Hit {
    view: Arc<()>,
    row: usize,
}

#[derive(Debug, PartialEq)]
pub enum Scroll {
    Offset(f32),
    Reveal(usize),
}

/// 已知文件按完整路径查找。对象字段的原始引用必须按资源类型重新解析。
pub enum Source<'a> {
    File(&'a str),
    Field(Binding, &'a str),
}

struct Index {
    list: Listing,
    folders: BTreeSet<String>,
    library: Library,
}

impl Index {
    fn read(state: &EditorState) -> Result<Self, String> {
        let project = state.project.as_ref().ok_or("Open a project first.")?;
        let Scan {
            files,
            mut folders,
            failed,
        } = state.browser_assets();
        if let Some(folder) = failed {
            return Err(format!(
                "Cannot refresh {folder}. Check directory access and retry."
            ));
        }
        // 清单可以只声明深层目录。展示祖先不扩大磁盘扫描范围。
        for path in folders.clone() {
            for (end, _) in path.match_indices('/') {
                folders.insert(path[..end].into());
            }
        }
        let library = Library::collect(project.root(), &files, &project.manifest().search_paths);
        Ok(Self {
            list: Listing::new(files),
            folders,
            library,
        })
    }

    fn find(&self, path: &str) -> Option<usize> {
        self.list
            .files
            .binary_search_by(|file| file.path.as_str().cmp(path))
            .ok()
    }

    fn has_folder(&self, path: &str) -> bool {
        path.is_empty() || self.folders.contains(path)
    }
}

pub struct Browser {
    project: Arc<()>,
    view: Arc<()>,
    index: Index,
    previews: previews::Cache,
    selected: Option<String>,
    source: Option<String>,
    folder: String,
    back: Vec<String>,
    forward: Vec<String>,
    query: String,
    kinds: BTreeSet<AssetKind>,
    offset: f32,
    picked_in_filter: bool,
    favorites: favorites::Favorites,
}

impl Browser {
    pub fn open(state: &EditorState) -> Result<Self, String> {
        let mut browser = Self {
            project: state.project_context.clone(),
            view: Arc::new(()),
            index: Index::read(state)?,
            previews: previews::Cache::default(),
            selected: None,
            source: None,
            folder: String::new(),
            back: vec![],
            forward: vec![],
            query: String::new(),
            kinds: BTreeSet::new(),
            offset: 0.,
            picked_in_filter: false,
            favorites: Default::default(),
        };
        browser.rebuild();
        Ok(browser)
    }

    fn check(&self, state: &EditorState) -> Result<(), &'static str> {
        if Arc::ptr_eq(&self.project, &state.project_context) {
            Ok(())
        } else {
            Err("Project changed. Reopen Content Browser.")
        }
    }

    fn rebuild(&mut self) {
        Arc::make_mut(&mut self.view);
        self.index.list.update(Filter::new(
            &self.folder,
            &self.kinds,
            &self.query,
            self.source.as_deref(),
        ));
    }

    /// 扫描失败保留原列表与选择，但不接受刷新前排队的点击或拖放。
    pub fn refresh(&mut self, state: &EditorState) -> Result<(), String> {
        self.check(state)?;
        state.invalidate_prefab_sources();
        Arc::make_mut(&mut self.view);
        self.previews = previews::Cache::default();
        let next = Index::read(state)?;
        let lost = |path: &String| {
            next.find(path).is_none() || !self.index.library.same_identity(&next.library, path)
        };
        self.back.retain(|p| next.has_folder(p));
        self.forward.retain(|p| next.has_folder(p));
        if !next.has_folder(&self.folder) {
            self.folder.clear();
            self.offset = 0.;
        }
        if self.selected.as_ref().is_some_and(lost) {
            self.selected = None;
            self.picked_in_filter = false;
        }
        if self.source.as_ref().is_some_and(lost) {
            self.source = None;
        }
        self.index = next;
        self.rebuild();
        Ok(())
    }

    pub fn total(&self) -> usize {
        self.index.list.files.len()
    }

    pub fn count(&self) -> usize {
        self.index.list.rows.len()
    }

    pub fn row(&self, position: usize) -> Option<&AssetEntry> {
        let list = &self.index.list;
        list.files.get(*list.rows.get(position)?)
    }

    /// visible 是按当前筛选结果计算的可见区间，列表和卡片都使用相同的行。
    pub fn prepare_thumbnails(
        &mut self,
        state: &EditorState,
        visible: std::ops::Range<usize>,
        pass: &previews::Pass,
    ) -> Result<(), &'static str> {
        self.check(state)?;
        let root = state.project_root().ok_or("Open a project first.")?;
        let list = &self.index.list;
        let rows = list.rows.get(visible).ok_or(STALE)?;
        self.previews.prepare(root, &list.files, rows, pass);
        Ok(())
    }

    /// 没有结果时画资源类型图标。读取时仍须确认当前工程和行，禁止把上次搜索的结果贴到新行。
    pub fn thumbnail(
        &self,
        state: &EditorState,
        hit: &Hit,
    ) -> Result<Option<&previews::ResultTile>, &'static str> {
        self.check(state)?;
        self.target(hit)?;
        Ok(self.previews.get(self.index.list.rows[hit.row]))
    }

    pub fn suffix(&self, position: usize) -> Option<&str> {
        self.index
            .list
            .labels
            .get(&self.row(position)?.path)
            .map(String::as_str)
    }

    pub fn hit(&self, row: usize) -> Option<Hit> {
        self.row(row)?;
        Some(Hit {
            view: self.view.clone(),
            row,
        })
    }

    pub fn target(&self, hit: &Hit) -> Result<&AssetEntry, &'static str> {
        if !Arc::ptr_eq(&self.view, &hit.view) {
            return Err(STALE);
        }
        self.row(hit.row).ok_or(STALE)
    }

    pub fn position(&self, path: &str) -> Option<usize> {
        self.index
            .list
            .rows
            .binary_search(&self.index.find(path)?)
            .ok()
    }

    pub fn selected(&self) -> Option<&AssetEntry> {
        let path = self.source.as_ref().or(self.selected.as_ref())?;
        self.row(self.position(path)?)
    }

    pub fn select(&mut self, hit: &Hit) -> Result<(), &'static str> {
        let file = self.target(hit)?;
        if self.source.is_none() {
            self.selected = Some(file.path.clone());
            self.picked_in_filter = self.filtered();
        }
        Ok(())
    }

    pub fn query(&self) -> &str {
        &self.query
    }

    pub fn kinds(&self) -> &BTreeSet<AssetKind> {
        &self.kinds
    }

    fn filtered(&self) -> bool {
        !self.query.trim().is_empty() || !self.kinds.is_empty()
    }

    pub fn remember_scroll(&mut self, offset: f32) {
        if !self.filtered() && self.source.is_none() && offset.is_finite() && offset >= 0. {
            self.offset = offset;
        }
    }

    /// 清筛选时若在结果中重新选过，定位新选择。否则保留进入筛选之前的浏览位置。
    pub fn filter(&mut self, query: &str, kinds: BTreeSet<AssetKind>) -> Option<Scroll> {
        if self.source.is_some() || (self.query == query && self.kinds == kinds) {
            return None;
        }
        query.clone_into(&mut self.query);
        self.kinds = kinds;
        self.rebuild();
        if self.filtered() {
            return Some(Scroll::Offset(0.));
        }
        if std::mem::take(&mut self.picked_in_filter) {
            if let Some(i) = self.selected.as_ref().and_then(|p| self.position(p)) {
                return Some(Scroll::Reveal(i));
            }
        }
        Some(Scroll::Offset(self.offset))
    }

    pub fn folders(&self) -> &BTreeSet<String> {
        &self.index.folders
    }

    pub fn folder(&self) -> &str {
        &self.folder
    }

    fn move_to(&mut self, path: String) {
        self.folder = path;
        self.offset = 0.;
        self.picked_in_filter = false;
        self.rebuild();
    }

    pub fn visit(&mut self, path: &str) -> bool {
        if self.source.is_some() || path == self.folder || !self.index.has_folder(path) {
            return false;
        }
        if self.back.len() == 100 {
            self.back.remove(0);
        }
        self.back.push(self.folder.clone());
        self.forward.clear();
        self.move_to(path.into());
        true
    }

    pub fn navigate(&mut self, forward: bool) -> bool {
        if self.source.is_some() {
            return false;
        }
        let (from, to) = if forward {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        while let Some(path) = from.pop() {
            if path != self.folder {
                to.push(self.folder.clone());
                self.move_to(path);
                return true;
            }
        }
        false
    }

    /// 先核对发起事件的工程与资源行。过期卡片不能抢占当前放置。
    pub fn preview_placement(
        &self,
        state: &mut EditorState,
        hit: &Hit,
        mode: Mode,
        renderer: Option<&mut xgc_render::Renderer>,
    ) -> Result<Action, &'static str> {
        self.check(state)?;
        let entry = self.target(hit)?;
        if entry.kind != AssetKind::Prefab {
            return Err("Choose a prefab.");
        }
        state.edit_placement_path(entry.path.clone());
        state.preview_placement(mode, renderer)
    }

    pub fn show_folder(&mut self, hit: &Hit) -> Result<Scroll, &'static str> {
        let path = self.target(hit)?.path.clone();
        self.source = None;
        self.query.clear();
        self.kinds.clear();
        self.picked_in_filter = false;
        if !self.visit(parent(&path)) {
            self.rebuild();
        }
        let row = self.position(&path).ok_or(STALE)?;
        self.selected = Some(path);
        Ok(Scroll::Reveal(row))
    }

    // 合法的定位命令先退出上次结果，失败时仍保留原选择、目录、查询与滚动记录。
    fn prepare_source(&mut self, state: &EditorState) -> Result<(), String> {
        self.check(state)?;
        self.leave_source();
        state.asset_project()?;
        self.refresh(state)
    }

    /// 菜单打开时捕获具体成员，旧菜单不能影响当前正在查看的资源。
    pub fn reveal_prefab(
        &mut self,
        state: &EditorState,
        instances: &mut crate::prefab_ops::instances::Instances,
        target: crate::scene_ops::views::navigation::InstanceMenu,
    ) -> Result<(), String> {
        let id = target.member(state)?;
        self.prepare_source(state)?;
        let path = instances
            .resolve_source(state, id)
            .map_err(|_| "Prefab source unavailable. Check the file and its metadata.")?;
        if AssetKind::from_path(&path) != AssetKind::Prefab {
            return Err("Choose a prefab source.".into());
        }
        self.show_source(path)
    }

    /// 短路径与 GUID 共用绑定时的解析规则。
    pub fn reveal_source(&mut self, state: &EditorState, source: Source<'_>) -> Result<(), String> {
        self.prepare_source(state)?;
        let path = match source {
            Source::File(path) => path,
            Source::Field(slot, reference) => {
                let library = &self.index.library;
                let path = library
                    .resolve(slot, reference)
                    .ok_or_else(|| format!("Source unavailable: {reference}"))?;
                library.reference(path)?;
                path
            }
        };
        self.show_source(path.to_owned())
    }

    fn show_source(&mut self, path: String) -> Result<(), String> {
        if self.index.find(&path).is_none() {
            return Err(format!("Source unavailable: {path}"));
        }
        self.source = Some(path);
        self.rebuild();
        Ok(())
    }

    pub fn leave_source(&mut self) {
        if self.source.take().is_some() {
            self.rebuild();
        }
    }

    /// 先退出资源定位，再结束层级搜索。一次 Esc 只关闭当前一层。
    pub fn dismiss_source_or_search(
        &mut self,
        state: &mut EditorState,
    ) -> Result<bool, &'static str> {
        self.check(state)?;
        if self.source.is_some() {
            self.leave_source();
        } else if state
            .scene_view()
            .is_some_and(|view| !view.object_query().is_empty())
        {
            state.search_objects("");
        } else {
            return Ok(false);
        }
        Ok(true)
    }

    pub fn references(&self, state: &mut EditorState, slot: Binding) -> Result<Picker, String> {
        self.check(state)?;
        let path = self
            .selected()
            .filter(|f| f.kind == slot.kind())
            .map(|f| f.path.as_str());
        Ok(Picker::open(
            state,
            &self.index.library,
            &self.index.list.files,
            Target::References(slot),
            path,
        )?)
    }

    pub fn drop_on(
        &self,
        state: &mut EditorState,
        hit: &Hit,
        field: &FieldTarget,
    ) -> Result<(), String> {
        self.check(state)?;
        let file = self.target(hit)?;
        field.drop_file(state, &self.index.library, &file.path)
    }
}
