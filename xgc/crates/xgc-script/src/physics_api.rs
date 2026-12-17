//! 旧端物理脚本 API：刚体查询、碰撞层、会话重力、力 / 冲量 / 力矩与射线。
//!
//! 旧端直接改运行时物理配置或向刚体句柄立即施力；XGC 的碰撞层走帧末
//! `SetField` / `AddComponent` 命令，重力和冲量类输入先登记到 `ScriptView`，
//! 由运行时在命令结算后交给下一次 Rapier 固定步。没有刚体的实体保持旧端
//! 静默 no-op；射线查询必须当帧同步拿结果，所以物理系统在固定步后往世界装入
//! 只读查询句柄，视图每帧复制该句柄，脚本阶段直接查最新碰撞体。

use std::rc::Rc;

use mlua::{Lua, Table, Value as LuaValue};
use xgc_base::EntityId;
use xgc_world::{
    CollisionLayer, Command, Component, PhysicsInput, RaycastHit, RaycastQuery, Value as FieldValue,
};

use crate::engine_api::{push_set, Commands, View};

fn raw_id(id: i64) -> Option<u64> {
    // 旧端 id_of 允许 0 号实体；负数是缺失哨兵。
    (id >= 0).then_some(id as u64)
}

fn finite_vec(x: f64, y: f64, z: f64) -> Option<[f32; 3]> {
    let vector = [x as f32, y as f32, z as f32];
    vector
        .iter()
        .all(|value| value.is_finite())
        .then_some(vector)
}

fn register_input(
    lua: &Lua,
    view: &View,
    name: &str,
    make: fn([f32; 3]) -> PhysicsInput,
) -> Result<(), String> {
    let input_view = Rc::clone(view);
    lua.globals()
        .set(
            name,
            lua.create_function(
                move |_, (_ctx, id, x, y, z): (LuaValue, i64, f64, f64, f64)| {
                    let Some(id) = raw_id(id) else {
                        return Ok(());
                    };
                    let Some(vector) = finite_vec(x, y, z) else {
                        return Ok(());
                    };
                    let has_body = input_view
                        .borrow()
                        .entity(id)
                        .is_some_and(|row| row.has_physics);
                    if has_body {
                        input_view
                            .borrow_mut()
                            .physics_inputs
                            .push((EntityId::from_raw(id), make(vector)));
                    }
                    Ok(())
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;
    Ok(())
}

fn query_raycast(
    view: &View,
    self_id: u64,
    origin: [f32; 3],
    direction: [f32; 3],
    max_distance: f32,
    layer_mask: Option<u32>,
) -> Option<RaycastHit> {
    let (handle, exclude_entity) = {
        let view = view.borrow();
        // 旧端用 0 表示无实体上下文；XGC 的 0 号是合法实体，所以按“当前挂载实体
        // 是否存在于视图”判断，避免 0 号实体脚本被自己的刚体挡住射线。
        let exclude = view.entity(self_id).map(|_| EntityId::from_raw(self_id));
        (view.raycast.clone(), exclude)
    };
    handle.raycast(&RaycastQuery {
        origin,
        direction,
        max_distance,
        exclude_entity,
        layer_mask,
    })
}

fn ray_hit_table(lua: &Lua, hit: Option<RaycastHit>) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    let (hit_flag, point, normal, distance, entity, is_sensor) = match hit {
        Some(hit) => (
            true,
            hit.point,
            hit.normal,
            hit.distance,
            hit.entity.map_or(0, |id| id.raw() as i64),
            hit.is_sensor,
        ),
        // 永远返回全部字段：旧端 miss 哨兵是零位置、+Y 法线、无实体，脚本可无判空读取。
        None => (false, [0.0, 0.0, 0.0], [0.0, 1.0, 0.0], 0.0, 0, false),
    };
    table.set("hit", hit_flag)?;
    table.set("point", crate::engine_api::vector_table(lua, point)?)?;
    table.set("normal", crate::engine_api::vector_table(lua, normal)?)?;
    table.set("distance", distance)?;
    table.set("entity", entity)?;
    table.set("is_sensor", is_sensor)?;
    Ok(table)
}

pub(crate) fn register(
    lua: &Lua,
    commands: &Commands,
    view: &View,
    self_id: u64,
) -> Result<(), String> {
    let has_view = Rc::clone(view);
    lua.globals()
        .set(
            "has_physics",
            lua.create_function(move |_, (_ctx, id): (LuaValue, i64)| {
                Ok(raw_id(id).is_some_and(|id| {
                    has_view
                        .borrow()
                        .entity(id)
                        .is_some_and(|row| row.has_physics)
                }))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let layer_view = Rc::clone(view);
    lua.globals()
        .set(
            "layer",
            lua.create_function(
                move |_, (_ctx, id): (LuaValue, i64)| -> mlua::Result<Option<i64>> {
                    Ok(raw_id(id).and_then(|id| {
                        layer_view
                            .borrow()
                            .entity(id)
                            .map(|row| i64::from(row.layer))
                    }))
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_layer_commands = Rc::clone(commands);
    let set_layer_view = Rc::clone(view);
    lua.globals()
        .set(
            "set_layer",
            lua.create_function(
                move |_, (_ctx, id, layer): (LuaValue, i64, i64)| -> mlua::Result<bool> {
                    let Some(id) = raw_id(id) else {
                        return Ok(false);
                    };
                    // 旧端 set_layer 先按 u8 截断再 sanitize_layer（& 31）。
                    let layer = (layer as u8) & 31;
                    let has_layer = {
                        let view = set_layer_view.borrow();
                        let Some(row) = view.entity(id) else {
                            return Ok(false);
                        };
                        row.has_layer
                    };
                    if has_layer {
                        push_set(
                            &set_layer_commands,
                            id,
                            CollisionLayer::ID,
                            "index",
                            FieldValue::I64(i64::from(layer)),
                        );
                    } else {
                        // 同帧 xgc.add 已排队的层组件要就地改初值，不能再排一个
                        // AddComponent，否则命令计划会因重复组件整批失效。
                        let mut updated_pending = false;
                        for command in set_layer_commands.borrow_mut().iter_mut() {
                            if let Command::AddComponent { entity, component } = command {
                                if entity.raw() == id && component.component == CollisionLayer::ID {
                                    if let Some(slot) = component
                                        .fields
                                        .iter_mut()
                                        .find(|(name, _)| name == "index")
                                    {
                                        slot.1 = FieldValue::I64(i64::from(layer));
                                    }
                                    updated_pending = true;
                                    break;
                                }
                            }
                        }
                        if !updated_pending {
                            let mut component =
                                crate::component_data::default_component("core.layer")?;
                            if let Some(slot) = component
                                .fields
                                .iter_mut()
                                .find(|(name, _)| name == "index")
                            {
                                slot.1 = FieldValue::I64(i64::from(layer));
                            }
                            set_layer_commands.borrow_mut().push(Command::AddComponent {
                                entity: EntityId::from_raw(id),
                                component,
                            });
                        }
                    }
                    let mut view = set_layer_view.borrow_mut();
                    let row = view.entity_mut(id).expect("目标存在");
                    row.has_layer = true;
                    row.layer = layer;
                    Ok(true)
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let gravity_view = Rc::clone(view);
    lua.globals()
        .set(
            "gravity",
            lua.create_function(move |lua, _ctx: LuaValue| {
                let gravity = gravity_view.borrow().gravity();
                let table = lua.create_table()?;
                table.set("x", gravity[0])?;
                table.set("y", gravity[1])?;
                table.set("z", gravity[2])?;
                Ok(LuaValue::Table(table))
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_gravity_view = Rc::clone(view);
    lua.globals()
        .set(
            "set_gravity",
            lua.create_function(move |_, (_ctx, x, y, z): (LuaValue, f64, f64, f64)| {
                if let Some(gravity) = finite_vec(x, y, z) {
                    set_gravity_view.borrow_mut().stage_gravity(gravity);
                }
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let raycast_view = Rc::clone(view);
    lua.globals()
        .set(
            "raycast",
            lua.create_function(
                move |lua,
                      (_ctx, ox, oy, oz, dx, dy, dz, max_dist): (
                    LuaValue,
                    f32,
                    f32,
                    f32,
                    f32,
                    f32,
                    f32,
                    f32,
                )| {
                    let hit = query_raycast(
                        &raycast_view,
                        self_id,
                        [ox, oy, oz],
                        [dx, dy, dz],
                        max_dist,
                        None,
                    );
                    ray_hit_table(lua, hit)
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let masked_view = Rc::clone(view);
    lua.globals()
        .set(
            "raycast_masked",
            lua.create_function(
                move |lua,
                      (_ctx, ox, oy, oz, dx, dy, dz, max_dist, mask): (
                    LuaValue,
                    f32,
                    f32,
                    f32,
                    f32,
                    f32,
                    f32,
                    f32,
                    u32,
                )| {
                    let hit = query_raycast(
                        &masked_view,
                        self_id,
                        [ox, oy, oz],
                        [dx, dy, dz],
                        max_dist,
                        Some(mask),
                    );
                    ray_hit_table(lua, hit)
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    register_input(lua, view, "apply_force", PhysicsInput::Force)?;
    register_input(lua, view, "apply_impulse", PhysicsInput::Impulse)?;
    register_input(lua, view, "add_torque", PhysicsInput::Torque)?;
    Ok(())
}
