//! 预制体脚本 API 经真实宿主装载器进入固定步世界。
//!
//! 脚本测试用运行时自己的项目根目录即可扫描预制体，但真实游戏走 `ScriptedRunner`
//! 的资产路径与宿主项目组件目录；这里验证 `spawn_prefab` 的帧末 Spawn 命令在宿主
//! 固定步里真的生成实体、父链和重算后的全局变换，而不只是写进脚本视图。

use std::path::PathBuf;

use xgc_base::EntityId;
use xgc_host::ScriptedRunner;
use xgc_store::{save_prefab, PrefabDefinition};
use xgc_world::{
    ComponentData, EntityData, GlobalTransform, Name, Parent, PrefabInstance, Script, Transform,
    World, WorldData,
};

struct ProjectRoot(PathBuf);

impl ProjectRoot {
    fn new(name: &str) -> Self {
        let root = Self(std::env::temp_dir().join(format!(
            "xgc_host_prefab_api_{name}_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        )));
        std::fs::create_dir_all(&root.0).unwrap();
        root
    }
}

impl Drop for ProjectRoot {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn local_transform(position: [f32; 3]) -> Transform {
    Transform {
        position,
        ..Transform::default()
    }
}

fn entity(id: u64, name: &str, position: [f32; 3], parent: Option<u64>) -> EntityData {
    let local = local_transform(position);
    let mut data = EntityData::new(EntityId::from_raw(id));
    data.components.push(ComponentData::from_component(&local));
    data.components
        .push(ComponentData::from_component(&GlobalTransform::from_local(
            &local,
        )));
    data.components.push(ComponentData::from_component(&Name {
        value: name.to_owned(),
    }));
    if let Some(parent) = parent {
        data.components.push(ComponentData::from_component(&Parent {
            entity: EntityId::from_raw(parent),
        }));
    }
    data
}

#[test]
fn scripted_runner_spawn_prefab_lands_in_the_fixed_step_world() {
    let root = ProjectRoot::new("applied");
    save_prefab(
        &root.0.join("prefabs/box.prefab.json"),
        &PrefabDefinition::Flat {
            world: WorldData {
                revision: 1,
                next_id: 100,
                entities: vec![
                    entity(10, "Root", [1.0, 2.0, 3.0], None),
                    entity(20, "Child", [0.0, 1.0, 0.0], Some(10)),
                ],
                environment: Default::default(),
            },
        },
    )
    .unwrap();
    std::fs::write(
        root.0.join("prefab.lua"),
        r#"
local step = 0
function update(ctx)
    step = step + 1
    if step == 1 then
        local id = spawn_prefab(ctx, "prefabs/box.prefab.json", 3, 4, 5)
        assert(id == 1, "id=" .. tostring(id))
        assert(entity_name(ctx, 1) == "Root")
        assert(entity_name(ctx, 2) == "Child")
    elseif step == 2 then
        local p = entity_pos(ctx, 2)
        assert(math.abs(p.x - 3) < 1e-5 and math.abs(p.y - 5) < 1e-5 and math.abs(p.z - 5) < 1e-5)
    end
end
"#,
    )
    .unwrap();
    let mut world = World::new();
    world.spawn((Script {
        paths: vec!["prefab.lua".into()],
    },));
    let (mut runner, _) =
        ScriptedRunner::with_assets(world, xgc_host::asset_paths(Some(&root.0), &[]));
    runner.step().unwrap();
    runner.step().unwrap();
    assert!(runner.world().key(EntityId::from_raw(0)).is_some());
    let key = runner.world().key(EntityId::from_raw(1)).unwrap();
    assert_eq!(runner.world().get::<Name>(key).unwrap().value, "Root");
    let instance = runner.world().get::<PrefabInstance>(key).unwrap();
    assert_eq!(instance.source, "prefabs/box.prefab.json");
    assert_eq!(instance.source_id, 10);
    assert!(instance.root);
    assert_eq!(
        runner.world().get::<Transform>(key).unwrap().position,
        [3.0, 4.0, 5.0]
    );
    assert_eq!(
        runner.world().get::<GlobalTransform>(key).unwrap().position,
        [3.0, 4.0, 5.0]
    );
    let child = runner.world().key(EntityId::from_raw(2)).unwrap();
    assert_eq!(runner.world().get::<Parent>(child).unwrap().entity.raw(), 1);
    assert_eq!(
        runner
            .world()
            .get::<GlobalTransform>(child)
            .unwrap()
            .position,
        [3.0, 5.0, 5.0]
    );
    assert!(runner.world().key(EntityId::from_raw(3)).is_none());
}

#[test]
fn nested_instances_preserve_both_source_levels_and_destroy_the_whole_branch() {
    use xgc_host::prefab::ProjectPrefabs;
    use xgc_store::{NestedPrefab, PrefabOp};
    let root = ProjectRoot::new("nested");
    let guid = |i| format!("guid://{i:032x}");
    let path = |i| root.0.join(format!("prefabs/{i}.prefab.json"));
    let id = EntityId::from_raw;
    save_prefab(
        &path(1),
        &PrefabDefinition::Flat {
            world: WorldData {
                next_id: 11,
                entities: vec![entity(10, "root", [1.0; 3], None)],
                ..Default::default()
            },
        },
    )
    .unwrap();
    for (i, members) in [
        (2, vec![(id(10), id(20))]),
        (3, vec![(id(10), id(30)), (id(20), id(31))]),
    ] {
        save_prefab(
            &path(i),
            &PrefabDefinition::Variant {
                base: guid(1),
                overrides: vec![],
                structure: vec![PrefabOp::Mount {
                    nested: NestedPrefab {
                        guid: guid(i - 1),
                        parent: id(10),
                        members,
                    },
                }],
            },
        )
        .unwrap();
    }
    for i in 1..=3 {
        std::fs::write(
            root.0.join(format!("prefabs/{i}.prefab.json.meta")),
            format!("(guid: \"{i:032x}\")"),
        )
        .unwrap();
    }
    let resolved = ProjectPrefabs::new(&root.0)
        .unwrap()
        .load(&path(3), &xgc_world::builtin_registry())
        .unwrap();
    assert_eq!(resolved.layers.len(), 3);
    assert_eq!(
        resolved.sources[&id(31)],
        vec![(guid(2), id(20)), (guid(1), id(10))]
    );
    assert_eq!(
        resolved.owned.into_iter().collect::<Vec<_>>(),
        [id(30), id(31)]
    );
    std::fs::write(
        root.0.join("nested.lua"),
        r#"
local step=0
function update(ctx)
    step=step+1
    if step==1 then assert(spawn_prefab(ctx, "prefabs/3.prefab.json", 0, 0, 0)==1) end
    if step==2 then destroy(ctx,2) end
end
"#,
    )
    .unwrap();
    let mut world = World::new();
    world.spawn((Script {
        paths: vec!["nested.lua".into()],
    },));
    let (mut runner, _) =
        ScriptedRunner::with_assets(world, xgc_host::asset_paths(Some(&root.0), &[]));
    runner.step().unwrap();
    let w = runner.world();
    let leaf = w.key(id(3)).unwrap();
    assert_eq!(w.get::<Parent>(leaf).unwrap().entity, id(2));
    assert_eq!(
        w.get::<PrefabInstance>(leaf).unwrap(),
        &PrefabInstance {
            source: guid(3),
            source_id: 31,
            root: false
        }
    );
    runner.step().unwrap();
    assert!(runner.world().key(id(1)).is_some());
    assert!(runner.world().key(id(2)).is_none());
    assert!(runner.world().key(id(3)).is_none());
}
