//! 将项目自带的 Pillar 复制到独立工程，命令回归和界面输入使用同一初始存盘。
use crate::{fixtures::static_project, scratch::Scratch, EditorState};
use std::{fs, path::Path};
use xgc_base::EntityId;
use xgc_world::{Component, Parent, Value};
pub(crate) const ASSET: &str = "Prefabs/Pillar.prefab.json";
pub(crate) const META: &str = "Prefabs/Pillar.prefab.json.meta";
pub(crate) const SCENE: &str = "showcase.json";
pub(crate) const OTHER: &str = "empty.json";
pub(crate) const MANIFEST: &str = "project.xgc";

pub(crate) fn project() -> (Scratch, EditorState) {
    let project = static_project();
    let root = &project.0;
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    fs::create_dir(root.join("Prefabs")).unwrap();
    for file in [ASSET, META] {
        fs::copy(sample.join(file), root.join(file)).unwrap();
    }
    let mut state = EditorState::open(root).unwrap();
    state.select(Some(EntityId::from_raw(22)));
    state.revert_selected_prefab().unwrap();
    state.save().unwrap();

    let mut state = EditorState::open(root).unwrap();
    state.select(Some(EntityId::from_raw(22)));
    (project, state)
}

pub(crate) fn add_leaf(state: &mut EditorState) -> EntityId {
    let leaf = state.spawn_entity("灯座").unwrap();
    state.add_component(leaf, Parent::NAME).unwrap();
    state
        .edit_field(leaf, Parent::ID.0, "entity", Value::Entity(23))
        .unwrap();
    state.select(Some(EntityId::from_raw(22)));
    leaf
}
