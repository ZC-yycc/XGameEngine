//! 个人布局只保存窗口、停靠关系和面板身份。先检查整份文档，再触碰当前会话。
use super::{windows::WindowLayout, Kind, Node, PanelId, WindowId, Workspace, MAIN};
use crate::personal::{self, ReadError};
use serde::{Deserialize, Serialize};
use std::{
    collections::{BTreeMap, BTreeSet},
    path::{Path, PathBuf},
};

const MAX_BYTES: usize = 256 * 1024;
const FORMAT: &str = "xgc-ui/workspace/1";

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Layout {
    format: String,
    windows: Vec<WindowLayout>,
    instances: Vec<PanelId>,
    hidden: Vec<PanelId>,
}

impl Node {
    fn check_tabs(&self, seen: &mut BTreeSet<PanelId>, depth: usize) -> bool {
        if depth > 32 {
            return false;
        }
        match self {
            Self::Tabs { ids, active } => {
                ids.contains(active) && ids.iter().all(|&id| seen.insert(id))
            }
            Self::Split {
                ratio,
                first,
                second,
                ..
            } => {
                *ratio > 0.
                    && *ratio < 1.
                    && first.check_tabs(seen, depth + 1)
                    && second.check_tabs(seen, depth + 1)
            }
        }
    }
}

impl Layout {
    fn valid(&self) -> bool {
        if self.format != FORMAT {
            return false;
        }
        let mut known = Kind::ALL
            .iter()
            .map(|&kind| PanelId { kind, number: 1 })
            .collect::<BTreeSet<_>>();
        for &id in &self.instances {
            if id.number < 2
                || !known.contains(&PanelId {
                    number: id.number - 1,
                    ..id
                })
                || !known.insert(id)
            {
                return false;
            }
        }
        let hidden = self.hidden.iter().copied().collect::<BTreeSet<_>>();
        if hidden.len() != self.hidden.len() {
            return false;
        }
        let mut used = BTreeSet::new();
        let mut keys = BTreeSet::new();
        for w in &self.windows {
            if !keys.insert(w.id)
                || w.id.0 == u64::MAX
                || w.placement.as_ref().is_some_and(|p| !p.valid())
            {
                return false;
            }
            if w.id != MAIN && (w.placement.is_none() || w.root.is_none()) {
                return false;
            }
            if w.root
                .as_ref()
                .is_some_and(|tree| !tree.check_tabs(&mut used, 0))
            {
                return false;
            }
            if [w.focus, w.zoom].into_iter().flatten().any(|id| {
                hidden.contains(&id) || !w.root.as_ref().is_some_and(|root| root.contains(id))
            }) {
                return false;
            }
        }
        keys.contains(&MAIN) && used.is_subset(&known) && hidden.is_subset(&used)
    }
}

/// 生产入口从 personal::directory 获取目录。只读截图与无头操作不构造个人布局。
pub struct LayoutFile(PathBuf);
impl LayoutFile {
    pub fn local() -> Result<Self, String> {
        personal::directory()
            .map(|dir| Self::in_directory(&dir))
            .ok_or_else(|| "Could not locate the editor preferences folder.".into())
    }

    pub fn in_directory(folder: &Path) -> Self {
        Self(folder.join("layout.json"))
    }
    pub fn path(&self) -> &Path {
        &self.0
    }

    /// 只有显式保存才会替换文件。文档过深或过大也保留原文件。
    pub fn save<T>(&self, w: &Workspace<T>) -> Result<(), String> {
        let layout = Layout {
            format: FORMAT.into(),
            windows: w.windows.values().cloned().collect(),
            instances: w.registered().filter(|id| id.number > 1).collect(),
            hidden: w.registered().filter(|&id| w.hidden(id)).collect(),
        };
        if !layout.valid() {
            return Err("Invalid layout. Reduce nested splits and try again.".into());
        }
        let bytes = serde_json::to_vec(&layout).map_err(|_| "Could not encode the layout.")?;
        if bytes.len() > MAX_BYTES {
            return Err("The layout is too large. Close unused windows and try again.".into());
        }
        xgc_store::write_atomic(self.path(), &bytes).map_err(|_| {
            "Could not save the layout. Check the preferences folder and try again.".into()
        })
    }

    fn read(&self) -> Result<Option<Layout>, String> {
        personal::read_limited(self.path(), MAX_BYTES, Layout::valid).map_err(|reason| match reason
        {
            ReadError::Invalid => {
                "Invalid or unsupported layout. Use Save Layout to replace it.".into()
            }
            ReadError::Access => {
                "Could not open the layout. Check the preferences folder and try again.".into()
            }
        })
    }
    /// 启动时没有保存过布局属于正常情况。上层在状态栏呈现读取失败的原因。
    pub fn start<T>(
        &self,
        mut init: impl FnMut(PanelId, Kind) -> T,
    ) -> (Workspace<T>, Option<String>) {
        let mut w = Workspace::new(&mut init);
        let message = match self.read() {
            Ok(Some(layout)) => {
                w.apply_layout(layout, init);
                None
            }
            Ok(None) => None,
            Err(why) => Some(format!("{why} Using the default layout.")),
        };
        (w, message)
    }

    pub fn load<T>(
        &self,
        w: &mut Workspace<T>,
        init: impl FnMut(PanelId, Kind) -> T,
    ) -> Result<(), String> {
        let layout = self
            .read()?
            .ok_or("No saved layout. Use Save Layout first.")?;
        w.apply_layout(layout, init);
        Ok(())
    }
}

impl<T> Workspace<T> {
    fn apply_layout(&mut self, layout: Layout, mut init: impl FnMut(PanelId, Kind) -> T) {
        for id in layout.instances {
            if !self.panels.contains_key(&id) {
                let added = self.register(id.kind(), init(id, id.kind()));
                debug_assert_eq!(added, id);
            }
        }
        let windows: BTreeMap<WindowId, _> =
            layout.windows.into_iter().map(|w| (w.id, w)).collect();
        self.last_window = self.last_window.max(windows.last_key_value().unwrap().0 .0);
        self.replace_layout(windows, &layout.hidden);
    }
}
