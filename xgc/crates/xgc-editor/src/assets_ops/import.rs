//! 后台导入只读源文件，在当前会话内一次接收整批结果。取消或切换工程后停止派发下一项。
pub mod library;
#[cfg(test)]
mod tests;
use crate::{AssetKind, EditorState};
use library::{Batch, Counts, Item};
use std::{
    collections::BTreeMap,
    path::Path,
    sync::{
        atomic::{AtomicUsize, Ordering},
        mpsc::{self, Receiver, TryRecvError},
        Arc,
    },
};

struct Task {
    rx: Receiver<Batch>,
    completed: Arc<AtomicUsize>,
    total: usize,
}

#[derive(Default)]
pub struct Session {
    project: Option<Arc<()>>,
    revision: Arc<()>,
    files: Vec<String>,
    items: BTreeMap<String, Item>,
    selected: String,
    counts: Option<Counts>,
    scan_issue: Option<String>,
    task: Option<Task>,
}

/// 只读借用当前工程的清单和产物，绘制时无需复制模型或逐帧读盘。
pub struct View<'a> {
    pub files: &'a [String],
    pub items: &'a BTreeMap<String, Item>,
    pub selected: Option<&'a str>,
    pub counts: Option<&'a Counts>,
    pub scan_issue: Option<&'a str>,
    pub progress: Option<(usize, usize)>,
    revision: &'a Arc<()>,
}

/// 捕获点击时的源路径或整个批次。选择、参数、导出路径、清单或任务变化后失效。
pub struct Target {
    revision: Arc<()>,
    path: Option<String>,
}

impl View<'_> {
    pub fn all(&self) -> Target {
        Target {
            revision: self.revision.clone(),
            path: None,
        }
    }

    pub fn source(&self, path: &str) -> Result<Target, &'static str> {
        if !self.items.contains_key(path) {
            return Err("Source unavailable. Refresh the list.");
        }
        Ok(Target {
            revision: self.revision.clone(),
            path: Some(path.to_owned()),
        })
    }

    pub fn selection(&self) -> Result<Target, &'static str> {
        self.source(self.selected.ok_or("Select a source first.")?)
    }
}

const STALE: &str = "Import details changed. Select the source again.";

impl Session {
    fn owns(&self, state: &EditorState) -> bool {
        self.project
            .as_ref()
            .is_some_and(|p| Arc::ptr_eq(p, &state.project_context))
    }

    fn root<'a>(&self, state: &'a EditorState) -> Result<&'a Path, &'static str> {
        if !self.owns(state) {
            return Err("Project changed. Refresh Asset Import.");
        }
        if state.is_playing() {
            return Err("Stop Play to import assets.");
        }
        state.project_root().ok_or("Open a project first.")
    }

    pub fn view(&self, state: &EditorState) -> Result<View<'_>, &'static str> {
        self.root(state)?;
        Ok(View {
            files: &self.files,
            items: &self.items,
            selected: (!self.selected.is_empty()).then_some(self.selected.as_str()),
            counts: self.counts.as_ref(),
            scan_issue: self.scan_issue.as_deref(),
            progress: self.progress(),
            revision: &self.revision,
        })
    }

    pub fn select(&mut self, state: &EditorState, target: &Target) -> Result<(), &'static str> {
        self.root(state)?;
        let path = target.path.as_deref().ok_or(STALE)?;
        if !Arc::ptr_eq(&target.revision, &self.revision) || !self.items.contains_key(path) {
            return Err(STALE);
        }
        if self.selected != path {
            Arc::make_mut(&mut self.revision);
            self.selected = path.to_owned();
        }
        Ok(())
    }

    fn check<'a>(&self, state: &'a EditorState, target: &Target) -> Result<&'a Path, &'static str> {
        let root = self.root(state)?;
        if self.task.is_some() {
            return Err("An import is already running.");
        }
        if !Arc::ptr_eq(&target.revision, &self.revision)
            || target.path.as_ref().is_some_and(|p| *p != self.selected)
        {
            return Err(STALE);
        }
        Ok(root)
    }

    fn edit(&mut self, state: &EditorState, target: &Target) -> Result<&mut Item, &'static str> {
        self.check(state, target)?;
        let path = target.path.as_ref().ok_or(STALE)?;
        let item = self.items.get_mut(path).ok_or(STALE)?;
        Arc::make_mut(&mut self.revision);
        Ok(item)
    }

    pub fn include_animations(
        &mut self,
        state: &EditorState,
        target: &Target,
        include: bool,
    ) -> Result<(), &'static str> {
        if !self.selected.to_ascii_lowercase().ends_with(".gltf") {
            return Err("Select a glTF source to change animation options.");
        }
        let item = self.edit(state, target)?;
        if item.skip_clips == include {
            item.invalidate();
            item.skip_clips = !include;
        }
        Ok(())
    }

    pub fn set_destination(
        &mut self,
        state: &EditorState,
        target: &Target,
        path: String,
    ) -> Result<(), &'static str> {
        self.edit(state, target)?.destination = path;
        Ok(())
    }

    pub fn export(&self, state: &EditorState, target: &Target) -> Result<(), String> {
        let root = self.check(state, target)?;
        let path = target.path.as_ref().ok_or(STALE)?;
        let item = self.items.get(path).ok_or(STALE)?;
        library::export(root, path, item, Path::new(&item.destination))
    }

    fn progress(&self) -> Option<(usize, usize)> {
        self.task
            .as_ref()
            .map(|t| (t.completed.load(Ordering::Relaxed), t.total))
    }

    fn check_batch(&self, state: &EditorState, batch: &Target) -> Result<(), &'static str> {
        self.root(state)?;
        if batch.path.is_some() || !Arc::ptr_eq(&batch.revision, &self.revision) {
            return Err(STALE);
        }
        Ok(())
    }

    pub fn cancel(&mut self, state: &EditorState, batch: &Target) -> Result<(), &'static str> {
        self.check_batch(state, batch)?;
        self.task.take().ok_or("No import is running.")?;
        Arc::make_mut(&mut self.revision);
        Ok(())
    }

    pub fn start(
        &mut self,
        state: &EditorState,
        target: &Target,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<(), &'static str> {
        let root = self.check(state, target)?;
        let jobs: Vec<_> = match &target.path {
            Some(path) => vec![self.items.get(path).ok_or(STALE)?.request(path)],
            None => self
                .items
                .iter()
                .map(|(path, item)| item.request(path))
                .collect(),
        };
        let total = jobs.len();
        if total == 0 {
            return Err("Select a source before importing.");
        }
        let (tx, rx) = mpsc::channel();
        let completed = Arc::new(AtomicUsize::new(0));
        let counter = Arc::downgrade(&completed);
        let root = root.to_owned();
        std::thread::Builder::new()
            .name("asset-import".into())
            .spawn(move || {
                let batch = Batch::run_until(&root, jobs, |done| {
                    let Some(progress) = counter.upgrade() else {
                        return false;
                    };
                    progress.store(done, Ordering::Relaxed);
                    true
                });
                if let Some(batch) = batch {
                    if tx.send(batch).is_ok() {
                        wake();
                    }
                }
            })
            .map_err(|_| "Cannot start import worker. Try again.")?;
        Arc::make_mut(&mut self.revision);
        self.task = Some(Task {
            rx,
            completed,
            total,
        });
        // 保留最近已接收批次的统计，取消本次导入后仍可清理旧缓存。
        Ok(())
    }

    pub fn poll(&mut self, state: &EditorState) -> Result<bool, &'static str> {
        if !self.owns(state) {
            *self = Self::default();
            return Err("Project changed. Refresh Asset Import.");
        }
        self.root(state)?;
        let Some(task) = &self.task else {
            return Ok(false);
        };
        let result = match task.rx.try_recv() {
            Ok(batch) => {
                self.counts = Some(batch.apply(&mut self.items));
                Ok(true)
            }
            Err(TryRecvError::Empty) => return Ok(false),
            Err(TryRecvError::Disconnected) => {
                Err("Import interrupted. Retry the selected source.")
            }
        };
        self.task = None;
        Arc::make_mut(&mut self.revision);
        result
    }

    /// 只在同一工程内保留缓存和选项。切回同一目录也是新的一次打开。
    pub fn scan(&mut self, state: &EditorState) -> Result<(), &'static str> {
        if !self.owns(state) {
            *self = Self::default();
            self.project = Some(state.project_context.clone());
        }
        self.root(state)?;
        self.task = None;
        Arc::make_mut(&mut self.revision);
        let scan = state.browser_assets();
        if let Some(dir) = scan.failed {
            self.scan_issue = Some(format!("Incomplete scan   {dir}"));
            return Err("Cannot refresh sources. Check directory access and retry.");
        }
        let first = self.files.is_empty();
        self.scan_issue = None;
        self.files = scan
            .files
            .into_iter()
            .filter(|a| matches!(a.kind, AssetKind::Material | AssetKind::Model))
            .map(|a| a.path)
            .collect();
        // 已导入后源文件被移走时，保留上次产物和错误定位，直到显式清缓存。
        for (path, item) in &mut self.items {
            if self.files.binary_search(path).is_err() && item.good.is_some() {
                item.error = Some("Source no longer indexed. Restore it and rescan.".into());
            }
        }
        self.items
            .retain(|k, v| v.good.is_some() || self.files.binary_search(k).is_ok());
        for path in self.files.drain(..) {
            self.items.entry(path).or_default();
        }
        self.files.extend(self.items.keys().cloned());
        if !self.selected.is_empty() && !self.items.contains_key(&self.selected) {
            self.scan_issue = Some(format!("Source unavailable   {}", self.selected));
            self.selected.clear();
        }
        if first && self.selected.is_empty() && !self.files.is_empty() {
            self.selected = self.files[0].clone();
        }
        Ok(())
    }

    pub fn clear(&mut self, state: &EditorState, batch: &Target) -> Result<(), &'static str> {
        self.check_batch(state, batch)?;
        if self.task.is_some() {
            return Err("Cancel the running import before clearing the cache.");
        }
        self.clear_cache();
        self.scan(state)
    }

    fn clear_cache(&mut self) {
        for item in self.items.values_mut() {
            item.invalidate();
            item.good = None;
            item.error = None;
        }
        self.counts = None;
    }
}
