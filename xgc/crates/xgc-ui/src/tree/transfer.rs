//! 跨窗只迁移子树的所有权。正文、订阅、反射字段和控件编号始终跟随实例。
use super::{Change, Damage, Node, Slot, WidgetId, WidgetTree};

impl WidgetTree {
    pub(super) fn vacate(&mut self, id: WidgetId) -> Node {
        let index = self.index(id).expect("只移除存活的控件");
        let slot = &mut self.slots[index];
        if slot.imported.take().is_some() {
            self.imports.remove(&id);
        }
        let node = slot.node.take().expect("子树内的边都指向存活节点");
        if let Some(next) = slot.generation.checked_add(1) {
            slot.generation = next;
            self.free.push(index as u32);
        }
        node
    }

    /// 两棵树的输入批已结束时调用。先核对容量和按键冲突，失败不拆原树。
    pub fn transfer_to(
        &mut self,
        root: WidgetId,
        dest: &mut Self,
        parent: WidgetId,
    ) -> Result<(), String> {
        let (previous, index) = self.position(root)?;
        let container = dest.container(parent)?;
        if !container.layout.has_room(container.children.len()) {
            return Err("A split accepts at most two children.".into());
        }
        let mut ids = vec![root];
        let mut next = 0;
        while next < ids.len() {
            ids.extend_from_slice(self.children(ids[next])?);
            next += 1;
        }
        if ids.len().saturating_sub(dest.free.len())
            > (u32::MAX as usize).saturating_sub(dest.slots.len())
        {
            return Err("Control limit reached.".into());
        }
        let active = self.transfer_input(root, dest)?;
        self.node_mut(previous)?.children.remove(index);
        for id in ids {
            let mut node = self.vacate(id);
            self.transfer_draft(id, dest);
            if id == root {
                node.parent = Some(parent);
            }
            node.layout.relocate();
            let at = dest.free.pop().unwrap_or_else(|| {
                let pos = dest.slots.len() as u32;
                dest.slots.push(Slot::default());
                pos
            });
            let slot = &mut dest.slots[at as usize];
            slot.imported = Some(id);
            slot.node = Some(node);
            dest.imports.insert(id, at);
            dest.queue(id, Damage::TEXT);
        }
        dest.node_mut(parent)?.children.push(root);
        self.notify(previous, Change::Children);
        dest.notify(parent, Change::Children);
        dest.notify(root, Change::Moved);
        if active {
            dest.set_branch_active(root, true)?;
        }
        Ok(())
    }
}
