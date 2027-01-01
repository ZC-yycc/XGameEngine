//! 渲染侧内建组件：网格引用 / 最小材质 / 相机。

use xgc_base::EntityId;
use xgc_reflect::{
    AssetKind, Component, ComponentId, FieldDescriptor, FieldType, ReflectValue, Value,
};

/// 内建：可渲染网格引用；模型路径是项目相对路径 / builtin URI。
#[derive(Clone, Debug, PartialEq, Default)]
pub struct MeshRenderer {
    pub model: String,
}

impl Component for MeshRenderer {
    const ID: ComponentId = ComponentId(0x0201);
    const NAME: &'static str = "render.mesh";

    fn default_value() -> Self {
        Self::default()
    }

    fn doc() -> &'static str {
        "网格引用；渲染层按 model 路径解析资产"
    }

    fn fields() -> Vec<FieldDescriptor> {
        vec![
            FieldDescriptor::new("model", FieldType::String, Value::String(String::new()))
                .asset(AssetKind::Model)
                .doc("模型路径 / builtin URI"),
        ]
    }

    fn get_field(&self, field: &str) -> Option<Value> {
        match field {
            "model" => Some(Value::String(self.model.clone())),
            _ => None,
        }
    }

    fn set_field(&mut self, field: &str, value: &Value) -> Result<(), String> {
        match field {
            "model" => {
                self.model = value
                    .as_string()
                    .ok_or_else(|| {
                        format!("render.mesh.model 期望 string，得到 {}", value.type_name())
                    })?
                    .to_string();
                Ok(())
            }
            _ => Err(format!("render.mesh 没有字段 {field}")),
        }
    }
}

/// 内建：形变目标权重；按模型目标顺序覆盖，空列表 = 使用模型默认权重。
///
/// 动画剪辑的 morph 权重通道优先于本组件，本组件优先于模型默认权重；渲染侧
/// 只把非零权重换算到当前位置，权重全零时走静态缓存路径。
#[derive(Clone, Debug, PartialEq, Default, ReflectValue, Component)]
#[component(
    id = 0x0205,
    name = "render.morph",
    doc = "形变目标权重；按目标顺序排列，空表示使用模型默认权重"
)]
pub struct Morph {
    #[field(doc = "每个形变目标一个权重，越界值由渲染侧钳到 0..1")]
    pub weights: Vec<f32>,
}

/// 内建：材质参数 = 共享材质资产引用（可空）+ 逐实体覆盖。
///
/// 只设置粗糙度时，金属度仍应取模型值。只引用 `.mat` 时也要保留模型自带的
/// metallic 和 roughness。因此
/// `metallic_override` / `roughness_override` 显式记录「是否覆盖」，默认 `false`；
/// 基色是乘子，白色即恒等，所以不需要存在位。`asset` 与覆盖互相独立。
///
/// 显式通过反射写 `metallic` / `roughness` 时会顺手置上对应存在位，保持
/// `xgc.set("render.material", "roughness", ...)` 的直观行为；要构造纯资产组件时
/// 先写值，再将对应存在位置为 `false`。
#[derive(Clone, Debug, PartialEq)]
pub struct Material {
    pub base_color: [f32; 4],
    pub metallic: f32,
    pub metallic_override: bool,
    pub roughness: f32,
    pub roughness_override: bool,
    /// `.mat` 材质资产的 `guid://` 引用或项目相对路径；空串 = 不用资产。
    pub asset: String,
}

impl Default for Material {
    fn default() -> Self {
        Self {
            base_color: [1.0; 4],
            metallic: 0.0,
            metallic_override: false,
            roughness: 0.5,
            roughness_override: false,
            asset: String::new(),
        }
    }
}

impl Component for Material {
    const ID: ComponentId = ComponentId(0x0202);
    const NAME: &'static str = "render.material";

    fn default_value() -> Self {
        Self::default()
    }

    fn from_fields(fields: &[(String, Value)]) -> Result<Self, String> {
        let mut value = Self::default();
        let (mut metallic, mut roughness) = (None, None);
        // 按输入顺序校验，快照中的显式开关优先于写入数值时的编辑联动。
        for (name, field) in fields {
            value.set_field(name, field)?;
            match name.as_str() {
                "metallic_override" => metallic = Some(value.metallic_override),
                "roughness_override" => roughness = Some(value.roughness_override),
                _ => {}
            }
        }
        value.metallic_override = metallic.unwrap_or(value.metallic_override);
        value.roughness_override = roughness.unwrap_or(value.roughness_override);
        Ok(value)
    }

    fn doc() -> &'static str {
        "材质：基色 / 金属度 / 粗糙度覆盖 + 可选 .mat 资产引用"
    }

    fn fields() -> Vec<FieldDescriptor> {
        vec![
            FieldDescriptor::new("base_color", FieldType::Vec4, Value::Vec4([1.0; 4]))
                .doc("线性基色 RGBA 乘子"),
            FieldDescriptor::new("metallic", FieldType::F32, Value::F64(0.0))
                .range(0.0, 1.0)
                .step(0.01)
                .doc("金属度覆盖值 0..1；写字段会同时置 metallic_override"),
            FieldDescriptor::new("metallic_override", FieldType::Bool, Value::Bool(false))
                .doc("是否用 metallic 覆盖模型 / 资产金属度"),
            FieldDescriptor::new("roughness", FieldType::F32, Value::F64(0.5))
                .range(0.0, 1.0)
                .step(0.01)
                .doc("粗糙度覆盖值 0..1；写字段会同时置 roughness_override"),
            FieldDescriptor::new("roughness_override", FieldType::Bool, Value::Bool(false))
                .doc("是否用 roughness 覆盖模型 / 资产粗糙度"),
            FieldDescriptor::new("asset", FieldType::String, Value::String(String::new()))
                .asset(AssetKind::Material)
                .doc("材质资产引用（guid:// 或项目相对路径；空 = 不用）"),
        ]
    }

    fn get_field(&self, field: &str) -> Option<Value> {
        match field {
            "base_color" => Some(Value::Vec4([
                f64::from(self.base_color[0]),
                f64::from(self.base_color[1]),
                f64::from(self.base_color[2]),
                f64::from(self.base_color[3]),
            ])),
            "metallic" => Some(Value::F64(f64::from(self.metallic))),
            "metallic_override" => Some(Value::Bool(self.metallic_override)),
            "roughness" => Some(Value::F64(f64::from(self.roughness))),
            "roughness_override" => Some(Value::Bool(self.roughness_override)),
            "asset" => Some(Value::String(self.asset.clone())),
            _ => None,
        }
    }

    fn set_field(&mut self, field: &str, value: &Value) -> Result<(), String> {
        match field {
            "base_color" => {
                self.base_color = value.as_vec4().ok_or_else(|| {
                    format!(
                        "render.material.base_color 期望 vec4，得到 {}",
                        value.type_name()
                    )
                })?;
                Ok(())
            }
            "metallic" => {
                self.metallic = value.as_f32().ok_or_else(|| {
                    format!(
                        "render.material.metallic 期望 f32，得到 {}",
                        value.type_name()
                    )
                })?;
                self.metallic_override = true;
                Ok(())
            }
            "metallic_override" => {
                self.metallic_override = value.as_bool().ok_or_else(|| {
                    format!(
                        "render.material.metallic_override 期望 bool，得到 {}",
                        value.type_name()
                    )
                })?;
                Ok(())
            }
            "roughness" => {
                self.roughness = value.as_f32().ok_or_else(|| {
                    format!(
                        "render.material.roughness 期望 f32，得到 {}",
                        value.type_name()
                    )
                })?;
                self.roughness_override = true;
                Ok(())
            }
            "roughness_override" => {
                self.roughness_override = value.as_bool().ok_or_else(|| {
                    format!(
                        "render.material.roughness_override 期望 bool，得到 {}",
                        value.type_name()
                    )
                })?;
                Ok(())
            }
            "asset" => {
                self.asset = value
                    .as_string()
                    .ok_or_else(|| {
                        format!(
                            "render.material.asset 期望 string，得到 {}",
                            value.type_name()
                        )
                    })?
                    .to_string();
                Ok(())
            }
            _ => Err(format!("render.material 没有字段 {field}")),
        }
    }
}

/// 内建：相机参数；active 决定渲染图选哪台相机。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera {
    pub fov_y_deg: f32,
    pub near: f32,
    pub far: f32,
    pub active: bool,
}

impl Camera {
    /// 渲染和脚本共用候选条件与优先级：有世界姿态的活动相机，持久 ID 最小者胜出。
    pub fn prefers_active(
        &self,
        entity: EntityId,
        has_global_transform: bool,
        selected: Option<EntityId>,
    ) -> bool {
        self.active && has_global_transform && selected.is_none_or(|existing| entity < existing)
    }
}

impl crate::World {
    pub fn active_camera(&self) -> Option<(EntityId, Camera, crate::GlobalTransform)> {
        let mut selected = None;
        self.for_each2::<Camera, crate::GlobalTransform>(|key, camera, pose| {
            let Some(id) = self.entity(key) else {
                return;
            };
            if camera.prefers_active(id, true, selected.map(|(current, _, _)| current)) {
                selected = Some((id, *camera, *pose));
            }
        });
        selected
    }
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            fov_y_deg: 60.0,
            near: 0.1,
            far: 1000.0,
            active: true,
        }
    }
}

impl Component for Camera {
    const ID: ComponentId = ComponentId(0x0203);
    const NAME: &'static str = "render.camera";

    fn default_value() -> Self {
        Self::default()
    }

    fn doc() -> &'static str {
        "透视相机参数；同一时刻只认第一台 active 相机"
    }

    fn fields() -> Vec<FieldDescriptor> {
        vec![
            FieldDescriptor::new("fov_y_deg", FieldType::F32, Value::F64(60.0))
                .unit("deg")
                .doc("垂直视场角"),
            FieldDescriptor::new("near", FieldType::F32, Value::F64(0.1))
                .unit("m")
                .doc("近裁剪面"),
            FieldDescriptor::new("far", FieldType::F32, Value::F64(1000.0))
                .unit("m")
                .doc("远裁剪面"),
            FieldDescriptor::new("active", FieldType::Bool, Value::Bool(true))
                .doc("是否作为主相机"),
        ]
    }

    fn get_field(&self, field: &str) -> Option<Value> {
        match field {
            "fov_y_deg" => Some(Value::F64(f64::from(self.fov_y_deg))),
            "near" => Some(Value::F64(f64::from(self.near))),
            "far" => Some(Value::F64(f64::from(self.far))),
            "active" => Some(Value::Bool(self.active)),
            _ => None,
        }
    }

    fn set_field(&mut self, field: &str, value: &Value) -> Result<(), String> {
        match field {
            "fov_y_deg" => {
                self.fov_y_deg = value.as_f32().ok_or_else(|| {
                    format!(
                        "render.camera.fov_y_deg 期望 f32，得到 {}",
                        value.type_name()
                    )
                })?;
                Ok(())
            }
            "near" => {
                self.near = value.as_f32().ok_or_else(|| {
                    format!("render.camera.near 期望 f32，得到 {}", value.type_name())
                })?;
                Ok(())
            }
            "far" => {
                self.far = value.as_f32().ok_or_else(|| {
                    format!("render.camera.far 期望 f32，得到 {}", value.type_name())
                })?;
                Ok(())
            }
            "active" => {
                self.active = value.as_bool().ok_or_else(|| {
                    format!("render.camera.active 期望 bool，得到 {}", value.type_name())
                })?;
                Ok(())
            }
            _ => Err(format!("render.camera 没有字段 {field}")),
        }
    }
}
