//! 粒子发射器组件：最小发射参数。

use xgc_reflect::{Component, ComponentId, FieldDescriptor, FieldType, Value};

#[derive(Clone, Debug, PartialEq)]
pub struct ParticleEmitter {
    pub emitting: bool,
    pub rate: f32,
    pub max_particles: u32,
    pub lifetime: [f32; 2],
    pub speed: [f32; 2],
    pub gravity: [f32; 3],
    pub start_color: [f32; 4],
    pub seed: u64,
    /// 完整配置的 RON 快照。标量字段仅覆盖常用参数，详见 `ParticleConfig`。
    pub config: String,
}

impl Default for ParticleEmitter {
    fn default() -> Self {
        Self {
            emitting: true,
            rate: 60.0,
            max_particles: 512,
            lifetime: [0.6, 1.2],
            speed: [1.0, 2.2],
            gravity: [0.0, -1.2, 0.0],
            start_color: [1.0, 0.55, 0.12, 0.9],
            seed: 0,
            config: String::new(),
        }
    }
}

impl Component for ParticleEmitter {
    const ID: ComponentId = ComponentId(0x0701);
    const NAME: &'static str = "particle.emitter";

    fn default_value() -> Self {
        Self::default()
    }

    fn doc() -> &'static str {
        "粒子发射器：发射率 / 上限 / 寿命 / 速度 / 重力 / 颜色 / 种子"
    }

    fn fields() -> Vec<FieldDescriptor> {
        vec![
            FieldDescriptor::new("emitting", FieldType::Bool, Value::Bool(true)),
            FieldDescriptor::new("rate", FieldType::F32, Value::F64(60.0)),
            FieldDescriptor::new("max_particles", FieldType::U32, Value::I64(512)),
            FieldDescriptor::new("lifetime", FieldType::Vec2, Value::Vec2([0.6, 1.2])),
            FieldDescriptor::new("speed", FieldType::Vec2, Value::Vec2([1.0, 2.2])),
            FieldDescriptor::new("gravity", FieldType::Vec3, Value::Vec3([0.0, -1.2, 0.0])),
            FieldDescriptor::new(
                "start_color",
                FieldType::Vec4,
                Value::Vec4([1.0, 0.55, 0.12, 0.9]),
            ),
            FieldDescriptor::new("seed", FieldType::I64, Value::I64(0)),
            FieldDescriptor::new("config", FieldType::String, Value::String(String::new()))
                .doc("完整粒子配置的 RON 快照"),
        ]
    }

    fn get_field(&self, field: &str) -> Option<Value> {
        match field {
            "emitting" => Some(Value::Bool(self.emitting)),
            "rate" => Some(Value::F64(f64::from(self.rate))),
            "max_particles" => Some(Value::I64(i64::from(self.max_particles))),
            "lifetime" => Some(Value::Vec2(vec2_f64(self.lifetime))),
            "speed" => Some(Value::Vec2(vec2_f64(self.speed))),
            "gravity" => Some(Value::Vec3(vec3_f64(self.gravity))),
            "start_color" => Some(Value::Vec4(vec4_f64(self.start_color))),
            "seed" => Some(Value::I64(self.seed as i64)),
            "config" => Some(Value::String(self.config.clone())),
            _ => None,
        }
    }

    fn set_field(&mut self, field: &str, value: &Value) -> Result<(), String> {
        match field {
            "emitting" => {
                self.emitting = value.as_bool().ok_or_else(|| mismatch(field, value))?;
            }
            "rate" => {
                self.rate = value.as_f32().ok_or_else(|| mismatch(field, value))?;
            }
            "max_particles" => {
                let raw = match value {
                    Value::I64(value) => *value,
                    _ => return Err(mismatch(field, value)),
                };
                self.max_particles = u32::try_from(raw)
                    .map_err(|_| format!("particle.emitter.max_particles 超出 u32：{raw}"))?;
            }
            "lifetime" => self.lifetime = vec2(value, field)?,
            "speed" => self.speed = vec2(value, field)?,
            "gravity" => {
                let values = value.as_vec3().ok_or_else(|| mismatch(field, value))?;
                self.gravity = values;
            }
            "start_color" => {
                let values = value.as_vec4().ok_or_else(|| mismatch(field, value))?;
                self.start_color = values;
            }
            "seed" => {
                let raw = match value {
                    Value::I64(value) => *value,
                    _ => return Err(mismatch(field, value)),
                };
                self.seed = u64::try_from(raw)
                    .map_err(|_| format!("particle.emitter.seed 不能为负：{raw}"))?;
            }
            "config" => {
                self.config = match value {
                    Value::String(value) => value.clone(),
                    _ => return Err(mismatch(field, value)),
                };
            }
            _ => return Err(format!("particle.emitter 没有字段 {field}")),
        }
        Ok(())
    }
}

fn mismatch(field: &str, value: &Value) -> String {
    format!(
        "particle.emitter.{field} 类型不匹配，得到 {}",
        value.type_name()
    )
}

fn vec2(value: &Value, field: &str) -> Result<[f32; 2], String> {
    let values = value.as_vec2().ok_or_else(|| mismatch(field, value))?;
    Ok(values)
}

fn vec2_f64(value: [f32; 2]) -> [f64; 2] {
    [f64::from(value[0]), f64::from(value[1])]
}

fn vec3_f64(value: [f32; 3]) -> [f64; 3] {
    [
        f64::from(value[0]),
        f64::from(value[1]),
        f64::from(value[2]),
    ]
}

fn vec4_f64(value: [f32; 4]) -> [f64; 4] {
    [
        f64::from(value[0]),
        f64::from(value[1]),
        f64::from(value[2]),
        f64::from(value[3]),
    ]
}

// ---------------------------------------------------------------------------
// 模拟和渲染共用的完整粒子配置
// ---------------------------------------------------------------------------

/// 粒子混合方式。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum ParticleBlend {
    /// 直通 alpha（`src*a + dst*(1-a)`）：烟、尘。
    #[default]
    Alpha,
    /// 加色（`src*a + dst`）：火焰、火花。
    Additive,
}

/// 发射体积只决定出生位置，方向由 `direction` 和 `spread` 控制。
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum EmissionShape {
    /// 实体原点一个点。
    #[default]
    Point,
    /// 球内均匀分布。
    Sphere { radius: f32 },
    /// 盒内均匀分布（半边长）。
    Box { half_extents: [f32; 3] },
}

/// `particle.emitter.config` 存放完整配置的 RON 文本。尺寸、颜色插值、
/// 发射形状和混合方式由模拟与渲染共用。常用标量保留独立组件字段，
/// 让编辑器、Agent 和脚本可以直接修改，无需解析整份配置。
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ParticleConfig {
    pub emitting: bool,
    pub rate: f32,
    pub max_particles: u32,
    pub duration: f32,
    pub looping: bool,
    pub lifetime: [f32; 2],
    pub speed: [f32; 2],
    pub direction: [f32; 3],
    pub spread: f32,
    pub shape: EmissionShape,
    pub gravity: [f32; 3],
    pub drag: f32,
    pub start_size: f32,
    pub end_size: f32,
    pub start_color: [f32; 4],
    pub end_color: [f32; 4],
    pub keys: Vec<ParticleKey>,
    pub blend: ParticleBlend,
    pub seed: u64,
}

impl Default for ParticleConfig {
    fn default() -> Self {
        Self {
            emitting: true,
            rate: 60.0,
            max_particles: 512,
            duration: 0.0,
            looping: true,
            lifetime: [0.6, 1.2],
            speed: [1.0, 2.2],
            direction: [0.0, 1.0, 0.0],
            spread: 18.0,
            shape: EmissionShape::Sphere { radius: 0.15 },
            gravity: [0.0, -1.2, 0.0],
            drag: 0.6,
            start_size: 0.16,
            end_size: 0.03,
            start_color: [1.0, 0.55, 0.12, 0.9],
            end_color: [0.35, 0.05, 0.0, 0.0],
            keys: Vec::new(),
            blend: ParticleBlend::Additive,
            seed: 0,
        }
    }
}

/// 归一化寿命内的拐点。首尾由已有起止参数提供，避免两份值相互覆盖。
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ParticleKey {
    pub age: f32,
    pub size: f32,
    pub color: [f32; 4],
}

impl ParticleConfig {
    /// 局部线性插值。无中间关键帧时保留原有运算顺序，编辑器和游戏共用。
    pub fn appearance_at(&self, age: f32) -> ParticleKey {
        let age = sane(age, 0., 1., 0.);
        let left = self.keys.partition_point(|k| k.age < age);
        let a = left.checked_sub(1).map_or(
            ParticleKey {
                age: 0.,
                size: self.start_size,
                color: self.start_color,
            },
            |i| self.keys[i],
        );
        let b = self.keys.get(left).copied().unwrap_or(ParticleKey {
            age: 1.,
            size: self.end_size,
            color: self.end_color,
        });
        if age == b.age {
            return b;
        }
        let t = (age - a.age) / (b.age - a.age);
        let lerp = |a: f32, b: f32| a + (b - a) * t;
        ParticleKey {
            age,
            size: lerp(a.size, b.size).max(0.),
            color: std::array::from_fn(|i| lerp(a.color[i], b.color[i])),
        }
    }
}

/// 限制同时存活的粒子数，避免手写配置造成无界增长。
pub const MAX_PARTICLES_LIMIT: u32 = 200_000;

impl ParticleConfig {
    /// 空配置使用组件默认值。编辑器需要显示解析错误，模拟仍按默认值补全扩展参数。
    fn parse(text: &str) -> Result<Self, String> {
        if text.trim().is_empty() {
            Ok(Self::default())
        } else {
            ron::from_str(text).map_err(|err| err.to_string())
        }
    }

    /// 运行时允许忽略未知字段。可视化编辑会重新序列化整份配置，必须先避免丢字段或静默修正其他值。
    pub fn parse_for_edit(text: &str) -> Result<Self, String> {
        use ron::Value;
        fn check_keys(source: &Value, known: &Value) -> Result<(), String> {
            if let (Value::Map(input), Value::Map(fields)) = (source, known) {
                for (key, value) in input.iter() {
                    let Some((_, field)) = fields.iter().find(|(k, _)| *k == key) else {
                        return Err(format!("无法保留字段 {key:?}，请在原文中修正"));
                    };
                    check_keys(value, field)?;
                }
            }
            Ok(())
        }
        let config = Self::parse(text)?;
        if config != config.clone().sanitized() {
            return Err("参数超出模拟范围，请检查数值、区间和方向".into());
        }
        if !text.trim().is_empty() {
            let saved = ParticleEmitter::config_ron(&config);
            if saved != text {
                let read = |s: &str| ron::from_str::<Value>(s).map_err(|err| err.to_string());
                check_keys(&read(text)?, &read(&saved)?)?;
            }
        }
        Ok(config)
    }

    /// 在加载和运行边界清洗输入，防止非有限值进入模拟与 GPU。
    pub fn sanitized(mut self) -> Self {
        self.rate = sane(self.rate, 0.0, 1.0e5, 0.0);
        self.max_particles = self.max_particles.min(MAX_PARTICLES_LIMIT);
        self.duration = sane(self.duration, 0.0, 1.0e5, 0.0);
        self.lifetime = sane_range(self.lifetime, 0.001, 1.0e4, [0.6, 1.2]);
        self.speed = sane_range(self.speed, 0.0, 1.0e4, [1.0, 2.2]);
        self.direction = [
            sane(self.direction[0], -1.0e4, 1.0e4, 0.0),
            sane(self.direction[1], -1.0e4, 1.0e4, 0.0),
            sane(self.direction[2], -1.0e4, 1.0e4, 0.0),
        ];
        if self.direction == [0.0; 3] {
            self.direction = [0.0, 1.0, 0.0];
        }
        self.spread = sane(self.spread, 0.0, 180.0, 18.0);
        self.shape = match self.shape {
            EmissionShape::Point => EmissionShape::Point,
            EmissionShape::Sphere { radius } => EmissionShape::Sphere {
                radius: sane(radius, 0.0, 1.0e4, 0.0),
            },
            EmissionShape::Box { half_extents } => EmissionShape::Box {
                half_extents: [
                    sane(half_extents[0], 0.0, 1.0e4, 0.0),
                    sane(half_extents[1], 0.0, 1.0e4, 0.0),
                    sane(half_extents[2], 0.0, 1.0e4, 0.0),
                ],
            },
        };
        self.gravity = [
            sane(self.gravity[0], -1.0e4, 1.0e4, 0.0),
            sane(self.gravity[1], -1.0e4, 1.0e4, 0.0),
            sane(self.gravity[2], -1.0e4, 1.0e4, 0.0),
        ];
        self.drag = sane(self.drag, 0.0, 1.0e3, 0.6);
        self.start_size = sane(self.start_size, 0.0, 1.0e4, 0.16);
        self.end_size = sane(self.end_size, 0.0, 1.0e4, 0.03);
        self.start_color = sane_color(self.start_color, [1.0, 0.55, 0.12, 0.9]);
        self.end_color = sane_color(self.end_color, [0.35, 0.05, 0.0, 0.0]);
        // 编辑器拒绝会被清洗的配置。运行时只使用有限且严格递增的内部节点。
        self.keys.retain(|k| k.age > 0. && k.age < 1.);
        self.keys.sort_by(|a, b| a.age.total_cmp(&b.age));
        self.keys.dedup_by(|a, b| a.age == b.age);
        for k in &mut self.keys {
            k.size = sane(k.size, 0., 1e4, self.start_size);
            k.color = sane_color(k.color, self.start_color);
        }
        self
    }

    /// 单位化的发射方向，零向量回退到 +Y。
    pub fn direction_vec(&self) -> [f32; 3] {
        let [x, y, z] = self.direction;
        let len = (x * x + y * y + z * z).sqrt();
        if !len.is_finite() || len < 1e-6 {
            [0.0, 1.0, 0.0]
        } else {
            [x / len, y / len, z / len]
        }
    }
}

fn sane(value: f32, lo: f32, hi: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value.clamp(lo, hi)
    } else {
        fallback
    }
}

fn sane_range(range: [f32; 2], lo: f32, hi: f32, fallback: [f32; 2]) -> [f32; 2] {
    let min = sane(range[0], lo, hi, fallback[0]);
    let max = sane(range[1], lo, hi, fallback[1]);
    if min <= max {
        [min, max]
    } else {
        [max, min]
    }
}

fn sane_color(color: [f32; 4], fallback: [f32; 4]) -> [f32; 4] {
    [
        sane(color[0], 0.0, 64.0, fallback[0]),
        sane(color[1], 0.0, 64.0, fallback[1]),
        sane(color[2], 0.0, 64.0, fallback[2]),
        sane(color[3], 0.0, 1.0, fallback[3]),
    ]
}

/// 一帧里一个 billboard 四边形（模拟输出 → 渲染输入）。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ParticleQuad {
    /// 供观察机位按发射器过滤，不写入组件或存档。
    pub emitter: xgc_base::EntityId,
    /// 世界空间中心。
    pub position: [f32; 3],
    /// 正方形半边长（世界单位）。
    pub size: f32,
    /// 线性空间 RGBA（RGB 可以 > 1，加色火焰靠它过曝）。
    pub color: [f32; 4],
    pub blend: ParticleBlend,
}

impl ParticleEmitter {
    /// 完整配置：`config` 有 RON 快照就用它，否则从组件上的标量字段拼一份。
    pub fn resolved(&self) -> ParticleConfig {
        // 脚本和编辑器可以直接改常用字段，配置只补足未单独登记的参数。
        ParticleConfig {
            emitting: self.emitting,
            rate: self.rate,
            max_particles: self.max_particles,
            lifetime: self.lifetime,
            speed: self.speed,
            gravity: self.gravity,
            start_color: self.start_color,
            seed: self.seed,
            ..ParticleConfig::parse(&self.config).unwrap_or_default()
        }
        .sanitized()
    }

    /// 编辑器保存完整配置时使用的 RON 文本。
    pub fn config_ron(config: &ParticleConfig) -> String {
        ron::ser::to_string(&config.clone().sanitized()).expect("ParticleConfig 必须可序列化")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolved_sanitizes_untrusted_config() {
        let raw = ParticleConfig {
            rate: f32::NAN,
            max_particles: u32::MAX,
            lifetime: [5.0, -2.0],
            direction: [f32::INFINITY, 0.0, 0.0],
            shape: EmissionShape::Box {
                half_extents: [f32::NAN, -1.0, 20_000.0],
            },
            start_color: [f32::NAN, -1.0, 100.0, 2.0],
            ..ParticleConfig::default()
        };
        let emitter = ParticleEmitter {
            rate: raw.rate,
            max_particles: raw.max_particles,
            lifetime: raw.lifetime,
            start_color: raw.start_color,
            config: ron::ser::to_string(&raw).unwrap(),
            ..ParticleEmitter::default()
        };
        let actual = emitter.resolved();
        assert_eq!(actual.rate, 0.0);
        assert_eq!(actual.max_particles, MAX_PARTICLES_LIMIT);
        assert_eq!(actual.lifetime, [0.001, 5.0]);
        assert_eq!(actual.direction, [0.0, 1.0, 0.0]);
        assert_eq!(
            actual.shape,
            EmissionShape::Box {
                half_extents: [0.0, 0.0, 10_000.0]
            }
        );
        assert_eq!(actual.start_color, [1.0, 0.0, 64.0, 1.0]);
    }
}
