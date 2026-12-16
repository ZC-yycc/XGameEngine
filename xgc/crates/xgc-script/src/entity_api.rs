//! 旧端实体 / 变换脚本 API：自变换、实体查询、生成、销毁与改父。
//!
//! 旧端脚本直接改运行时 `Scene`，XGC 的写操作必须先进入帧末命令队列；
//! 帧内视图 `ScriptView` 同步更新，保证同一帧后续调用读得到最新值。
//! 查找不到实体时沿用旧端口径：向量返回零 / 单位值、字符串返回空串、
//! 写操作静默 no-op，不抛 Lua 错误。

use std::collections::BTreeSet;

use glam::{Quat, Vec3};
use mlua::Lua;
use xgc_base::EntityId;
use xgc_world::{Command, Component, ComponentData, Parent, Value as FieldValue};

use crate::engine_api::{push_set, push_transform, Commands, View};
use crate::rotation::euler_to_quat;
use crate::view::ScriptView;

mod entity;
mod spawn;
mod transform;

const BODY_KIND_DYNAMIC: &str = "dynamic";
const BODY_KIND_STATIC: &str = "static";
const SHAPE_BALL: &str = "ball";
const SHAPE_CUBOID: &str = "cuboid";

fn component(name: &str) -> ComponentData {
    crate::component_data::default_component(name).expect("内置组件名必须注册")
}

fn set_field(data: &mut ComponentData, field: &str, value: FieldValue) {
    if let Some(slot) = data.fields.iter_mut().find(|(name, _)| name == field) {
        slot.1 = value;
        return;
    }
    data.fields.push((field.to_string(), value));
}

fn vec3(value: [f32; 3]) -> FieldValue {
    FieldValue::Vec3(value.map(f64::from))
}

fn quat(value: [f32; 4]) -> FieldValue {
    FieldValue::Quat(value.map(f64::from))
}

fn raw_id(id: i64) -> Option<u64> {
    (id > 0).then_some(id as u64)
}

/// 给实体写变换字段：已有 `core.transform` 走 `SetField`；没有组件时整件补上，
/// 避免对不存在的组件发 `SetField` 让整批脚本命令计划失败。
fn set_transform_field(
    commands: &Commands,
    view: &mut ScriptView,
    id: u64,
    field: &str,
    value: FieldValue,
) {
    let Some(row) = view.entity(id) else {
        return;
    };
    if row.position.is_some() {
        push_transform(commands, view, id, field, value);
        return;
    }
    let mut data = component("core.transform");
    set_field(&mut data, field, value);
    if let Some(row) = view.entity_mut(id) {
        row.position = Some([0.0; 3]);
        row.rotation = [0.0, 0.0, 0.0, 1.0];
        row.scale = Some([1.0; 3]);
        match field {
            "position" => {
                row.position = data
                    .fields
                    .iter()
                    .find(|(name, _)| name == field)
                    .and_then(|(_, value)| value.as_vec3())
            }
            "rotation" => {
                row.rotation = data
                    .fields
                    .iter()
                    .find(|(name, _)| name == field)
                    .and_then(|(_, value)| value.as_quat())
                    .unwrap_or(row.rotation)
            }
            "scale" => {
                row.scale = data
                    .fields
                    .iter()
                    .find(|(name, _)| name == field)
                    .and_then(|(_, value)| value.as_vec3())
                    .or(row.scale)
            }
            _ => {}
        }
    }
    commands.borrow_mut().push(Command::AddComponent {
        entity: EntityId::from_raw(id),
        component: data,
    });
}

/// 一次写出局部 TRS（改父时用）：有组件就三条 SetField，没有就一个 AddComponent。
fn set_transform_values(
    commands: &Commands,
    view: &mut ScriptView,
    id: u64,
    position: [f32; 3],
    rotation: [f32; 4],
    scale: [f32; 3],
) {
    let Some(row) = view.entity(id) else {
        return;
    };
    if row.position.is_some() {
        let view = &mut *view;
        push_transform(commands, view, id, "position", vec3(position));
        push_transform(commands, view, id, "rotation", quat(rotation));
        push_transform(commands, view, id, "scale", vec3(scale));
        return;
    }
    let mut data = component("core.transform");
    set_field(&mut data, "position", vec3(position));
    set_field(&mut data, "rotation", quat(rotation));
    set_field(&mut data, "scale", vec3(scale));
    if let Some(row) = view.entity_mut(id) {
        row.position = Some(position);
        row.rotation = rotation;
        row.scale = Some(scale);
    }
    commands.borrow_mut().push(Command::AddComponent {
        entity: EntityId::from_raw(id),
        component: data,
    });
}

fn normalize(rotation: [f32; 4]) -> [f32; 4] {
    let quat = Quat::from_array(rotation);
    if quat.is_finite() && quat.length_squared() > 0.0 {
        quat.normalize().to_array()
    } else {
        [0.0, 0.0, 0.0, 1.0]
    }
}

fn command_target(command: &Command) -> u64 {
    match command {
        Command::SetField { entity, .. }
        | Command::AddComponent { entity, .. }
        | Command::RemoveComponent { entity, .. }
        | Command::Despawn { entity } => entity.raw(),
        Command::Spawn { data } | Command::Replace { data } => data.id.raw(),
    }
}

/// 收集子树（含尚未结算的 spawn），子节点在前。已在本帧销毁的节点跳过。
fn collect_subtree(view: &ScriptView, root: u64) -> Vec<u64> {
    let mut ids = vec![root];
    let mut cursor = 0;
    while cursor < ids.len() {
        let parent = EntityId::from_raw(ids[cursor]);
        cursor += 1;
        let mut children: Vec<u64> = view
            .entities
            .iter()
            .filter(|row| !view.is_destroyed(row.id) && row.parent == Some(parent))
            .map(|row| row.id)
            .collect();
        children.extend(
            view.pending_spawns
                .values()
                .filter(|row| row.parent == Some(parent))
                .map(|row| row.id),
        );
        children.sort_unstable();
        children.dedup();
        for child in children {
            if !ids.contains(&child) {
                ids.push(child);
            }
        }
    }
    ids
}

fn destroy_entity(view: &mut ScriptView, commands: &Commands, root: u64) {
    if view.entity(root).is_none() {
        return;
    }
    let ids = collect_subtree(view, root);
    let targets: BTreeSet<u64> = ids.iter().copied().collect();
    commands
        .borrow_mut()
        .retain(|command| !targets.contains(&command_target(command)));
    let live: BTreeSet<u64> = view
        .entities
        .iter()
        .filter(|row| !view.is_destroyed(row.id) && targets.contains(&row.id))
        .map(|row| row.id)
        .collect();
    // 先子后父，避免任何按父子顺序结算的实现看到悬空子节点。
    for id in ids.iter().rev() {
        if live.contains(id) {
            commands.borrow_mut().push(Command::Despawn {
                entity: EntityId::from_raw(*id),
            });
        }
    }
    for id in ids {
        view.mark_destroyed(id);
    }
}

fn set_parent(view: &mut ScriptView, commands: &Commands, child: i64, parent: i64) {
    let Some(child_raw) = raw_id(child) else {
        return;
    };
    let new_parent = if parent <= 0 {
        None
    } else {
        let Some(parent_raw) = raw_id(parent) else {
            return;
        };
        if parent_raw == child_raw || view.entity(parent_raw).is_none() {
            return;
        }
        // 新父节点不能位于自己的子树里，否则形成环。
        let mut cursor = Some(EntityId::from_raw(parent_raw));
        let mut seen = BTreeSet::new();
        while let Some(id) = cursor {
            if id.raw() == child_raw {
                return;
            }
            if !seen.insert(id.raw()) {
                return;
            }
            cursor = view.entity(id.raw()).and_then(|row| row.parent);
        }
        Some(EntityId::from_raw(parent_raw))
    };
    let Some(row) = view.entity(child_raw) else {
        return;
    };
    let old_parent = row.parent;
    if old_parent == new_parent {
        return;
    }
    let Some((world_position, world_rotation, world_scale)) = view.world_transform(child_raw)
    else {
        return;
    };
    let old_local = view
        .entity(child_raw)
        .and_then(|row| row.scale)
        .unwrap_or([1.0; 3]);
    let local_position = view.local_position_under(new_parent, world_position);
    let local_rotation = view.local_rotation_under(new_parent, world_rotation);
    let local_scale = view.local_scale_under(new_parent, world_scale, old_local);

    let entity = EntityId::from_raw(child_raw);
    match (old_parent, new_parent) {
        (Some(_), None) => commands.borrow_mut().push(Command::RemoveComponent {
            entity,
            component: Parent::ID,
        }),
        (None, Some(parent)) => {
            let mut data = component("core.parent");
            set_field(&mut data, "entity", FieldValue::Entity(parent.raw()));
            commands.borrow_mut().push(Command::AddComponent {
                entity,
                component: data,
            });
        }
        (Some(_), Some(parent)) => push_set(
            commands,
            child_raw,
            Parent::ID,
            "entity",
            FieldValue::Entity(parent.raw()),
        ),
        (None, None) => {}
    }
    set_transform_values(
        commands,
        view,
        child_raw,
        local_position,
        local_rotation,
        local_scale,
    );
    if let Some(row) = view.entity_mut(child_raw) {
        row.parent = new_parent;
    }
}

fn rotate_self(view: &mut ScriptView, commands: &Commands, self_id: u64, degrees: [f32; 3]) {
    let Some(row) = view.entity(self_id) else {
        return;
    };
    let delta = Quat::from_array(euler_to_quat(degrees));
    let current = Quat::from_array(row.rotation);
    let rotation = normalize((delta * current).to_array());
    set_transform_field(commands, view, self_id, "rotation", quat(rotation));
}

fn axis_direction(view: &mut ScriptView, id: u64, axis: Vec3) -> [f32; 3] {
    let rotation = view.world_rotation(id).unwrap_or([0.0, 0.0, 0.0, 1.0]);
    (Quat::from_array(rotation) * axis).to_array()
}

/// 注册本批旧脚本全局函数；在 `engine_api::register` 末尾调用。
pub fn register(lua: &Lua, commands: &Commands, view: &View, self_id: u64) -> Result<(), String> {
    transform::register(lua, commands, view, self_id)?;
    entity::register(lua, commands, view, self_id)?;
    spawn::register(lua, commands, view, self_id)
}
