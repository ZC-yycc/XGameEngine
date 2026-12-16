//! 旧脚本预制体 API：`spawn_prefab` / `spawn_prefab_under`。
//!
//! 旧端由场景装载器同步追加实体；XGC 走帧末 `Command::Spawn`，所以测试必须同时
//! 钉住两件事：同帧脚本能按返回 ID 读出整棵子树的局部/世界位置与名字，帧末世界
//! 里又确实落下了相同 ID、父链、预制体来源与重算后的 `GlobalTransform`。
//! 失败路径（缺装载器、路径越界、坏文件、空预制体、非有限位置）返回 nil 且不推进
//! 游标，后续成功调用仍从原游标发号。

use std::cell::RefCell;
use std::path::{Path, PathBuf};
use std::rc::Rc;

use xgc_asset::{AssetPaths, SearchPaths};
use xgc_base::EntityId;
use xgc_script::{LuaHost, PrefabSource, ScriptRuntime, ScriptView};
use xgc_world::{
    builtin_registry, ComponentData, EntityData, GlobalTransform, Name, Parent, PrefabInstance,
    Script, Transform, World, WorldData,
};

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgc_lua_prefab_{label}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn transform(position: [f32; 3]) -> Transform {
    Transform {
        position,
        ..Transform::default()
    }
}

fn entity(id: u64, name: &str, local: Transform, parent: Option<u64>) -> EntityData {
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

fn box_world() -> WorldData {
    WorldData {
        revision: 1,
        next_id: 100,
        entities: vec![
            entity(10, "Root", transform([1.0, 2.0, 3.0]), None),
            entity(20, "Child", transform([0.0, 1.0, 0.0]), Some(10)),
        ],
        environment: Default::default(),
    }
}

fn prefab_source() -> PrefabSource {
    PrefabSource::new(builtin_registry(), |path| match path {
        "prefabs/box.prefab.json" => Ok((box_world(), path.to_owned())),
        "prefabs/empty.prefab.json" => Ok((WorldData::default(), path.to_owned())),
        "../outside.prefab.json" => Err("预制体项目相对路径越出项目根目录".to_owned()),
        _ => Err(format!("找不到预制体：{path}")),
    })
}

fn write_script(dir: &Path, source: &str) {
    std::fs::write(dir.join("prefab.lua"), source).unwrap();
}

fn entity_key(world: &World, id: u64) -> xgc_base::EntityKey {
    world
        .key(EntityId::from_raw(id))
        .unwrap_or_else(|| panic!("世界里没有实体 {id}"))
}

#[test]
fn prefab_api_spawns_same_frame_and_commits_world_entities() {
    let dir = temp_dir("spawn");
    write_script(
        &dir,
        r#"
local frame = 0
function update(ctx)
    frame = frame + 1
    local me = self_id(ctx)
    if frame == 1 then
        local a = spawn_prefab(ctx, "prefabs/box.prefab.json", 5, 0, -2)
        assert(a == 1, "a=" .. tostring(a))
        assert(entity_name(ctx, 1) == "Root")
        assert(entity_name(ctx, 2) == "Child")
        local p = entity_pos(ctx, 1)
        assert(math.abs(p.x - 5) < 1e-5 and math.abs(p.y) < 1e-5 and math.abs(p.z + 2) < 1e-5)
        local c = entity_pos(ctx, 2)
        assert(math.abs(c.x - 5) < 1e-5 and math.abs(c.y - 1) < 1e-5 and math.abs(c.z + 2) < 1e-5)

        local b = spawn_prefab_under(ctx, "prefabs/box.prefab.json", me, 1, 2, 3)
        assert(b == 3, "b=" .. tostring(b))
        local bp = entity_pos(ctx, 3)
        assert(math.abs(bp.x - 11) < 1e-5 and math.abs(bp.y - 2) < 1e-5 and math.abs(bp.z - 8) < 1e-5)
        local bc = entity_pos(ctx, 4)
        assert(math.abs(bc.x - 11) < 1e-5 and math.abs(bc.y - 3) < 1e-5 and math.abs(bc.z - 8) < 1e-5)

        local missing = spawn_prefab_under(ctx, "prefabs/box.prefab.json", 99999, 0, 0, 0)
        assert(missing == 5, "missing=" .. tostring(missing))
        local mp = entity_pos(ctx, 5)
        assert(math.abs(mp.x) < 1e-5 and math.abs(mp.y) < 1e-5 and math.abs(mp.z) < 1e-5)

        assert(spawn_prefab(ctx, "../outside.prefab.json", 0, 0, 0) == nil)
        assert(spawn_prefab(ctx, "prefabs/missing.prefab.json", 0, 0, 0) == nil)
        assert(spawn_prefab(ctx, "prefabs/empty.prefab.json", 0, 0, 0) == nil)
        assert(spawn_prefab(ctx, "prefabs/box.prefab.json", 0 / 0, 0, 0) == nil)

        local next = spawn_prefab(ctx, "prefabs/box.prefab.json", 2, 3, 4)
        assert(next == 7, "next=" .. tostring(next))
    elseif frame == 2 then
        local n = entity_pos(ctx, 7)
        assert(math.abs(n.x - 2) < 1e-5 and math.abs(n.y - 3) < 1e-5 and math.abs(n.z - 4) < 1e-5)
        assert(entity_name(ctx, 7) == "Root")
        assert(entity_name(ctx, 8) == "Child")
    end
end
"#,
    );
    let mut world = World::new();
    world.spawn((
        Name {
            value: "Spawner".into(),
        },
        transform([10.0, 0.0, 5.0]),
        Script {
            paths: vec!["prefab.lua".into()],
        },
    ));
    let assets = AssetPaths::new(&dir, SearchPaths::default(), None);
    let mut runtime = ScriptRuntime::with_prefab_source(assets, prefab_source());
    runtime.run_frame(&mut world, 1.0 / 60.0);
    assert!(runtime.take_error().is_none(), "首帧脚本失败");
    runtime.run_frame(&mut world, 1.0 / 60.0);
    assert!(runtime.take_error().is_none(), "次帧脚本失败");

    let key = entity_key(&world, 1);
    assert_eq!(world.get::<Name>(key).unwrap().value, "Root");
    let instance = world.get::<PrefabInstance>(key).unwrap();
    assert_eq!(instance.source, "prefabs/box.prefab.json");
    assert_eq!(instance.source_id, 10);
    assert!(instance.root);
    assert_eq!(
        world.get::<Transform>(key).unwrap().position,
        [5.0, 0.0, -2.0]
    );
    assert_eq!(
        world.get::<GlobalTransform>(key).unwrap().position,
        [5.0, 0.0, -2.0]
    );
    let child = entity_key(&world, 2);
    assert_eq!(world.get::<Parent>(child).unwrap().entity.raw(), 1);
    assert_eq!(world.get::<Name>(child).unwrap().value, "Child");
    assert_eq!(
        world.get::<GlobalTransform>(child).unwrap().position,
        [5.0, 1.0, -2.0]
    );
    assert_eq!(world.get::<PrefabInstance>(child).unwrap().source_id, 20);
    assert!(!world.get::<PrefabInstance>(child).unwrap().root);

    let under = entity_key(&world, 3);
    assert_eq!(world.get::<Parent>(under).unwrap().entity.raw(), 0);
    assert_eq!(
        world.get::<Transform>(under).unwrap().position,
        [1.0, 2.0, 3.0]
    );
    assert_eq!(
        world.get::<GlobalTransform>(under).unwrap().position,
        [11.0, 2.0, 8.0]
    );
    let under_child = entity_key(&world, 4);
    assert_eq!(world.get::<Parent>(under_child).unwrap().entity.raw(), 3);
    assert_eq!(
        world.get::<GlobalTransform>(under_child).unwrap().position,
        [11.0, 3.0, 8.0]
    );

    let fallback = entity_key(&world, 5);
    assert!(world.get::<Parent>(fallback).is_none());
    assert_eq!(
        world.get::<GlobalTransform>(fallback).unwrap().position,
        [0.0, 0.0, 0.0]
    );
    assert_eq!(
        world
            .get::<GlobalTransform>(entity_key(&world, 6))
            .unwrap()
            .position,
        [0.0, 1.0, 0.0]
    );
    assert_eq!(
        world
            .get::<Transform>(entity_key(&world, 7))
            .unwrap()
            .position,
        [2.0, 3.0, 4.0]
    );
    assert_eq!(
        world
            .get::<GlobalTransform>(entity_key(&world, 8))
            .unwrap()
            .position,
        [2.0, 4.0, 4.0]
    );
    assert!(world.key(EntityId::from_raw(9)).is_none());
    let _ = std::fs::remove_dir_all(dir);
}

#[test]
fn prefab_api_without_loader_returns_nil_without_touching_cursor() {
    let dir = temp_dir("no_loader");
    let view = Rc::new(RefCell::new(ScriptView::default()));
    let commands = Rc::new(RefCell::new(Vec::new()));
    let host = LuaHost::with_commands_and_view(Rc::clone(&commands), Rc::clone(&view), 0).unwrap();
    let (a, b): (Option<i64>, Option<i64>) = host
        .eval(
            "return spawn_prefab(nil, 'prefabs/box.prefab.json', 0, 0, 0), \
             spawn_prefab_under(nil, 'prefabs/box.prefab.json', 0, 0, 0, 0)",
        )
        .unwrap();
    assert!(a.is_none());
    assert!(b.is_none());
    assert!(commands.borrow().is_empty());
    assert!(view.borrow().pending_spawns.is_empty());
    let _ = std::fs::remove_dir_all(dir);
}
