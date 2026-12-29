//! 物理组件保存作者参数。编辑器与建体共用字符串取值和未知值的判据。

use xgc_reflect::{Component, ComponentId, FieldDescriptor, FieldType, Value};

/// 物理体参数。`kind` 与 `shape` 用稳定字符串，避免把后端枚举写进 schema。
#[derive(Clone, Debug, PartialEq)]
pub struct PhysicsBody {
    pub kind: String,
    pub shape: String,
    pub half_extents: [f32; 3],
    pub radius: f32,
    pub half_height: f32,
    pub friction: f32,
    pub restitution: f32,
    pub mass: f32,
    pub gravity_scale: f32,
    pub is_sensor: bool,
}

impl Default for PhysicsBody {
    fn default() -> Self {
        Self {
            kind: "dynamic".to_string(),
            shape: "auto".to_string(),
            half_extents: [0.5; 3],
            radius: 0.5,
            half_height: 0.5,
            friction: 0.5,
            restitution: 0.0,
            mass: 0.0,
            gravity_scale: 1.0,
            is_sensor: false,
        }
    }
}

/// `PhysicsBody.kind` 的解析结果。
///
/// 建体、回写、地面夹持、AABB 分离都必须走这一处判据：此前各处分别用
/// `match kind { "static" ... _ => Dynamic }` 和 `kind == "dynamic"` 两种写法，
/// 拼错的字符串（比如 `"Dynamic"`）会一边建出动态体、另一边不回写，实体静默冻住。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyKind {
    Static,
    Kinematic,
    Dynamic,
}

impl BodyKind {
    pub const OPTIONS: [(Self, &'static str); 3] = [
        (Self::Static, "static"),
        (Self::Dynamic, "dynamic"),
        (Self::Kinematic, "kinematic"),
    ];

    /// 未知字符串一律按 `Dynamic` 处理。
    pub fn parse(kind: &str) -> Self {
        Self::OPTIONS
            .into_iter()
            .find(|&(_, name)| name == kind)
            .map_or(Self::Dynamic, |(k, _)| k)
    }
}

/// 场景中的形状选择。自动盒体与显式盒体的尺寸来源不同。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BodyShape {
    Auto,
    Cuboid,
    Ball,
    Capsule,
    Cylinder,
}

impl BodyShape {
    pub const OPTIONS: [(Self, &'static str); 5] = [
        (Self::Auto, "auto"),
        (Self::Cuboid, "cuboid"),
        (Self::Ball, "ball"),
        (Self::Capsule, "capsule"),
        (Self::Cylinder, "cylinder"),
    ];

    pub fn parse(shape: &str) -> Self {
        Self::OPTIONS
            .into_iter()
            .find(|&(_, name)| name == shape)
            .map_or(Self::Auto, |(s, _)| s)
    }
}

impl PhysicsBody {
    pub fn kind(&self) -> BodyKind {
        BodyKind::parse(&self.kind)
    }

    pub fn is_dynamic(&self) -> bool {
        self.kind() == BodyKind::Dynamic
    }

    pub fn shape(&self) -> BodyShape {
        BodyShape::parse(&self.shape)
    }

    /// 只检查当前形状实际读取的字段。胶囊柱段允许退化为零，球冠仍有体积。
    pub fn validate_dimensions(&self) -> Result<(), &'static str> {
        use BodyShape::*;
        let positive = |v: f32| v.is_finite() && v > 0.;
        match self.shape() {
            Cuboid if !self.half_extents.into_iter().all(positive) => {
                Err("Half extents must be positive")
            }
            Ball | Capsule | Cylinder if !positive(self.radius) => Err("Radius must be positive"),
            Cylinder if !positive(self.half_height) => Err("Half height must be positive"),
            Capsule if !self.half_height.is_finite() || self.half_height < 0. => {
                Err("Capsule half height cannot be negative")
            }
            _ => Ok(()),
        }
    }

    fn string_field(&self, field: &str) -> Option<&str> {
        match field {
            "kind" => Some(&self.kind),
            "shape" => Some(&self.shape),
            _ => None,
        }
    }
}

impl Component for PhysicsBody {
    const ID: ComponentId = ComponentId(0x0401);
    const NAME: &'static str = "physics.body";

    fn default_value() -> Self {
        Self::default()
    }

    fn doc() -> &'static str {
        "物理体参数：类型 / 形状 / 摩擦 / 弹性 / 质量 / 重力缩放 / 传感器"
    }

    fn fields() -> Vec<FieldDescriptor> {
        vec![
            FieldDescriptor::new(
                "kind",
                FieldType::String,
                Value::String("dynamic".to_string()),
            )
            .doc("static / dynamic / kinematic"),
            FieldDescriptor::new(
                "shape",
                FieldType::String,
                Value::String("auto".to_string()),
            )
            .doc("auto / cuboid / ball / capsule / cylinder"),
            FieldDescriptor::new("half_extents", FieldType::Vec3, Value::Vec3([0.5; 3]))
                .unit("m")
                .doc("cuboid 半边长"),
            FieldDescriptor::new("radius", FieldType::F32, Value::F64(0.5))
                .unit("m")
                .doc("ball / capsule / cylinder 半径"),
            FieldDescriptor::new("half_height", FieldType::F32, Value::F64(0.5))
                .unit("m")
                .doc("capsule / cylinder 半高"),
            FieldDescriptor::new("friction", FieldType::F32, Value::F64(0.5)).doc("库仑摩擦"),
            FieldDescriptor::new("restitution", FieldType::F32, Value::F64(0.0)).doc("弹性 0..1"),
            FieldDescriptor::new("mass", FieldType::F32, Value::F64(0.0))
                .unit("kg")
                .doc("质量；0 = 按密度推算"),
            FieldDescriptor::new("gravity_scale", FieldType::F32, Value::F64(1.0)).doc("重力缩放"),
            FieldDescriptor::new("is_sensor", FieldType::Bool, Value::Bool(false))
                .doc("传感器 / 触发器"),
        ]
    }

    fn get_field(&self, field: &str) -> Option<Value> {
        if let Some(text) = self.string_field(field) {
            return Some(Value::String(text.to_owned()));
        }
        match field {
            "half_extents" => Some(Value::Vec3([
                f64::from(self.half_extents[0]),
                f64::from(self.half_extents[1]),
                f64::from(self.half_extents[2]),
            ])),
            "radius" => Some(Value::F64(f64::from(self.radius))),
            "half_height" => Some(Value::F64(f64::from(self.half_height))),
            "friction" => Some(Value::F64(f64::from(self.friction))),
            "restitution" => Some(Value::F64(f64::from(self.restitution))),
            "mass" => Some(Value::F64(f64::from(self.mass))),
            "gravity_scale" => Some(Value::F64(f64::from(self.gravity_scale))),
            "is_sensor" => Some(Value::Bool(self.is_sensor)),
            _ => None,
        }
    }

    fn hash_field_into(&self, field: &str, hash: &mut u64) {
        if let Some(text) = self.string_field(field) {
            Value::hash_string_into(text, hash);
        } else if let Some(value) = self.get_field(field) {
            value.hash_into(hash);
        }
    }

    fn set_field(&mut self, field: &str, value: &Value) -> Result<(), String> {
        match field {
            "kind" => {
                self.kind = value
                    .as_string()
                    .ok_or_else(|| {
                        format!("physics.body.kind 期望 string，得到 {}", value.type_name())
                    })?
                    .to_string();
                Ok(())
            }
            "shape" => {
                self.shape = value
                    .as_string()
                    .ok_or_else(|| {
                        format!("physics.body.shape 期望 string，得到 {}", value.type_name())
                    })?
                    .to_string();
                Ok(())
            }
            "half_extents" => {
                self.half_extents = value.as_vec3().ok_or_else(|| {
                    format!(
                        "physics.body.half_extents 期望 vec3，得到 {}",
                        value.type_name()
                    )
                })?;
                Ok(())
            }
            "radius" => {
                self.radius = value.as_f32().ok_or_else(|| {
                    format!("physics.body.radius 期望 f32，得到 {}", value.type_name())
                })?;
                Ok(())
            }
            "half_height" => {
                self.half_height = value.as_f32().ok_or_else(|| {
                    format!(
                        "physics.body.half_height 期望 f32，得到 {}",
                        value.type_name()
                    )
                })?;
                Ok(())
            }
            "friction" => {
                self.friction = value.as_f32().ok_or_else(|| {
                    format!("physics.body.friction 期望 f32，得到 {}", value.type_name())
                })?;
                Ok(())
            }
            "restitution" => {
                self.restitution = value.as_f32().ok_or_else(|| {
                    format!(
                        "physics.body.restitution 期望 f32，得到 {}",
                        value.type_name()
                    )
                })?;
                Ok(())
            }
            "mass" => {
                self.mass = value.as_f32().ok_or_else(|| {
                    format!("physics.body.mass 期望 f32，得到 {}", value.type_name())
                })?;
                Ok(())
            }
            "gravity_scale" => {
                self.gravity_scale = value.as_f32().ok_or_else(|| {
                    format!(
                        "physics.body.gravity_scale 期望 f32，得到 {}",
                        value.type_name()
                    )
                })?;
                Ok(())
            }
            "is_sensor" => {
                self.is_sensor = value.as_bool().ok_or_else(|| {
                    format!(
                        "physics.body.is_sensor 期望 bool，得到 {}",
                        value.type_name()
                    )
                })?;
                Ok(())
            }
            _ => Err(format!("physics.body 没有字段 {field}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unknown_body_kinds_fall_back_to_dynamic() {
        assert_eq!(BodyKind::parse("static"), BodyKind::Static);
        assert_eq!(BodyKind::parse("kinematic"), BodyKind::Kinematic);
        assert_eq!(BodyKind::parse("dynamic"), BodyKind::Dynamic);
        // 拼错的类型同样要走动态体分支，避免建了刚体却不回写位姿。
        assert_eq!(BodyKind::parse("Dynamic"), BodyKind::Dynamic);
        assert_eq!(BodyKind::parse(""), BodyKind::Dynamic);
    }

    #[test]
    fn physics_body_exposes_the_shared_kind_judgement() {
        let mut body = PhysicsBody::default();
        assert!(body.is_dynamic());
        body.kind = "static".to_string();
        assert!(!body.is_dynamic());
        assert_eq!(body.kind(), BodyKind::Static);
    }
}
