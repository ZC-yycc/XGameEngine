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

impl WidgetTree {
    /// 落点确定后、改变窗口归属前检查目标树。实际移交时重复校验。
    pub fn check_shortcuts(&self, root: WidgetId, dest: &Self) -> Result<(), String> {
        self.parent(root)?;
        let inside = |target| self.within(root, target);
        for (key, mods, target) in &self.input.shortcuts {
            if inside(*target)
                && dest
                    .input
                    .shortcuts
                    .iter()
                    .any(|(k, m, _)| k == key && m == mods)
            {
                return Err("A shortcut in this panel is already used in that window.".into());
            }
        }
        Ok(())
    }

    pub(in crate::tree) fn transfer_input(
        &mut self,
        root: WidgetId,
        dest: &mut Self,
    ) -> Result<bool, String> {
        self.check_shortcuts(root, dest)?;
        let active = !self.input.inactive.branches.contains(&root);
        self.set_branch_active(root, false)?;
        let commands = std::mem::take(&mut self.input.shortcuts);
        for command in commands {
            if self.within(root, command.2) {
                dest.input.shortcuts.push(command);
            } else {
                self.input.shortcuts.push(command);
            }
        }
        Ok(active)
    }
    pub(in crate::tree) fn transfer_draft(&mut self, id: WidgetId, dest: &mut Self) {
        if self.input.inactive.branches.remove(&id) {
            dest.input.inactive.branches.insert(id);
        }
        if let Some(draft) = self.input.inactive.drafts.remove(&id) {
            dest.input.inactive.drafts.insert(id, draft);
        }
    }
}
