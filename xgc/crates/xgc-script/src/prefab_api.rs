//! 旧端预制体生成脚本 API：`spawn_prefab` / `spawn_prefab_under`。
//!
//! 旧端由 `SceneLoader` 直接读预制体并同步追加场景实体；XGC 只能经帧末命令
//! 落盘，所以这里先把整棵子树构造成 `Command::Spawn`，并同帧写入
//! `ScriptView.pending_spawns`，让返回的根 ID 与所有子节点立刻可读。
//! 失败时保持旧端契约：返回 nil、留日志、游标和待结算状态一个字节都不动。

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::rc::Rc;

use mlua::Lua;
use xgc_base::EntityId;
use xgc_world::{
    remap_parent, Command, Component, ComponentData, EntityData, GlobalTransform, Parent,
    PrefabInstance, Transform, Value as FieldValue, World, WorldData,
};

use crate::engine_api::{Commands, View};
use crate::view::EntityView;

fn log_failure(path: &str, reason: &str) -> Option<u64> {
    eprintln!("script: spawn_prefab('{path}') 失败：{reason}");
    None
}

fn upsert_field(component: &mut ComponentData, field: &str, value: FieldValue) {
    if let Some(slot) = component.fields.iter_mut().find(|(name, _)| name == field) {
        slot.1 = value;
    } else {
        component.fields.push((field.to_owned(), value));
    }
}

fn remove_component<T: Component>(data: &mut EntityData) {
    data.components
        .retain(|component| component.component != T::ID);
}

fn parse_transform(data: &EntityData) -> Result<Transform, String> {
    let mut transform = Transform::default();
    let Some(component) = data
        .components
        .iter()
        .find(|component| component.component == Transform::ID)
    else {
        return Ok(transform);
    };
    for (field, value) in &component.fields {
        transform.set_field(field, value)?;
    }
    Ok(transform)
}

fn parse_parent(data: &EntityData) -> Option<EntityId> {
    data.components
        .iter()
        .find(|component| component.component == Parent::ID)
        .and_then(|component| {
            component.fields.iter().find_map(|(field, value)| {
                if field != "entity" {
                    return None;
                }
                match value {
                    FieldValue::Entity(raw) => Some(EntityId::from_raw(*raw)),
                    _ => None,
                }
            })
        })
}

fn compute_global(
    id: EntityId,
    locals: &BTreeMap<EntityId, Transform>,
    parents: &BTreeMap<EntityId, Option<EntityId>>,
    external_parent: Option<GlobalTransform>,
    has_global: &BTreeSet<EntityId>,
    cache: &mut BTreeMap<EntityId, GlobalTransform>,
    visiting: &mut HashSet<EntityId>,
) -> Result<GlobalTransform, String> {
    if let Some(global) = cache.get(&id) {
        return Ok(*global);
    }
    if !visiting.insert(id) {
        return Err(format!("预制体父链存在循环：{id}"));
    }
    let local = locals.get(&id).copied().unwrap_or_default();
    let parent = parents.get(&id).copied().flatten();
    let parent_global = match parent {
        Some(parent) if has_global.contains(&parent) => Some(compute_global(
            parent,
            locals,
            parents,
            external_parent,
            has_global,
            cache,
            visiting,
        )?),
        Some(parent) if locals.contains_key(&parent) => None,
        Some(_) => external_parent,
        None => None,
    };
    let global = match parent_global {
        Some(parent) => GlobalTransform::compose(&parent, &local),
        None => GlobalTransform::from_local(&local),
    };
    visiting.remove(&id);
    if global
        .position
        .iter()
        .chain(&global.rotation)
        .chain(&global.scale)
        .any(|value| !value.is_finite())
    {
        return Err(format!("预制体实体 {id} 的全局变换超出有限范围"));
    }
    cache.insert(id, global);
    Ok(global)
}

fn try_spawn(
    view: &View,
    commands: &Commands,
    source: Rc<crate::prefab_source::PrefabSource>,
    path: &str,
    parent_entity: Option<EntityId>,
    position: [f32; 3],
) -> Result<Option<u64>, String> {
    let (prefab, prefab_source) = source.load(path)?;
    if prefab.entities.is_empty() {
        eprintln!("script: spawn_prefab('{path}')：预制体是空的，什么都没生成");
        return Ok(None);
    }
    if position.iter().any(|value| !value.is_finite()) {
        return Err("预制体摆放位置必须是有限值".into());
    }
    let root = prefab
        .entities
        .iter()
        .find(|entity| !entity.components.iter().any(|c| c.component == Parent::ID))
        .map(|entity| entity.id)
        .ok_or_else(|| "预制体没有根实体".to_owned())?;

    let mut mapping = BTreeMap::new();
    let mut seen = BTreeSet::new();
    let next_id = {
        let view = view.borrow();
        let mut next = view.spawn_cursor;
        for entity in &prefab.entities {
            if !seen.insert(entity.id) {
                return Err(format!("预制体实体 ID 重复：{}", entity.id));
            }
            entity.id.validate().map_err(|error| error.to_string())?;
            let new_id = EntityId::from_raw(next);
            new_id.validate().map_err(|error| error.to_string())?;
            if view.entity(next).is_some() {
                return Err(format!("实体 ID 已被占用：{next}"));
            }
            mapping.insert(entity.id, new_id);
            next = next.saturating_add(1);
        }
        next
    };

    let external_parent = parent_entity.and_then(|parent| {
        view.borrow_mut()
            .world_transform(parent.raw())
            .map(|(position, rotation, scale)| GlobalTransform {
                position,
                rotation,
                scale,
            })
    });

    let mut new_entities = Vec::with_capacity(prefab.entities.len());
    for entity in &prefab.entities {
        let new_id = mapping[&entity.id];
        let mut data = entity.clone().with_id(new_id);
        data.revision = 0;
        remap_parent(&mut data, &mapping);
        remove_component::<PrefabInstance>(&mut data);
        data.components
            .push(ComponentData::from_component(&PrefabInstance {
                source: prefab_source.clone(),
                source_id: entity.id.raw(),
                root: entity.id == root,
            }));
        if entity.id == root {
            let transform = data
                .components
                .iter_mut()
                .find(|component| component.component == Transform::ID)
                .ok_or_else(|| "预制体实例根没有 Transform".to_owned())?;
            upsert_field(
                transform,
                "position",
                FieldValue::Vec3(position.map(f64::from)),
            );
            if let Some(parent) = parent_entity {
                remove_component::<Parent>(&mut data);
                data.components
                    .push(ComponentData::from_component(&Parent { entity: parent }));
            }
        }
        new_entities.push(data);
    }

    // 手工重算全局变换：World 的层级系统要到下一固定步才跑，而视口和后续脚本
    // 可能在一帧内就读取新预制体实体的位置。
    let mut locals = BTreeMap::new();
    let mut parents = BTreeMap::new();
    let mut has_global = BTreeSet::new();
    for entity in &new_entities {
        locals.insert(entity.id, parse_transform(entity)?);
        parents.insert(entity.id, parse_parent(entity));
        if entity
            .components
            .iter()
            .any(|component| component.component == GlobalTransform::ID)
        {
            has_global.insert(entity.id);
        }
    }
    let mut cache = BTreeMap::new();
    for entity in &mut new_entities {
        if !has_global.contains(&entity.id) {
            continue;
        }
        let mut visiting = HashSet::new();
        let global = compute_global(
            entity.id,
            &locals,
            &parents,
            external_parent,
            &has_global,
            &mut cache,
            &mut visiting,
        )?;
        let Some(component) = entity
            .components
            .iter_mut()
            .find(|component| component.component == GlobalTransform::ID)
        else {
            continue;
        };
        for field in GlobalTransform::fields() {
            let Some(value) = global.get_field(field.name) else {
                continue;
            };
            upsert_field(component, field.name, value);
        }
    }

    // 在临时世界里按真实组件目录验证整批数据，并生成与运行时同源的 EntityView。
    let data = WorldData {
        revision: 0,
        next_id,
        entities: new_entities,
        environment: Default::default(),
    };
    let mut temp =
        World::with_project_registry(source.registry()).map_err(|error| error.to_string())?;
    temp.restore_world_data(&data)?;
    let mut rows = Vec::with_capacity(data.entities.len());
    for entity in &data.entities {
        let key = temp
            .key(entity.id)
            .ok_or_else(|| format!("预制体实体 {} 未生成", entity.id))?;
        let mut row = EntityView::default();
        row.refresh(&temp, entity.id, key);
        rows.push(row);
    }

    let root_new = mapping[&root];
    for entity in &data.entities {
        commands.borrow_mut().push(Command::Spawn {
            data: entity.clone(),
        });
    }
    {
        let mut view = view.borrow_mut();
        view.spawn_cursor = next_id;
        for row in rows {
            view.pending_spawns.insert(row.id, row);
        }
    }
    Ok(Some(root_new.raw()))
}

fn spawn(
    view: &View,
    commands: &Commands,
    path: &str,
    parent: Option<i64>,
    position: [f32; 3],
) -> Option<u64> {
    let source = match view.borrow().prefab_source.clone() {
        Some(source) => source,
        None => {
            return log_failure(
                path,
                "宿主没有接入资产装载器（World 需要 with_scene_loader）",
            );
        }
    };
    let mut parent_entity = None;
    if let Some(raw) = parent {
        let raw = raw as u64;
        if view.borrow().entity(raw).is_some() {
            parent_entity = Some(EntityId::from_raw(raw));
        } else {
            eprintln!(
                "script: spawn_prefab_under('{path}') 的父实体 {raw} 不在当前场景里，实例挂到场景根"
            );
        }
    }
    match try_spawn(view, commands, source, path, parent_entity, position) {
        Ok(id) => id,
        Err(reason) => log_failure(path, &reason),
    }
}

pub(crate) fn register(lua: &Lua, commands: &Commands, view: &View) -> Result<(), String> {
    let spawn_view = Rc::clone(view);
    let spawn_commands = Rc::clone(commands);
    lua.globals()
        .set(
            "spawn_prefab",
            lua.create_function(
                move |_, (_ctx, path, x, y, z): (mlua::Value, String, f32, f32, f32)| {
                    Ok(spawn(&spawn_view, &spawn_commands, &path, None, [x, y, z])
                        .map(|id| id as i64))
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let under_view = Rc::clone(view);
    let under_commands = Rc::clone(commands);
    lua.globals()
        .set(
            "spawn_prefab_under",
            lua
                .create_function(
                    move |_,
                          (_ctx, path, parent, x, y, z): (
                        mlua::Value,
                        String,
                        i64,
                        f32,
                        f32,
                        f32,
                    )| {
                        Ok(
                            spawn(&under_view, &under_commands, &path, Some(parent), [x, y, z])
                                .map(|id| id as i64),
                        )
                    },
                )
                .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    Ok(())
}
