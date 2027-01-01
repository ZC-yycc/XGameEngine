//! 临时隐藏的子树仍保留控件身份。暂停键盘路由并保留编辑中的正文与选择。
use super::{Draft, WidgetId, WidgetTree};
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub(super) struct Inactive {
    pub(super) branches: HashSet<WidgetId>,
    pub(super) drafts: HashMap<WidgetId, Draft>,
}

impl WidgetTree {
    /// 由容器在切换可见子树时调用。只有已提交的组合输入属于草稿。
    pub fn set_branch_active(&mut self, root: WidgetId, active: bool) -> Result<(), String> {
        self.node(root)?;
        if root == self.root {
            return Err("Choose a child of the window.".into());
        }
        if active {
            if !self.input.inactive.branches.remove(&root) {
                return Ok(());
            }
            if self.focused().is_none() && !self.input.paused && self.popup().is_none() {
                let resume = self
                    .input
                    .inactive
                    .drafts
                    .keys()
                    .copied()
                    .find(|&id| self.within(root, id) && self.focusable(id));
                if resume.is_some() {
                    self.set_focus(resume);
                }
            }
        } else if self.input.inactive.branches.insert(root) {
            if let Some(id) = self.focused().filter(|&id| self.within(root, id)) {
                if let Some(mut draft) = self.input.draft.take() {
                    draft.suspend();
                    self.input.inactive.drafts.insert(id, draft);
                }
            }
            self.release_input(root);
        }
        self.refresh_hover();
        Ok(())
    }

    pub(in crate::tree) fn forget_inactive(&mut self, id: WidgetId) {
        self.input.inactive.branches.remove(&id);
        self.input.inactive.drafts.remove(&id);
    }
}
