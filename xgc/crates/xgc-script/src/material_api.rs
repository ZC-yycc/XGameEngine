//! 旧脚本材质 API：共享 `.mat` 资产引用与逐实体覆盖互相独立。
//!
//! 旧端 `Entity.material_asset` 与 `Entity.material: Option<MaterialOverride>` 是两个
//! 互不影响的存储口：`set_material_asset` 只改资产、`set_material` / `clear_material`
//! 只改覆盖。XGC 的 `render.material` 把两者放进同一个组件，所以写命令前必须读
//! `ScriptView` 的镜像并叠加同帧未结算命令，才能决定是 `AddComponent`、`SetField`
//! 还是清空后 `RemoveComponent`；否则同帧连写会生成重复增删让整批计划失效。

use std::rc::Rc;

use mlua::{Lua, Value as LuaValue};
use xgc_base::EntityId;
use xgc_world::{Command, Component, ComponentData, Material, Value as FieldValue};

use crate::engine_api::{push_set, Commands, View};

fn raw_id(id: i64) -> Option<u64> {
    // 旧端 id_of 允许 0 号实体；负数是缺失哨兵。
    (id >= 0).then_some(id as u64)
}

#[derive(Clone, Debug, PartialEq)]
struct MaterialState {
    base_color: [f32; 4],
    metallic: f32,
    metallic_override: bool,
    roughness: f32,
    roughness_override: bool,
    asset: String,
}

impl Default for MaterialState {
    fn default() -> Self {
        let material = Material::default();
        Self {
            base_color: material.base_color,
            metallic: material.metallic,
            metallic_override: material.metallic_override,
            roughness: material.roughness,
            roughness_override: material.roughness_override,
            asset: material.asset,
        }
    }
}

impl MaterialState {
    fn from_view(row: &crate::view::EntityView) -> Self {
        Self {
            base_color: row.material_base_color,
            metallic: row.material_metallic,
            metallic_override: row.material_metallic_override,
            roughness: row.material_roughness,
            roughness_override: row.material_roughness_override,
            asset: row.material_asset.clone(),
        }
    }

    /// 与 `Material::get_field` 的类型分发保持一致；`metallic` / `roughness`
    /// 一旦被显式写入就置上对应存在位，维持反射写的直观语义。
    fn apply_field(&mut self, field: &str, value: &FieldValue) {
        match field {
            "base_color" => {
                if let Some(color) = value.as_vec4() {
                    self.base_color = color;
                }
            }
            "metallic" => {
                if let Some(metallic) = value.as_f32() {
                    self.metallic = metallic;
                    self.metallic_override = true;
                }
            }
            "metallic_override" => {
                if let Some(flag) = value.as_bool() {
                    self.metallic_override = flag;
                }
            }
            "roughness" => {
                if let Some(roughness) = value.as_f32() {
                    self.roughness = roughness;
                    self.roughness_override = true;
                }
            }
            "roughness_override" => {
                if let Some(flag) = value.as_bool() {
                    self.roughness_override = flag;
                }
            }
            "asset" => {
                if let Some(asset) = value.as_string() {
                    self.asset = asset.to_owned();
                }
            }
            _ => {}
        }
    }

    fn material(&self) -> Material {
        Material {
            base_color: self.base_color,
            metallic: self.metallic,
            metallic_override: self.metallic_override,
            roughness: self.roughness,
            roughness_override: self.roughness_override,
            asset: self.asset.clone(),
        }
    }

    fn is_inert(&self) -> bool {
        self.base_color == [1.0; 4]
            && !self.metallic_override
            && !self.roughness_override
            && self.asset.is_empty()
    }
}

/// 读「视图刷新值 + 同帧命令队列」的合成材质状态。
///
/// `xgc.add` / `xgc.remove`（通用反射命令）不会改 `EntityView` 的材质镜像，所以这里
/// 按队列顺序推演一遍，保证同一帧里 `xgc.add` 后立刻 `set_material_asset`、或者多次
/// 调材质 setter 都能看到最新状态且只发出计划器接受的命令。
fn current_material(view: &View, commands: &Commands, id: u64) -> Option<MaterialState> {
    let mut state = {
        let view = view.borrow();
        let row = view.entity(id)?;
        row.has_material.then(|| MaterialState::from_view(row))
    };
    let entity = EntityId::from_raw(id);
    for command in commands.borrow().iter() {
        match command {
            Command::AddComponent {
                entity: target,
                component,
            } if *target == entity => {
                if component.component == Material::ID {
                    let mut added = MaterialState::default();
                    for (field, value) in &component.fields {
                        added.apply_field(field, value);
                    }
                    state = Some(added);
                }
            }
            Command::RemoveComponent {
                entity: target,
                component,
            } if *target == entity && component == &Material::ID => {
                state = None;
            }
            Command::SetField {
                entity: target,
                component,
                field,
                value,
            } if *target == entity && *component == Material::ID => {
                if let Some(current) = &mut state {
                    current.apply_field(field, value);
                }
            }
            _ => {}
        }
    }
    state
}

fn sync_view(view: &View, id: u64, state: Option<&MaterialState>) {
    let mut view = view.borrow_mut();
    let Some(row) = view.entity_mut(id) else {
        return;
    };
    match state {
        Some(state) => {
            row.has_material = true;
            row.material_base_color = state.base_color;
            row.material_metallic = state.metallic;
            row.material_metallic_override = state.metallic_override;
            row.material_roughness = state.roughness;
            row.material_roughness_override = state.roughness_override;
            row.material_asset.clone_from(&state.asset);
        }
        None => {
            let defaults = MaterialState::default();
            row.has_material = false;
            row.material_base_color = defaults.base_color;
            row.material_metallic = defaults.metallic;
            row.material_metallic_override = defaults.metallic_override;
            row.material_roughness = defaults.roughness;
            row.material_roughness_override = defaults.roughness_override;
            row.material_asset.clear();
        }
    }
}

fn push_add(commands: &Commands, id: u64, state: &MaterialState) {
    let component = ComponentData::from_component(&state.material());
    commands.borrow_mut().push(Command::AddComponent {
        entity: EntityId::from_raw(id),
        component,
    });
}

fn push_remove(commands: &Commands, id: u64) {
    commands.borrow_mut().push(Command::RemoveComponent {
        entity: EntityId::from_raw(id),
        component: Material::ID,
    });
}

fn push_field(commands: &Commands, id: u64, field: &str, value: FieldValue) {
    push_set(commands, id, Material::ID, field, value);
}

fn finite(value: f64, fallback: f64) -> f32 {
    if value.is_finite() {
        value as f32
    } else {
        fallback as f32
    }
}

fn finite_clamped(value: f64, fallback: f64) -> f32 {
    if value.is_finite() {
        value.clamp(0.0, 1.0) as f32
    } else {
        fallback as f32
    }
}

pub(crate) fn register(
    lua: &Lua,
    commands: &Commands,
    view: &View,
    _self_id: u64,
) -> Result<(), String> {
    let globals = lua.globals();

    let asset_view = Rc::clone(view);
    let asset_commands = Rc::clone(commands);
    globals
        .set(
            "material_asset",
            lua.create_function(move |_, (_ctx, id): (LuaValue, i64)| {
                let asset = raw_id(id)
                    .and_then(|id| current_material(&asset_view, &asset_commands, id))
                    .map(|state| state.asset)
                    .unwrap_or_default();
                Ok(asset)
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_asset_view = Rc::clone(view);
    let set_asset_commands = Rc::clone(commands);
    globals
        .set(
            "set_material_asset",
            lua.create_function(move |_, (_ctx, id, path): (LuaValue, i64, String)| {
                let Some(id) = raw_id(id) else {
                    return Ok(());
                };
                if !set_asset_view.borrow().entity(id).is_some() {
                    return Ok(());
                }
                let mut state = current_material(&set_asset_view, &set_asset_commands, id);
                if path.is_empty() {
                    let Some(current) = state.as_ref() else {
                        return Ok(());
                    };
                    let mut cleared = current.clone();
                    cleared.asset.clear();
                    if cleared.is_inert() {
                        // 旧端清空资产且没有覆盖时「材质组件」整体消失；显式
                        // remove 也保证 `xgc.add` 后同帧清空不会留下空组件。
                        push_remove(&set_asset_commands, id);
                        sync_view(&set_asset_view, id, None);
                    } else if !current.asset.is_empty() {
                        push_field(
                            &set_asset_commands,
                            id,
                            "asset",
                            FieldValue::String(String::new()),
                        );
                        sync_view(&set_asset_view, id, Some(&cleared));
                    }
                    return Ok(());
                }
                match state.as_mut() {
                    Some(current) => {
                        if current.asset == path {
                            return Ok(());
                        }
                        current.asset.clone_from(&path);
                        push_field(&set_asset_commands, id, "asset", FieldValue::String(path));
                        sync_view(&set_asset_view, id, Some(current));
                    }
                    None => {
                        let added = MaterialState {
                            asset: path,
                            ..MaterialState::default()
                        };
                        push_add(&set_asset_commands, id, &added);
                        sync_view(&set_asset_view, id, Some(&added));
                    }
                }
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let set_view = Rc::clone(view);
    let set_commands = Rc::clone(commands);
    globals
        .set(
            "set_material",
            lua.create_function(
                move |_,
                      (_ctx, id, r, g, b, a, metallic, roughness): (
                    LuaValue,
                    i64,
                    f64,
                    f64,
                    f64,
                    f64,
                    f64,
                    f64,
                )| {
                    let Some(id) = raw_id(id) else {
                        return Ok(());
                    };
                    if !set_view.borrow().entity(id).is_some() {
                        return Ok(());
                    }
                    let base_color = [
                        finite(r, 1.0),
                        finite(g, 1.0),
                        finite(b, 1.0),
                        finite(a, 1.0),
                    ];
                    let metallic = finite_clamped(metallic, 0.0);
                    let roughness = finite_clamped(roughness, 0.5);
                    let state = current_material(&set_view, &set_commands, id);
                    let mut next = state.clone().unwrap_or_default();
                    next.base_color = base_color;
                    next.metallic = metallic;
                    next.metallic_override = true;
                    next.roughness = roughness;
                    next.roughness_override = true;
                    if state.is_none() {
                        push_add(&set_commands, id, &next);
                    } else {
                        push_field(
                            &set_commands,
                            id,
                            "base_color",
                            FieldValue::Vec4(base_color.map(f64::from)),
                        );
                        push_field(
                            &set_commands,
                            id,
                            "metallic",
                            FieldValue::F64(f64::from(metallic)),
                        );
                        push_field(
                            &set_commands,
                            id,
                            "metallic_override",
                            FieldValue::Bool(true),
                        );
                        push_field(
                            &set_commands,
                            id,
                            "roughness",
                            FieldValue::F64(f64::from(roughness)),
                        );
                        push_field(
                            &set_commands,
                            id,
                            "roughness_override",
                            FieldValue::Bool(true),
                        );
                    }
                    sync_view(&set_view, id, Some(&next));
                    Ok(())
                },
            )
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    let clear_view = Rc::clone(view);
    let clear_commands = Rc::clone(commands);
    globals
        .set(
            "clear_material",
            lua.create_function(move |_, (_ctx, id): (LuaValue, i64)| {
                let Some(id) = raw_id(id) else {
                    return Ok(());
                };
                if !clear_view.borrow().entity(id).is_some() {
                    return Ok(());
                }
                let Some(current) = current_material(&clear_view, &clear_commands, id) else {
                    return Ok(());
                };
                if current.is_inert() {
                    // 只剩一个空的默认组件时，旧端 `clear_material` 会把它一并去掉。
                    push_remove(&clear_commands, id);
                    sync_view(&clear_view, id, None);
                    return Ok(());
                }
                if current.asset.is_empty() {
                    push_remove(&clear_commands, id);
                    sync_view(&clear_view, id, None);
                    return Ok(());
                }
                let defaults = MaterialState::default();
                let next = MaterialState {
                    asset: current.asset.clone(),
                    ..defaults
                };
                push_field(
                    &clear_commands,
                    id,
                    "base_color",
                    FieldValue::Vec4([1.0, 1.0, 1.0, 1.0]),
                );
                push_field(&clear_commands, id, "metallic", FieldValue::F64(0.0));
                push_field(
                    &clear_commands,
                    id,
                    "metallic_override",
                    FieldValue::Bool(false),
                );
                push_field(&clear_commands, id, "roughness", FieldValue::F64(0.5));
                push_field(
                    &clear_commands,
                    id,
                    "roughness_override",
                    FieldValue::Bool(false),
                );
                sync_view(&clear_view, id, Some(&next));
                Ok(())
            })
            .map_err(|err| err.to_string())?,
        )
        .map_err(|err| err.to_string())?;

    Ok(())
}
