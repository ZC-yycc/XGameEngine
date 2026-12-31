//! 后台导入只读源文件，在当前会话内一次接收整批结果。取消或切换工程后停止派发下一项。
pub(crate) mod library;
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
pub(crate) struct Session {
    pub(crate) indexed: bool,
    pub(crate) files: Vec<String>,
    pub(crate) items: BTreeMap<String, Item>,
    pub(crate) selected: String,
    pub(crate) counts: Option<Counts>,
    pub(crate) scan_issue: Option<String>,
    task: Option<Task>,
}

impl Session {
    pub(crate) fn progress(&self) -> Option<(usize, usize)> {
        self.task
            .as_ref()
            .map(|t| (t.completed.load(Ordering::Relaxed), t.total))
    }

    pub(crate) fn cancel(&mut self) {
        self.task = None;
    }

    pub(crate) fn start(
        &mut self,
        root: &Path,
        all: bool,
        wake: impl FnOnce() + Send + 'static,
    ) -> Result<(), &'static str> {
        if self.task.is_some() {
            return Err("An import is already running.");
        }
        let jobs: Vec<_> = self
            .files
            .iter()
            .filter(|p| all || **p == self.selected)
            .filter_map(|p| self.items.get(p).map(|item| item.request(p)))
            .collect();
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
        self.task = Some(Task {
            rx,
            completed,
            total,
        });
        // 保留最近已接收批次的统计，取消本次导入后仍可清理旧缓存。
        Ok(())
    }

    pub(crate) fn poll(&mut self) -> Result<bool, &'static str> {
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
        result
    }
    pub(crate) fn scan(&mut self, state: &EditorState) {
        self.cancel();
        let scan = state.browser_assets();
        self.indexed = true;
        self.scan_issue = scan.failed.map(|dir| format!("Incomplete scan   {dir}"));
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
        self.files.extend(self.items.keys().cloned());
        self.files.sort();
        self.files.dedup();
        for name in &self.files {
            self.items.entry(name.clone()).or_default();
        }
        if !self.selected.is_empty() && !self.items.contains_key(&self.selected) {
            self.scan_issue = Some(format!("Source unavailable   {}", self.selected));
            self.selected.clear();
        }
        if self.selected.is_empty() && !self.files.is_empty() {
            self.selected = self.files[0].clone();
        }
    }

    pub(crate) fn clear(&mut self) {
        self.cancel();
        for item in self.items.values_mut() {
            item.invalidate();
            item.good = None;
            item.error = None;
        }
        self.counts = None;
        self.indexed = false;
    }
}
