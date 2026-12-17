//! 旧脚本存档 API 回归：9 个名字、标量转换、挂载初始化回滚与实体生命周期。
//!
//! `xgc-script` 不依赖存储层：槽查询走宿主注入的 `SaveSource`，变量表是共享活状态；
//! 每个挂载的顶层初始化若失败，它改过的变量与登记过的请求都必须按检查点回滚。

use std::path::{Path, PathBuf};

use xgc_base::EntityId;
use xgc_script::{SaveSource, ScriptRuntime};
use xgc_world::{Name, SaveValue, Script, Transform, World};

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgc_lua_save_{label}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_script(dir: &Path, name: &str, source: &str) {
    std::fs::write(dir.join(name), source).unwrap();
}

fn runtime_with_script(dir: &Path, name: &str) -> (World, ScriptRuntime) {
    let mut world = World::new();
    world.spawn((Script {
        paths: vec![name.into()],
    },));
    (world, ScriptRuntime::new(dir))
}

fn source() -> SaveSource {
    SaveSource::new(
        |slot| slot == "slot1",
        || vec!["slot1".into(), "slot2".into()],
    )
}

#[test]
fn save_api_without_injected_source_rejects_queries_and_variables() {
    let dir = temp_dir("no_source");
    write_script(
        &dir,
        "no_source.lua",
        r#"
function update(ctx)
    assert(has_save(ctx, "slot1") == false)
    assert(#save_slots(ctx) == 0)
    assert(save_set(ctx, "k", 1) == false)
    assert(save_get(ctx, "k") == nil)
    assert(save_remove(ctx, "k") == false)
    assert(entity_save_set(ctx, 0, "k", "v") == false)
    assert(entity_save_get(ctx, 0, "k") == nil)
    assert(save_game(ctx, "first") == nil)
    assert(save_game(ctx, "second") == nil)
    assert(load_game(ctx, "load_a") == nil)
    assert(load_game(ctx, "load_b") == nil)
end
"#,
    );
    let (mut world, mut runtime) = runtime_with_script(&dir, "no_source.lua");
    runtime.run_frame(&mut world, 0.5);
    assert!(runtime.take_error().is_none());
    // 请求本身与有没有文件来源无关；宿主帧末才会解析槽名。
    assert_eq!(runtime.take_save_request().as_deref(), Some("second"));
    assert_eq!(runtime.take_load_request().as_deref(), Some("load_b"));
    assert!(runtime.save_vars().global.is_empty());
    assert!(runtime.save_vars().per_entity.is_empty());
}

#[test]
fn injected_source_queries_slots_and_requests_last_one_wins() {
    let dir = temp_dir("source");
    write_script(
        &dir,
        "source.lua",
        r#"
local frame = 0
function update(ctx)
    frame = frame + 1
    assert(has_save(ctx, "slot1") == true)
    assert(has_save(ctx, "slot2") == false)
    local slots = save_slots(ctx)
    assert(#slots == 2 and slots[1] == "slot1" and slots[2] == "slot2")
    if frame == 1 then
        assert(save_game(ctx, "first") == nil)
        assert(save_game(ctx, "second") == nil)
        assert(load_game(ctx, "load_a") == nil)
        assert(load_game(ctx, "load_b") == nil)
    end
end
"#,
    );
    let (mut world, mut runtime) = runtime_with_script(&dir, "source.lua");
    runtime.set_save_source(source());
    runtime.run_frame(&mut world, 0.5);
    assert!(runtime.take_error().is_none());
    assert_eq!(runtime.take_save_request().as_deref(), Some("second"));
    assert_eq!(runtime.take_load_request().as_deref(), Some("load_b"));
    // 帧末取走后再跑一帧：没登记新请求时不能把上一帧的请求留到下一帧。
    runtime.run_frame(&mut world, 0.5);
    assert!(runtime.take_error().is_none());
    assert_eq!(runtime.take_save_request(), None);
    assert_eq!(runtime.take_load_request(), None);
}

#[test]
fn save_variables_convert_scalars_reject_other_lua_values_and_persist() {
    let dir = temp_dir("vars");
    write_script(
        &dir,
        "vars.lua",
        r#"
local frame = 0
function update(ctx)
    frame = frame + 1
    if frame == 1 then
        assert(save_get(ctx, "missing") == nil)
        assert(save_set(ctx, "n", 42) == true)
        assert(math.abs(save_get(ctx, "n") - 42.0) < 1e-12)
        assert(save_set(ctx, "f", 1.5) == true)
        assert(save_get(ctx, "f") == 1.5)
        assert(save_set(ctx, "b", false) == true)
        assert(save_get(ctx, "b") == false)
        assert(save_set(ctx, "s", "中文") == true)
        assert(save_get(ctx, "s") == "中文")
        assert(save_set(ctx, "nan", 0 / 0) == false)
        assert(save_set(ctx, "inf", math.huge) == false)
        assert(save_set(ctx, "table", {}) == false)
        assert(save_get(ctx, "nan") == nil)
        assert(save_get(ctx, "table") == nil)
        assert(save_remove(ctx, "b") == true)
        assert(save_remove(ctx, "b") == false)
        assert(save_get(ctx, "b") == nil)
        assert(entity_save_set(ctx, 7, "hp", 75) == true)
        assert(math.abs(entity_save_get(ctx, 7, "hp") - 75.0) < 1e-12)
        assert(entity_save_get(ctx, 8, "hp") == nil)
        assert(entity_save_set(ctx, 9, "k", {}) == false)
        assert(entity_save_set(ctx, 0, "zero", true) == true)
        assert(entity_save_get(ctx, 0, "zero") == true)
        assert(entity_save_set(ctx, -1, "neg", "v") == true)
        assert(entity_save_get(ctx, -1, "neg") == "v")
    elseif frame == 2 then
        assert(math.abs(save_get(ctx, "n") - 42.0) < 1e-12)
        assert(save_get(ctx, "s") == "中文")
        assert(save_get(ctx, "b") == nil)
        assert(math.abs(entity_save_get(ctx, 7, "hp") - 75.0) < 1e-12)
    end
end
"#,
    );
    let (mut world, mut runtime) = runtime_with_script(&dir, "vars.lua");
    runtime.set_save_source(source());
    runtime.run_frame(&mut world, 0.5);
    assert!(runtime.take_error().is_none());
    {
        let vars = runtime.save_vars();
        assert_eq!(vars.global("n"), Some(&SaveValue::Number(42.0)));
        assert_eq!(vars.global("f"), Some(&SaveValue::Number(1.5)));
        assert_eq!(vars.global("s"), Some(&SaveValue::Text("中文".into())));
        assert_eq!(vars.global("b"), None);
        assert_eq!(vars.global("nan"), None);
        assert_eq!(
            vars.entity(EntityId::from_raw(7), "hp"),
            Some(&SaveValue::Number(75.0))
        );
        assert_eq!(
            vars.entity(EntityId::from_raw(0), "zero"),
            Some(&SaveValue::Bool(true))
        );
        assert_eq!(
            vars.entity(EntityId::from_raw(u64::MAX), "neg"),
            Some(&SaveValue::Text("v".into()))
        );
    }
    runtime.run_frame(&mut world, 0.5);
    assert!(runtime.take_error().is_none());
}

#[test]
fn failed_top_level_initialization_rolls_back_save_vars_and_requests() {
    let dir = temp_dir("rollback");
    write_script(
        &dir,
        "bad.lua",
        r#"
save_set(nil, "leak", 1)
save_remove(nil, "missing")
entity_save_set(nil, 7, "leak", true)
save_game(nil, "slot1")
load_game(nil, "slot2")
error("boom")
"#,
    );
    let (mut world, mut runtime) = runtime_with_script(&dir, "bad.lua");
    runtime.set_save_source(source());
    runtime.run_frame(&mut world, 0.5);
    let error = runtime.take_error().expect("顶层初始化失败必须报错");
    assert!(error.contains("boom"), "{error}");
    assert_eq!(runtime.script_count(), 0);
    {
        let vars = runtime.save_vars();
        assert_eq!(vars.global("leak"), None);
        assert_eq!(vars.entity(EntityId::from_raw(7), "leak"), None);
    }
    assert_eq!(runtime.take_save_request(), None);
    assert_eq!(runtime.take_load_request(), None);
}

#[test]
fn destroy_clears_entity_vars_and_scene_switch_keeps_global_vars() {
    let dir = temp_dir("lifecycle");
    write_script(
        &dir,
        "lifecycle.lua",
        r#"
local frame = 0
function update(ctx)
    frame = frame + 1
    if frame == 1 then
        local target = entity_id(ctx, "target")
        assert(target > 0)
        assert(save_set(ctx, "global", 9) == true)
        assert(entity_save_set(ctx, target, "tag", "target") == true)
        assert(entity_save_get(ctx, target, "tag") == "target")
        destroy(ctx, target)
        -- 销毁标记同帧生效：实体变量随实体一起清掉。
        assert(entity_save_get(ctx, target, "tag") == nil)
    end
end
"#,
    );
    let mut world = World::new();
    // 占两个 ID：0 是空实体，1 是具名目标，脚本实体拿 2（旧端 API 的 id 0 视为无效目标）。
    world.spawn((Transform::default(),));
    world.spawn((
        Transform::default(),
        Name {
            value: "target".into(),
        },
    ));
    world.spawn((Script {
        paths: vec!["lifecycle.lua".into()],
    },));
    let mut runtime = ScriptRuntime::new(&dir);
    runtime.set_save_source(source());
    runtime.run_frame(&mut world, 0.5);
    assert!(runtime.take_error().is_none());
    assert!(runtime.save_vars().per_entity.is_empty());
    assert_eq!(
        runtime.save_vars().global("global"),
        Some(&SaveValue::Number(9.0))
    );

    // 单独验证切场景清空每实体变量、保留全局变量。
    let dir2 = temp_dir("scene_vars");
    write_script(
        &dir2,
        "set.lua",
        r#"
function update(ctx)
    assert(entity_save_set(ctx, 3, "tag", "child") == true)
end
"#,
    );
    let (mut world2, mut runtime2) = runtime_with_script(&dir2, "set.lua");
    runtime2.set_save_source(source());
    let mut catalog = xgc_base::scene_catalog::SceneCatalog::from_world_paths(
        "Scenes/Start.ron",
        ["Scenes/Start.ron", "Scenes/Next.ron"],
    );
    catalog.build_order.push("Scenes/Start.ron".into());
    catalog.validate().unwrap();
    runtime2.set_scene_context(std::rc::Rc::new(catalog), "Scenes/Start.ron".into());
    runtime2.run_frame(&mut world2, 0.5);
    assert!(runtime2.take_error().is_none());
    assert!(runtime2
        .save_vars()
        .entity(EntityId::from_raw(3), "tag")
        .is_some());
    let previous = World::new();
    runtime2.complete_scene_switch(&previous, "Scenes/Next.ron".into());
    assert!(runtime2.save_vars().per_entity.is_empty());
    assert_eq!(&*runtime2.current_scene().unwrap(), "Scenes/Next.ron");
}
