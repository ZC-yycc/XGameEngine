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
