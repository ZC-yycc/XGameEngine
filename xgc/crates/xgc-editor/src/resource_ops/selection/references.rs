//! 引用导航只带回浏览条件。跳转后重新建索引，不能恢复上一次的写入目标。
use super::{Binding, Library, Picker, Selection, Target};
use crate::{resource_ops::Usage, scene_ops::draft::Review, EditorState};
use std::sync::Arc;
use xgc_base::EntityId;

const STALE: &str = "Reference changed. Return to the list and refresh.";

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Group {
    #[default]
    All,
    Bound,
    Scenes,
    Prefabs,
    Lua,
}

pub enum Visit {
    Located,
    InspectorLocked(EntityId),
    Confirm(Box<Review>),
}

impl Selection {
    pub fn group(&self) -> Group {
        self.group
    }

    /// 报告按当前草稿、其他场景、预制体顺序收集。筛选只借用连续片段，不复制挂载列表。
    fn rows_in(&self, group: Group) -> &[Usage] {
        let rows = self.report.rows(self.path());
        match group {
            Group::All | Group::Bound => rows,
            Group::Scenes => &rows[..rows.partition_point(|row| !row.prefab)],
            Group::Prefabs => &rows[rows.partition_point(|row| !row.prefab)..],
            Group::Lua => &[],
        }
    }

    pub fn group_count(&self, group: Group) -> usize {
        let bound = self.rows_in(group).len();
        if matches!(group, Group::All | Group::Lua) {
            bound + self.report.lua_rows(self.path()).len()
        } else {
            bound
        }
    }

    pub fn usages(&self) -> &[Usage] {
        self.rows_in(self.group)
    }

    /// 详情只持有当前报告中的行号。展开时沿本次扫描的定义查来源，不再读磁盘。
    pub fn source_detail(&self) -> Option<&Usage> {
        self.report.rows(self.path()).get(self.detail?)
    }

    fn check_row(&self, row: &Usage) -> Result<(), &'static str> {
        let rows = self.usages();
        let start = rows.first().ok_or(STALE)?.ordinal;
        let index = row.ordinal.checked_sub(start).ok_or(STALE)?;
        if self.detail.is_some() || !rows.get(index).is_some_and(|r| row.same_row(r)) {
            return Err(STALE);
        }
        Ok(())
    }

    pub fn literals(&self) -> &[String] {
        if matches!(self.group, Group::All | Group::Lua) {
            self.report.lua_rows(self.path())
        } else {
            &[]
        }
    }
}

impl Picker {
    pub fn filter(&self, state: &mut EditorState, group: Group) -> Result<(), &'static str> {
        let selection = self.active(state)?;
        if matches!(selection.target, Target::Create(_)) {
            return Err("Open References first.");
        }
        if matches!(group, Group::Bound | Group::Lua) && selection.slot() != Binding::Audio {
            return Err("Open audio references first.");
        }
        if selection.group != group {
            selection.detail = None;
            selection.group = group;
        }
        Ok(())
    }

    pub fn inspect_source(&self, state: &mut EditorState, row: &Usage) -> Result<(), &'static str> {
        if self.selection(state)?.stale(state) {
            return Err(STALE);
        }
        let selection = self.active(state)?;
        selection.check_row(row)?;
        selection.detail = Some(row.ordinal);
        Ok(())
    }

    pub fn back_to_list(&self, state: &mut EditorState, row: &Usage) -> Result<(), &'static str> {
        let selection = self.active(state)?;
        if !selection
            .source_detail()
            .is_some_and(|shown| row.same_row(shown))
        {
            return Err(STALE);
        }
        selection.detail = None;
        Ok(())
    }
}

pub(crate) struct Trail {
    row: Usage,
    query: String,
    group: Group,
    asset: Option<(String, String)>,
}

impl Trail {
    fn slot(&self) -> Binding {
        match self.row.slot {
            Binding::Script(_) => Binding::Script(None),
            slot => slot,
        }
    }

    fn path(&self) -> Option<&str> {
        self.asset.as_ref().map(|(path, _)| path.as_str())
    }

    fn check_asset(&self, library: &Library) -> Result<(), String> {
        if let Some((path, expected)) = &self.asset {
            if library.reference(path)? != expected
                || library.resolve(self.slot(), path) != Some(path.as_str())
            {
                return Err(STALE.into());
            }
        }
        Ok(())
    }
}

impl Usage {
    fn same_row(&self, row: &Usage) -> bool {
        Arc::ptr_eq(&self.scan, &row.scan)
            && self.ordinal == row.ordinal
            && self.source == row.source
            && self.entity == row.entity
            && self.prefab == row.prefab
            && self.slot == row.slot
            && self.reference == row.reference
    }

    fn check_world(&self, state: &EditorState) -> Result<(), &'static str> {
        if state.is_playing() || self.prefab {
            return Err("Select a scene reference outside Play.");
        }
        if !self.scan.world.current(state) {
            return Err(STALE);
        }
        Ok(())
    }

    /// 同一文件、同一实体、同一下标仍可能来自刷新前的列表。只接受当前可见分组里的原行。
    pub(crate) fn begin_visit(&self, state: &mut EditorState) -> Result<(), String> {
        self.check_world(state)?;
        state.ensure_can_leave()?;
        let Some(selection) = state.resource_selection() else {
            if self.scan.picker {
                return Err(STALE.into());
            }
            state.reference_return = None;
            return Ok(());
        };
        selection.check_row(self)?;
        let asset = selection
            .candidate()
            .map(|c| {
                c.identity()
                    .map(|id| (c.path().to_owned(), id.to_owned()))
                    .map_err(Clone::clone)
            })
            .transpose()?;
        state.reference_return = Some(Box::new(Trail {
            row: self.clone(),
            query: selection.query.clone(),
            group: selection.group,
            asset,
        }));
        state.resource_picker = None;
        Ok(())
    }

    /// 离开确认期间索引或解析顺序可能变化。重新验证后才可保存、放弃或选中字段。
    pub(crate) fn check_visit(&self, state: &EditorState) -> Result<(), String> {
        self.check_world(state)?;
        if self.scan.picker {
            let trail = state
                .reference_return
                .as_ref()
                .filter(|t| t.row.same_row(self))
                .ok_or(STALE)?;
            let (library, _) = state.resource_index()?;
            trail.check_asset(&library)?;
            if library.resolve(self.slot, &self.reference) != trail.path() {
                return Err(STALE.into());
            }
        }
        Ok(())
    }
}

impl EditorState {
    pub fn can_return_to_references(&self) -> bool {
        self.reference_return.is_some()
    }

    pub fn back_to_references(&mut self) -> Result<Picker, String> {
        let trail = self
            .reference_return
            .as_ref()
            .ok_or("No reference list to reopen.")?;
        let (library, files) = self.resource_index()?;
        trail.check_asset(&library)?;
        let slot = trail.slot();
        let query = trail.query.clone();
        let group = trail.group;
        let path = trail.path().map(str::to_owned);
        let picker = Picker::open(
            self,
            &library,
            &files,
            Target::References(slot),
            path.as_deref(),
        )?;
        picker.search(self, &query)?;
        picker.filter(self, group)?;
        Ok(picker)
    }
}
