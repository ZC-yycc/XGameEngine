//! 从试玩日志回到原始引用。按下时只记录目标，松开后先核对日志和编辑会话。
use super::{filter::Row, EditorState, Issue};
use crate::{
    properties::Draft,
    resource_ops::{
        selection::{FieldTarget, Picker, Target},
        Library,
    },
};

pub struct Repair {
    target: Draft<(Issue, FieldTarget)>,
    picker: Option<Picker>,
}

impl Row<'_> {
    /// 不把试玩对象、已修复字段或可阅读的源码当成丢失的引用。
    pub fn repair(&self, state: &EditorState) -> Option<Repair> {
        let issue = self.issue;
        if state.is_playing()
            || state.current_scene().is_none()
            || !issue.kind.error()
            || issue.source.is_some()
            || !state
                .play_log
                .entries
                .iter()
                .any(|(_, live)| std::ptr::eq(live, issue))
        {
            return None;
        }
        let (entity, slot) = issue.binding(state)?;
        let field = FieldTarget::capture(state, slot, entity);
        Some(Repair {
            target: Draft::new(state, (issue.clone(), field)),
            picker: state.resource_selection().map(|s| s.picker()),
        })
    }
}

impl Repair {
    /// 显式打开选择器才建立一次完整索引。任何拒绝都不能抢走原选择和未提交的输入。
    pub fn open(self, state: &mut EditorState) -> Result<(Picker, Library), String> {
        const STALE: &str = "Reference changed. Select the current issue in Play Log.";
        let (issue, field) = self.target.take(state).ok_or(STALE)?;
        let (entity, slot) = (field.entity, field.slot);
        if !state
            .play_log
            .entries
            .iter()
            .any(|(_, current)| current == &issue)
            || issue.binding(state) != Some((entity, slot))
            || !field.current(state)
        {
            return Err(STALE.into());
        }
        if state.inspector_pin().is_some_and(|pin| pin != entity) {
            return Err("Unlock Inspector to repair this reference.".into());
        }
        state.ensure_can_leave()?;
        match self.picker {
            Some(previous) => {
                previous.selection(state)?;
            }
            None if state.resource_selection().is_some() => return Err(STALE.into()),
            None => {}
        }
        let (library, files) = state.resource_index()?;
        if library.resolve(slot, &issue.reference).is_some() {
            return Err("The file is available again. Restart Play to check it.".into());
        }
        let picker = Picker::open(state, &library, &files, Target::Bind(field), None)?;
        state.focus_resource(entity, slot);
        Ok((picker, library))
    }
}
