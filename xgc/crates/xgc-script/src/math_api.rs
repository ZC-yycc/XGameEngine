//! Lua 的标量及向量工具共用宿主的向量表形状。

use glam::Vec3;
use mlua::{Lua, Table};

use crate::engine_api::vector_table;

pub(crate) fn register(lua: &Lua) -> mlua::Result<()> {
    let globals = lua.globals();
    globals.set(
        "clamp",
        lua.create_function(|_, (value, lo, hi): (f32, f32, f32)| {
            if lo.is_nan() || hi.is_nan() || lo > hi {
                return Err(mlua::Error::RuntimeError(
                    "clamp 的下界必须小于或等于上界".into(),
                ));
            }
            Ok(value.clamp(lo, hi))
        })?,
    )?;
    globals.set(
        "lerpf",
        lua.create_function(|_, (a, b, t): (f32, f32, f32)| Ok(a + (b - a) * t.clamp(0.0, 1.0)))?,
    )?;
    globals.set(
        "deg_to_rad",
        lua.create_function(|_, degrees: f32| Ok(degrees.to_radians()))?,
    )?;
    globals.set(
        "rad_to_deg",
        lua.create_function(|_, radians: f32| Ok(radians.to_degrees()))?,
    )?;
    register_vectors(lua, &globals)
}

fn register_vectors(lua: &Lua, globals: &Table) -> mlua::Result<()> {
    globals.set(
        "vec2",
        lua.create_function(|lua, (x, y): (f32, f32)| {
            let table = lua.create_table()?;
            table.set("x", x)?;
            table.set("y", y)?;
            Ok(table)
        })?,
    )?;
    globals.set(
        "vec3",
        lua.create_function(|lua, (x, y, z): (f32, f32, f32)| vector_table(lua, [x, y, z]))?,
    )?;
    globals.set(
        "vlength",
        lua.create_function(|_, value: Table| Ok(read_vec3(&value).length()))?,
    )?;
    globals.set(
        "vlength_squared",
        lua.create_function(|_, value: Table| Ok(read_vec3(&value).length_squared()))?,
    )?;
    globals.set(
        "vnormalized",
        lua.create_function(|lua, value: Table| {
            let value = read_vec3(&value);
            let length = value.length();
            let normalized = if length > 1e-6 {
                value / length
            } else {
                Vec3::ZERO
            };
            vector_table(lua, normalized.to_array())
        })?,
    )?;
    globals.set(
        "vadd",
        lua.create_function(|lua, (a, b): (Table, Table)| {
            vector_table(lua, (read_vec3(&a) + read_vec3(&b)).to_array())
        })?,
    )?;
    globals.set(
        "vsub",
        lua.create_function(|lua, (a, b): (Table, Table)| {
            vector_table(lua, (read_vec3(&a) - read_vec3(&b)).to_array())
        })?,
    )?;
    globals.set(
        "vmul",
        lua.create_function(|lua, (value, scale): (Table, f32)| {
            vector_table(lua, (read_vec3(&value) * scale).to_array())
        })?,
    )?;
    globals.set(
        "vdot",
        lua.create_function(|_, (a, b): (Table, Table)| Ok(read_vec3(&a).dot(read_vec3(&b))))?,
    )?;
    globals.set(
        "vcross",
        lua.create_function(|lua, (a, b): (Table, Table)| {
            vector_table(lua, read_vec3(&a).cross(read_vec3(&b)).to_array())
        })?,
    )?;
    globals.set(
        "vdistance_to",
        lua.create_function(|_, (a, b): (Table, Table)| Ok(read_vec3(&a).distance(read_vec3(&b))))?,
    )?;
    globals.set(
        "vlerp",
        lua.create_function(|lua, (a, b, t): (Table, Table, f32)| {
            vector_table(
                lua,
                read_vec3(&a)
                    .lerp(read_vec3(&b), t.clamp(0.0, 1.0))
                    .to_array(),
            )
        })?,
    )?;
    globals.set(
        "vtostring",
        lua.create_function(|_, value: Table| {
            let value = read_vec3(&value);
            Ok(format!("({:.3}, {:.3}, {:.3})", value.x, value.y, value.z))
        })?,
    )
}

fn read_vec3(table: &Table) -> Vec3 {
    // 旧脚本的向量表允许缺分量，投影到 Vec3 时缺值按零处理。
    Vec3::new(
        table.get::<f32>("x").unwrap_or(0.0),
        table.get::<f32>("y").unwrap_or(0.0),
        table.get::<f32>("z").unwrap_or(0.0),
    )
}
