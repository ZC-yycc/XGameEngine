use std::any::Any;
use std::sync::atomic::{AtomicU64, Ordering};

use crate::{Container, Control};
use xgc_reflect::{FieldPath, FieldSchema, MethodSchema, Value};

#[cfg(test)]
mod tests;

pub mod input;
pub mod layout;
pub mod outline;
mod transfer;
pub mod visual;
use layout::{Damage, Measure, Update};

/// 出生树和槽位代次共同分配唯一编号，跨窗口移动仍由当前所在树独占。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub struct WidgetId {
    tree: u64,
    slot: u32,
    generation: u32,
}

/// 仅通知已提交的变化。订阅随实例移动，随实例销毁，不属于反射数据。
#[derive(Clone, Copy, Debug)]
pub enum Change<'a> {
    Property(&'a FieldPath),
    Method(&'a str),
    Moved,
    Children,
}

type Behavior = Box<dyn FnMut(WidgetId, Change<'_>)>;

// 异构节点只擦除类型，不复制字段表或维护第二份实例值。
trait Properties {
    fn role(&self) -> input::Role;
    fn accessible_name(&self) -> &str;
    fn data(&self) -> &dyn Any;
    fn measure(&self, measure: &mut Measure<'_>) -> [f64; 2];
    fn damage(&self, change: Change<'_>) -> Damage;
    fn interactive(&self) -> bool;
    fn accepts_children(&self) -> bool;
    fn schema(&self) -> &FieldSchema;
    fn methods(&self) -> Vec<&MethodSchema>;
    fn read(&self, path: &FieldPath) -> Result<Value, String>;
    fn write(&mut self, path: &FieldPath, value: Value) -> Result<bool, String>;
    fn invoke(&mut self, method: &str, args: &[Value]) -> Result<(Option<Value>, bool), String>;
}

impl<T: Control> Properties for T {
    fn role(&self) -> input::Role {
        T::ROLE
    }
    fn accessible_name(&self) -> &str {
        Control::accessible_name(self)
    }
    fn measure(&self, measure: &mut Measure<'_>) -> [f64; 2] {
        Control::measure(self, measure)
    }
    fn damage(&self, change: Change<'_>) -> Damage {
        Control::damage(self, change)
    }
    fn interactive(&self) -> bool {
        Control::interactive(self)
    }
    fn data(&self) -> &dyn Any {
        self
    }
    fn accepts_children(&self) -> bool {
        T::ACCEPTS_CHILDREN
    }
    fn schema(&self) -> &FieldSchema {
        T::control_type().schema()
    }
    fn methods(&self) -> Vec<&MethodSchema> {
        T::control_type().methods().collect()
    }
    fn read(&self, path: &FieldPath) -> Result<Value, String> {
        T::control_type().read(self, path)
    }
    fn write(&mut self, path: &FieldPath, value: Value) -> Result<bool, String> {
        T::control_type().write(self, path, value)
    }
    fn invoke(&mut self, method: &str, args: &[Value]) -> Result<(Option<Value>, bool), String> {
        T::control_type().invoke(self, method, args)
    }
}

struct Node {
    parent: Option<WidgetId>,
    children: Vec<WidgetId>,
    properties: Box<dyn Properties>,
    behaviors: Vec<Behavior>,
    hooks: Option<Box<input::Hooks>>,
    layout: layout::Cache,
}

impl Node {
    fn new(parent: Option<WidgetId>, properties: impl Control) -> Self {
        Self {
            parent,
            children: Vec::new(),
            properties: Box::new(properties),
            behaviors: Vec::new(),
            hooks: None,
            layout: layout::Cache::default(),
        }
    }
}

#[derive(Default)]
struct Slot {
    imported: Option<WidgetId>,
    generation: u32,
    node: Option<Node>,
    damage: Option<Damage>,
}

pub struct WidgetTree {
    root: WidgetId,
    slots: Vec<Slot>,
    imports: std::collections::HashMap<WidgetId, u32>,
    free: Vec<u32>,
    pending: Vec<u32>,
    layout: layout::State,
    input: input::State,
}

impl Default for WidgetTree {
    fn default() -> Self {
        Self::new()
    }
}

impl WidgetTree {
    /// 每棵树有一个固定的根容器，根的生命期和树相同。
    pub fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(1);
        let tree = NEXT
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            .expect("控件树编号耗尽");
        let root = WidgetId {
            tree,
            slot: 0,
            generation: 0,
        };
        Self {
            root,
            imports: Default::default(),
            slots: vec![Slot {
                imported: None,
                node: Some(Node::new(None, Container::default())),
                damage: Some(Damage::TEXT),
                generation: 0,
            }],
            free: Vec::new(),
            pending: vec![0],
            layout: layout::State::default(),
            input: input::State::default(),
        }
    }

    pub fn root(&self) -> WidgetId {
        self.root
    }

    fn index(&self, id: WidgetId) -> Result<usize, String> {
        let index = id.slot as usize;
        if id.tree == self.root.tree
            && self.slots.get(index).is_some_and(|s| {
                s.generation == id.generation && s.node.is_some() && s.imported.is_none()
            })
        {
            return Ok(index);
        }
        self.imports
            .get(&id)
            .map(|&at| at as usize)
            .ok_or_else(|| "Control no longer available in this tree".into())
    }

    fn node(&self, id: WidgetId) -> Result<&Node, String> {
        Ok(self.slots[self.index(id)?]
            .node
            .as_ref()
            .expect("已检查存活"))
    }

    fn node_mut(&mut self, id: WidgetId) -> Result<&mut Node, String> {
        let index = self.index(id)?;
        Ok(self.slots[index].node.as_mut().expect("已检查存活"))
    }

    pub fn get<T: Control>(&self, id: WidgetId) -> Option<&T> {
        self.node(id).ok()?.properties.data().downcast_ref()
    }

    pub fn parent(&self, id: WidgetId) -> Result<Option<WidgetId>, String> {
        Ok(self.node(id)?.parent)
    }

    pub fn children(&self, id: WidgetId) -> Result<&[WidgetId], String> {
        Ok(&self.node(id)?.children)
    }

    fn container(&self, id: WidgetId) -> Result<&Node, String> {
        let node = self.node(id)?;
        if !node.properties.accepts_children() {
            return Err("Select a container".into());
        }
        Ok(node)
    }

    pub fn mount<T: Control>(
        &mut self,
        parent: WidgetId,
        properties: T,
    ) -> Result<WidgetId, String> {
        let target = self.container(parent)?;
        if !target.layout.has_room(target.children.len()) {
            return Err("A split accepts at most two children.".into());
        }
        T::control_type().validate_instance(&properties)?;
        let slot = if let Some(index) = self.free.pop() {
            index
        } else {
            let next = u32::try_from(self.slots.len()).map_err(|_| "Control limit reached")?;
            self.slots.push(Slot::default());
            next
        };
        let entry = &mut self.slots[slot as usize];
        let id = WidgetId {
            slot,
            generation: entry.generation,
            tree: self.root.tree,
        };
        entry.node = Some(Node::new(Some(parent), properties));
        self.node_mut(parent)?.children.push(id);
        self.queue(id, Damage::TEXT);
        self.notify(parent, Change::Children);
        Ok(id)
    }

    fn position(&self, id: WidgetId) -> Result<(WidgetId, usize), String> {
        let parent = self.parent(id)?.ok_or("The root must stay in place")?;
        let index = self
            .children(parent)?
            .iter()
            .position(|child| *child == id)
            .expect("父子边必须同时存在");
        Ok((parent, index))
    }

    /// index 是移动结束后的下标。先验证完整父链和边界，再改两端的关系。
    pub fn move_to(
        &mut self,
        id: WidgetId,
        parent: WidgetId,
        index: usize,
    ) -> Result<bool, String> {
        let (previous, old) = self.position(id)?;
        let target = self.container(parent)?;
        let end = target.children.len() - usize::from(parent == previous);
        if !target.layout.has_room(end) {
            return Err("A split accepts at most two children.".into());
        }
        if index > end {
            return Err("Child index out of bounds".into());
        }
        if parent == previous && old == index {
            return Ok(false);
        }
        let mut cursor = Some(parent);
        while let Some(ancestor) = cursor {
            if ancestor == id {
                return Err("Cannot move a control into its own subtree".into());
            }
            cursor = self.parent(ancestor)?;
        }
        self.node_mut(previous)?.children.remove(old);
        self.node_mut(parent)?.children.insert(index, id);
        self.node_mut(id)?.parent = Some(parent);
        self.notify(previous, Change::Children);
        if parent != previous {
            self.notify(parent, Change::Children);
        }
        self.notify(id, Change::Moved);
        Ok(true)
    }

    /// 迭代释放整棵子树。换代耗尽的槽永久退役，绝不绕回旧编号。
    pub fn destroy(&mut self, id: WidgetId) -> Result<(), String> {
        let (parent, position) = self.position(id)?;
        self.release_input(id);
        self.remove_commands(id);
        self.node_mut(parent)?.children.remove(position);
        let mut stack = vec![id];
        while let Some(current) = stack.pop() {
            self.forget_inactive(current);
            stack.extend(self.vacate(current).children);
        }
        self.notify(parent, Change::Children);
        Ok(())
    }

    pub fn schema(&self, id: WidgetId) -> Result<&FieldSchema, String> {
        Ok(self.node(id)?.properties.schema())
    }

    pub fn methods(&self, id: WidgetId) -> Result<Vec<&MethodSchema>, String> {
        Ok(self.node(id)?.properties.methods())
    }

    pub fn read(&self, id: WidgetId, path: &FieldPath) -> Result<Value, String> {
        self.node(id)?.properties.read(path)
    }

    pub fn write(&mut self, id: WidgetId, path: &FieldPath, value: Value) -> Result<bool, String> {
        let changed = self.node_mut(id)?.properties.write(path, value)?;
        if changed {
            self.notify(id, Change::Property(path));
        }
        Ok(changed)
    }

    pub fn invoke(
        &mut self,
        id: WidgetId,
        method: &str,
        args: &[Value],
    ) -> Result<Option<Value>, String> {
        let (result, changed) = self.node_mut(id)?.properties.invoke(method, args)?;
        if changed {
            self.notify(id, Change::Method(method));
        }
        Ok(result)
    }

    pub fn on_change(
        &mut self,
        id: WidgetId,
        behavior: impl FnMut(WidgetId, Change<'_>) + 'static,
    ) -> Result<(), String> {
        self.node_mut(id)?.behaviors.push(Box::new(behavior));
        Ok(())
    }

    fn notify(&mut self, id: WidgetId, change: Change<'_>) {
        self.changed(id, change);
        self.refresh_input(id);
        for behavior in &mut self.node_mut(id).expect("通知只发往存活控件").behaviors {
            behavior(id, change);
        }
    }

    fn queue(&mut self, id: WidgetId, damage: Damage) {
        let index = self.index(id).expect("只标记存活的控件");
        let slot = &mut self.slots[index];
        if let Some(pending) = &mut slot.damage {
            pending.merge(damage);
        } else {
            self.pending.push(index as u32);
            slot.damage = Some(damage);
        }
    }

    /// 每槽合并变化原因，复用时只报告新的活实例。取出通知不会清除未完成的布局工作。
    pub fn take_updates(&mut self) -> Vec<Update> {
        let mut updates = Vec::with_capacity(self.pending.len());
        for index in self.pending.drain(..) {
            let slot = &mut self.slots[index as usize];
            let damage = slot.damage.take().expect("每个排队槽都有变化");
            if slot.node.is_some() {
                let widget = slot.imported.unwrap_or(WidgetId {
                    tree: self.root.tree,
                    slot: index,
                    generation: slot.generation,
                });
                updates.push(Update { widget, damage });
            }
        }
        updates
    }
}
