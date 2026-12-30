//! 脚本仅持有显式开放的列快照。Lua 闭包不能持有对世界或已回收行的引用。
use crate::{Column, ComponentId, MethodAccess, MethodCall, MethodSchema, Value, World};
use std::collections::HashMap;
use xgc_base::EntityId;

#[derive(Default)]
pub struct MethodView {
    rows: HashMap<EntityId, (usize, usize)>,
    columns: HashMap<(usize, ComponentId), Box<dyn Column>>,
    methods: HashMap<&'static str, (ComponentId, Vec<&'static MethodSchema>)>,
}

impl std::fmt::Debug for MethodView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MethodView")
            .field("rows", &self.rows.len())
            .finish_non_exhaustive()
    }
}

impl Clone for MethodView {
    fn clone(&self) -> Self {
        Self {
            rows: self.rows.clone(),
            methods: self.methods.clone(),
            columns: self
                .columns
                .iter()
                .map(|(k, c)| (*k, c.clone_box()))
                .collect(),
        }
    }
}

impl MethodView {
    pub fn refresh(&mut self, world: &World) {
        self.rows.clear();
        self.columns.clear();
        self.methods.clear();
        for (index, arch) in world
            .archetypes
            .iter()
            .enumerate()
            .filter(|(_, a)| !a.entities.is_empty())
        {
            let mut any = false;
            for (&id, column) in arch.columns.iter() {
                let Some((name, methods)) = column.script_methods() else {
                    continue;
                };
                self.columns.insert((index, id), column.clone_box());
                self.methods.insert(name, (id, methods));
                any = true;
            }
            if any {
                for (row, &key) in arch.entities.iter().enumerate() {
                    if let Some(id) = world.entity(key) {
                        self.rows.insert(id, (index, row));
                    }
                }
            }
        }
    }

    pub fn component_id(&self, component: &str) -> Option<ComponentId> {
        self.methods.get(component).map(|(id, _)| *id)
    }

    pub fn signatures(&self, entity: EntityId, component: &str) -> &[&'static MethodSchema] {
        let Some(&(arch, _)) = self.rows.get(&entity) else {
            return &[];
        };
        let Some((id, methods)) = self.methods.get(component) else {
            return &[];
        };
        if self.columns.contains_key(&(arch, *id)) {
            methods
        } else {
            &[]
        }
    }

    pub fn resolve(
        &self,
        component: &str,
        method: &str,
    ) -> Option<(ComponentId, &'static MethodSchema)> {
        let (id, methods) = self.methods.get(component)?;
        Some((*id, methods.iter().copied().find(|m| m.name == method)?))
    }

    pub fn call(
        &self,
        entity: EntityId,
        component: ComponentId,
        name: &str,
        args: &[Value],
    ) -> Result<MethodCall, String> {
        let &(arch, row) = self
            .rows
            .get(&entity)
            .ok_or("Missing script method target")?;
        let column = self
            .columns
            .get(&(arch, component))
            .ok_or("Missing method component")?;
        column.call_method(row, entity, name, args, MethodAccess::Script)
    }

    /// 返回被替换的字段，供脚本初始化失败时按写入顺序逆向还原。
    pub fn stage(
        &mut self,
        entity: EntityId,
        component: ComponentId,
        field: &str,
        value: &Value,
    ) -> Option<Value> {
        let &(arch, row) = self.rows.get(&entity)?;
        self.columns
            .get_mut(&(arch, component))?
            .write_field(row, field, value)
            .ok()
    }
}
