//! 变体只保存可重定位的图字段。原图参与全部寻址，修改顺序不会改变下一条的含义。
use super::{
    named, unique, AnimLayer, AnimationLayers, AnimationState, EntityId, FieldPath, Machine,
    TransitionKey, World,
};
use crate::{PrefabFieldOverride, TransitionDef, Value};

impl PrefabFieldOverride {
    /// 同一批有序项只覆盖叶字段。改名、改边或换序时以最近的有序表为单位，避免拆成多次改名。
    pub fn graph_list_keys(path: &str, old: &[Value], new: &[Value]) -> Option<Vec<String>> {
        if old.len() != new.len() {
            return None;
        }
        let list = path.rsplit('.').next()?;
        old.iter()
            .zip(new)
            .map(|(a, b)| {
                match list {
                    "layers" => {
                        let left = AnimLayer::from_value(a).ok()?;
                        let right = AnimLayer::from_value(b).ok()?;
                        let driver = if left.usable_machine().is_some() {
                            "machine"
                        } else {
                            "clip"
                        };
                        (left.name == right.name).then(|| format!("{driver}:{}", left.name))
                    }
                    "states" => {
                        let Value::Struct(left) = a else { return None };
                        let Value::Struct(right) = b else { return None };
                        let Value::String(name) = left.get("name")? else {
                            return None;
                        };
                        (left.get("name") == right.get("name")).then(|| name.clone())
                    }
                    "transitions" => {
                        let key = TransitionDef::from_value(a).ok()?.key();
                        if key != TransitionDef::from_value(b).ok()?.key() {
                            return None;
                        }
                        serde_json::to_string(&key).ok()
                    }
                    // 遮罩是有序骨名列表，没有逐项可用的独立身份。
                    _ => None,
                }
            })
            .collect()
    }
}

pub(in crate::prefab_ops) fn resolve(
    world: &World,
    entity: EntityId,
    path: &FieldPath,
) -> Result<String, String> {
    let id = world.key(entity).ok_or("找不到源对象")?;
    let mut machine = if path.root() == "machine" {
        Some(Machine::base(
            world.get::<AnimationState>(id).ok_or("缺少基础状态机")?,
        ))
    } else {
        None
    };
    let mut driver_changed = false;
    let address = path.map_keys(|list, key| {
        let index = match list {
            "layers" => {
                let (driver, name) = key.split_once(':').ok_or("缺少动画层驱动类型")?;
                let expected = match driver {
                    "machine" => true,
                    "clip" => false,
                    _ => return Err("动画层驱动类型无效".into()),
                };
                let name = named(name)?;
                let layers = &world.get::<AnimationLayers>(id).ok_or("缺少动画层")?.layers;
                let index = unique(layers, |l| l.name == name)?;
                let layer = &layers[index];
                driver_changed = expected != layer.usable_machine().is_some();
                machine = Machine::layer(layer);
                index
            }
            "states" => machine.ok_or("缺少状态机")?.state(key)?,
            "transitions" => {
                let edge: TransitionKey =
                    serde_json::from_str(key).map_err(|_| "转场定位键无效")?;
                machine.ok_or("缺少状态机")?.edge(&edge)?
            }
            "parameters" => return Ok(FieldPath::key_segment(key)),
            _ => return Err("未登记的动画图定位键".into()),
        };
        Ok(format!("[{index}]"))
    })?;
    if driver_changed && !address.ends_with(".weight") {
        return Err("动画层驱动模式不同".into());
    }
    Ok(address)
}
