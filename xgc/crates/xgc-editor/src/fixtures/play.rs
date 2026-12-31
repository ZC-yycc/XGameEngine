//! 暂停对照和脚本诊断使用同一组挂载槽和初始实体。
use std::{fs, path::Path};
use xgc_base::EntityId;
use xgc_world::{Script, Transform, World};
pub(crate) const SCRIPT: &str = "Scripts/计数.lua";
pub(crate) const REFERENCE: &str = "guid://aabbccdd11223344556677889900eeff";
pub(crate) const ID: EntityId = EntityId::from_raw(1);
pub(crate) fn fixture(root: &Path, code: &str) {
    fixture_with_slots(root, code, vec![REFERENCE.into()]);
}

pub(crate) fn fixture_with_slots(root: &Path, code: &str, paths: Vec<String>) {
    fs::create_dir_all(root.join("Scripts")).unwrap();
    fs::write(root.join(SCRIPT), code).unwrap();
    fs::write(
        root.join(format!("{SCRIPT}.meta")),
        r#"(guid: "aabbccdd11223344556677889900eeff")"#,
    )
    .unwrap();
    let mut world = World::new();
    world.reserve_entity_ids(1);
    let key = world.spawn((Transform::default(), Script { paths }));
    assert_eq!(world.entity(key), Some(ID));
    xgc_store::save_world(&root.join("showcase.json"), &world.world_data()).unwrap();
}
