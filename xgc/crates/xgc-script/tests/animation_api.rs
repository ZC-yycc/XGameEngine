//! 旧脚本基础动画控制 API：剪辑 / 速度 / 循环 / 淡入 / 叠加层 / 层栈剪辑。
//!
//! 旧端直接改运行时 `Animator`，没挂组件静默 no-op；XGC 写入走 `SetField` 命令，
//! 动画系统在宿主之后读取，因此这里同时断言命令结算后的世界字段与无组件实体不报错。

use std::path::{Path, PathBuf};

use xgc_base::EntityId;
use xgc_script::ScriptRuntime;
use xgc_world::{AnimLayer, AnimationLayers, Animator, Name, Script, World};

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgc_lua_animation_{label}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_script(dir: &Path, body: &str) {
    std::fs::write(
        dir.join("test.lua"),
        format!("function update(ctx)\n{body}\nend\n"),
    )
    .unwrap();
}

fn entity_id(world: &World, name: &str) -> EntityId {
    let mut found = None;
    world.for_each::<Name>(|key, value| {
        if value.value == name {
            found = Some(key);
        }
    });
    let key = found.unwrap_or_else(|| panic!("世界里没有叫 {name} 的实体"));
    world.entity(key).unwrap()
}

fn layer(name: &str, clip: &str) -> AnimLayer {
    AnimLayer {
        name: name.to_string(),
        clip: clip.to_string(),
        ..Default::default()
    }
}

#[test]
fn animation_control_api_clamps_values_and_keeps_legacy_noops() {
    let dir = temp_dir("controls");
    write_script(
        &dir,
        r#"
local name = entity_name(ctx, self_id(ctx))
if name == "animated" then
    set_anim_clip(ctx, "Run")
    set_anim_speed(ctx, 200)
    set_anim_speed(ctx, 0/0)
    set_anim_looping(ctx, false)
    set_anim_fade_time(ctx, 99)
    set_anim_additive_clip(ctx, "Wave")
    set_anim_layer_clip(ctx, "upper", "UpperRun")
elseif name == "no_additive" then
    set_anim_additive_clip(ctx, "ShouldNotAppear")
elseif name == "orphan_layers" then
    set_anim_layer_clip(ctx, "upper", "Ignored")
elseif name == "plain" then
    set_anim_clip(ctx, "Ignored")
    set_anim_speed(ctx, 2)
    set_anim_looping(ctx, false)
    set_anim_fade_time(ctx, 1)
    set_anim_additive_clip(ctx, "Ignored")
    set_anim_layer_clip(ctx, "upper", "Ignored")
end
"#,
    );
    let mut world = World::new();
    world.spawn((
        Name {
            value: "animated".into(),
        },
        Animator {
            clip: "Idle".into(),
            additive_clip: "WaveIdle".into(),
            ..Default::default()
        },
        AnimationLayers {
            layers: vec![layer("upper", "Idle"), layer("upper", "Other")],
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    world.spawn((
        Name {
            value: "no_additive".into(),
        },
        Animator {
            clip: "Idle".into(),
            ..Default::default()
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    world.spawn((
        Name {
            value: "orphan_layers".into(),
        },
        AnimationLayers {
            layers: vec![layer("upper", "Keep")],
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));
    world.spawn((
        Name {
            value: "plain".into(),
        },
        Script {
            paths: vec!["test.lua".into()],
        },
    ));

    let mut runtime = ScriptRuntime::new(&dir);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    assert!(error.is_none(), "{error:?}");

    let animated = world.key(entity_id(&world, "animated")).unwrap();
    let animator = world.get::<Animator>(animated).unwrap();
    assert_eq!(animator.clip, "Run");
    assert_eq!(animator.speed, 100.0);
    assert!(!animator.looping);
    assert_eq!(animator.fade_time, 10.0);
    assert_eq!(animator.additive_clip, "Wave");
    let layers = world.get::<AnimationLayers>(animated).unwrap();
    assert_eq!(layers.layers[0].clip, "UpperRun");
    assert_eq!(layers.layers[1].clip, "Other");

    let no_additive = world.key(entity_id(&world, "no_additive")).unwrap();
    assert_eq!(
        world.get::<Animator>(no_additive).unwrap().additive_clip,
        ""
    );

    let orphan = world.key(entity_id(&world, "orphan_layers")).unwrap();
    let layers = world.get::<AnimationLayers>(orphan).unwrap();
    assert_eq!(layers.layers[0].clip, "Keep");

    let plain = world.key(entity_id(&world, "plain")).unwrap();
    assert!(world.get::<Animator>(plain).is_none());
    assert!(world.get::<AnimationLayers>(plain).is_none());
    let _ = std::fs::remove_dir_all(&dir);
}
