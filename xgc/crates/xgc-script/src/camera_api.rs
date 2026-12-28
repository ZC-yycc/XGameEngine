//! Lua 相机接口读取帧内姿态视图，通过世界字段命令写入。

use std::rc::Rc;

use mlua::{Lua, Value as LuaValue};
use xgc_base::EntityId;
use xgc_world::{Camera, Component, Value};

use crate::engine_api::{push_set, push_transform, Commands, View};
use crate::rotation::euler_to_quat;
use crate::view::ScriptView;

pub(crate) fn register(
    lua: &Lua,
    commands: &Commands,
    view: &View,
    self_id: u64,
) -> mlua::Result<()> {
    let globals = lua.globals();
    let look_view = Rc::clone(view);
    let look_commands = Rc::clone(commands);
    globals.set(
        "look_at",
        lua.create_function(move |_, (_ctx, x, y, z): (LuaValue, f32, f32, f32)| {
            look_at(
                &look_commands,
                &mut look_view.borrow_mut(),
                self_id,
                [x, y, z],
            );
            Ok(())
        })?,
    )?;
    let entity_view = Rc::clone(view);
    let entity_commands = Rc::clone(commands);
    globals.set(
        "look_at_entity",
        lua.create_function(move |_, (_ctx, id): (LuaValue, i64)| {
            let Some(id) = target_id(id) else {
                return Ok(());
            };
            let mut view = entity_view.borrow_mut();
            // world_position 会给无 Transform 的实体返回原点，那个兜底不能当取景目标。
            let has_pose = |id| view.entity(id).is_some_and(|row| row.position.is_some());
            if !has_pose(self_id) || !has_pose(id.raw()) {
                return Ok(());
            }
            if let Some(target) = view.world_position(id.raw()) {
                look_at(&entity_commands, &mut view, self_id, target);
            }
            Ok(())
        })?,
    )?;
    let active_view = Rc::clone(view);
    globals.set(
        "active_camera",
        lua.create_function(move |_, _ctx: LuaValue| {
            Ok(active_view
                .borrow()
                .active_camera()
                .map_or(0, |id| id.raw() as i64))
        })?,
    )?;
    let switch_view = Rc::clone(view);
    let switch_commands = Rc::clone(commands);
    globals.set(
        "set_active_camera",
        lua.create_function(move |_, (_ctx, id): (LuaValue, i64)| {
            if let Some(target) = target_id(id) {
                switch_view
                    .borrow_mut()
                    .switch_camera(target, |id, active| {
                        push_set(
                            &switch_commands,
                            id.raw(),
                            Camera::ID,
                            "active",
                            Value::Bool(active),
                        );
                    });
            }
            Ok(())
        })?,
    )?;
    let fov_view = Rc::clone(view);
    globals.set(
        "camera_fov",
        lua.create_function(move |_, (_ctx, id): (LuaValue, i64)| {
            Ok(target_id(id).and_then(|id| fov_view.borrow().camera_fov(id)))
        })?,
    )?;
    let zoom_view = Rc::clone(view);
    let zoom_commands = Rc::clone(commands);
    globals.set(
        "set_camera_fov",
        lua.create_function(move |_, (_ctx, id, degrees): (LuaValue, i64, f32)| {
            let Some(id) = target_id(id).filter(|_| degrees.is_finite()) else {
                return Ok(());
            };
            let mut view = zoom_view.borrow_mut();
            let degrees = degrees.clamp(1.0, 179.0);
            if view.camera_fov(id).is_some_and(|fov| fov != degrees) {
                let value = Value::F64(f64::from(degrees));
                view.stage_field(id.raw(), Camera::ID, "fov_y_deg", &value);
                push_set(&zoom_commands, id.raw(), Camera::ID, "fov_y_deg", value);
            }
            Ok(())
        })?,
    )?;
    Ok(())
}

fn target_id(id: i64) -> Option<EntityId> {
    // `entity_id` 查找失败时返回 0。相机设置须忽略该哨兵，避免误改 ID 为 0 的实体。
    (id > 0).then_some(EntityId::from_raw(id as u64))
}

fn look_at(commands: &Commands, view: &mut ScriptView, id: u64, target: [f32; 3]) {
    let position = view.world_position(id).unwrap_or([0.0; 3]);
    let direction = [
        target[0] - position[0],
        target[1] - position[1],
        target[2] - position[2],
    ];
    let length =
        (direction[0] * direction[0] + direction[1] * direction[1] + direction[2] * direction[2])
            .sqrt();
    if length <= 1e-6 || !length.is_finite() {
        return;
    }
    let pitch = (direction[1] / length).asin().to_degrees();
    let yaw = (-direction[0]).atan2(-direction[2]).to_degrees();
    // XGC 镜头前向为 -Z；YXZ 的俯仰写 X，Z 保持零滚转。
    let rotation = view.local_rotation(id, euler_to_quat([pitch, yaw, 0.0]));
    push_transform(
        commands,
        view,
        id,
        "rotation",
        Value::Quat(rotation.map(f64::from)),
    );
}
