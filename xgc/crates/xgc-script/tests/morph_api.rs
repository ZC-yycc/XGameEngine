//! 形变目标脚本 API：`morph` / `set_morph` 的读写、稀疏补零、上限与同帧语义。
//!
//! 旧端把权重放在 Mesh 上，组件化后允许实体没有 `render.morph`；这里钉住
//! “缺组件读 0、首次写自动补组件、clamp 0..1、非有限拒绝、忽略 256 之后的
//! 下标，以及同帧 add + set_morph 不重复建组件”。

use std::path::PathBuf;

use xgc_script::ScriptRuntime;
use xgc_world::{Morph, Name, Script, World};

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgc_lua_morph_{label}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn id_of(world: &World, name: &str) -> xgc_base::EntityId {
    let mut found = None;
    world.for_each::<Name>(|key, value| {
        if value.value == name {
            found = Some(world.entity(key).unwrap());
        }
    });
    found.unwrap_or_else(|| panic!("世界里没有叫 {name} 的实体"))
}

fn weights(world: &World, id: xgc_base::EntityId) -> Option<Vec<f32>> {
    world
        .key(id)
        .and_then(|key| world.get::<Morph>(key))
        .map(|morph| morph.weights.clone())
}

#[test]
fn morph_api_roundtrips_weights_and_same_frame_commands() {
    let dir = temp_dir("roundtrip");
    std::fs::write(
        dir.join("morph.lua"),
        r#"local frame = 0
function update(ctx)
    frame = frame + 1
    local me = self_id(ctx)
    local name = entity_name(ctx, me)
    if name == "with" then
        if frame == 1 then
            assert(morph(ctx, me, 0) == 0.25)
            assert(morph(ctx, me, 1) == 0.5)
            assert(morph(ctx, me, 2) == 0)
            assert(morph(ctx, me, -1) == 0.25)
            assert(morph(ctx, me, 256) == 0)
            assert(morph(ctx, -1, 0) == 0)
            assert(set_morph(ctx, me, 1, 0.75) == true)
            assert(morph(ctx, me, 1) == 0.75)
            assert(set_morph(ctx, me, 0, 2.0) == true)
            assert(morph(ctx, me, 0) == 1.0)
            assert(set_morph(ctx, me, 2, -1.0) == true)
            assert(morph(ctx, me, 2) == 0.0)
            assert(set_morph(ctx, me, 300, 0.5) == false)
            assert(set_morph(ctx, me, 0, 0/0) == false)
            assert(set_morph(ctx, me, 0, math.huge) == false)
            assert(set_morph(ctx, -1, 0, 0.5) == false)
            assert(set_morph(ctx, 99999, 0, 0.5) == false)
            assert(morph(ctx, 99999, 0) == 0)
        elseif frame == 2 then
            assert(morph(ctx, me, 0) == 1.0)
            assert(morph(ctx, me, 1) == 0.75)
            assert(morph(ctx, me, 2) == 0.0)
        end
    elseif name == "empty" then
        if frame == 1 then
            assert(morph(ctx, me, 0) == 0)
            assert(set_morph(ctx, me, 3, 0.375) == true)
            assert(set_morph(ctx, me, 0, 0.25) == true)
            assert(morph(ctx, me, 0) == 0.25)
            assert(morph(ctx, me, 3) == 0.375)
        elseif frame == 2 then
            assert(morph(ctx, me, 0) == 0.25)
            assert(morph(ctx, me, 1) == 0)
            assert(morph(ctx, me, 3) == 0.375)
        end
    elseif name == "added" then
        if frame == 1 then
            xgc.add(me, "render.morph")
            assert(set_morph(ctx, me, 0, 0.625) == true)
            assert(morph(ctx, me, 0) == 0.625)
        elseif frame == 2 then
            assert(morph(ctx, me, 0) == 0.625)
        end
    end
end
"#,
    )
    .unwrap();

    let mut world = World::new();
    for (name, morph) in [
        (
            "with",
            Some(Morph {
                weights: vec![0.25, 0.5],
            }),
        ),
        ("empty", None),
        ("added", None),
    ] {
        let script = Script {
            paths: vec!["morph.lua".into()],
        };
        let name = Name {
            value: name.to_string(),
        };
        if let Some(morph) = morph {
            world.spawn((name, morph, script));
        } else {
            world.spawn((name, script));
        }
    }

    let mut runtime = ScriptRuntime::new(&dir);
    for _ in 0..2 {
        runtime.run_frame(&mut world, 1.0 / 60.0);
        assert!(runtime.take_error().is_none(), "脚本报错");
    }

    let with = id_of(&world, "with");
    assert_eq!(weights(&world, with), Some(vec![1.0, 0.75, 0.0]));
    let empty = id_of(&world, "empty");
    assert_eq!(weights(&world, empty), Some(vec![0.25, 0.0, 0.0, 0.375]));
    let added = id_of(&world, "added");
    assert_eq!(weights(&world, added), Some(vec![0.625]));

    std::fs::remove_dir_all(&dir).unwrap();
}
