//! 验收只从当前原生场景读取，草稿无工程写入路径。
use std::{collections::BTreeMap, path::Path};
use xgc_reflect::{Component, Value};
use xgc_world::{EntityData, Material, MeshRenderer, Name, Parent, Transform};

pub struct Item {
    pub name: String,
    pub parent: Option<u64>,
    pub components: usize,
    pub mesh: String,
    pub position: [f64; 3],
    pub surface: Option<(f64, bool, String)>,
}
pub type Scene = BTreeMap<u64, Item>;

fn field<'a, T: Component>(e: &'a EntityData, key: &str) -> Option<&'a Value> {
    let c = e.components.iter().find(|c| c.component == T::ID)?;
    c.fields.iter().find(|(s, _)| s == key).map(|(_, v)| v)
}

pub fn load() -> Result<Scene, String> {
    let path =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame/scenes/showcase.json");
    let w = xgc_store::load_world(&path).map_err(|e| e.to_string())?;
    let mut result = Scene::new();
    for e in &w.entities {
        let Some(Value::String(name)) = field::<Name>(e, "value") else {
            return Err("Missing name".into());
        };
        let Some(Value::Vec3(position)) = field::<Transform>(e, "position") else {
            return Err("Missing position".into());
        };
        let mesh = match field::<MeshRenderer>(e, "model") {
            Some(Value::String(s)) => s.clone(),
            _ => String::new(),
        };
        let surface = match (
            field::<Material>(e, "roughness"),
            field::<Material>(e, "roughness_override"),
            field::<Material>(e, "asset"),
        ) {
            (Some(Value::F64(n)), Some(Value::Bool(b)), Some(Value::String(s))) => {
                Some(((*n * 1000.).round() / 1000., *b, s.clone()))
            }
            _ => None,
        };
        let parent = match field::<Parent>(e, "entity") {
            Some(Value::Entity(p)) => Some(*p),
            _ => None,
        };
        let item = Item {
            name: name.clone(),
            parent,
            components: e.components.len(),
            mesh,
            position: *position,
            surface,
        };
        assert!(result.insert(e.id.raw(), item).is_none());
    }
    Ok(result)
}

pub fn nodes(scene: &Scene) -> Vec<(u64, u32)> {
    let mut order = Vec::new();
    let mut stack = vec![(None, 0)];
    while let Some((parent, depth)) = stack.pop() {
        if let Some(key) = parent {
            order.push((key, depth - 1));
        }
        for (&key, _) in scene.iter().rev().filter(|(_, i)| i.parent == parent) {
            stack.push((Some(key), depth + 1))
        }
    }
    assert_eq!(order.len(), scene.len());
    order
}
