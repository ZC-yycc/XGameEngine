//! 旧脚本材质 API：`material_asset` / `set_material_asset` / `set_material` / `clear_material`。
//!
//! 旧端契约：共享 `.mat` 资产引用与逐实体覆盖互相独立；`set_material` 只改覆盖，
//! `clear_material` 只清覆盖，`set_material_asset` 只改资产引用；缺失实体全部静默。
//! 测试同时钉住同帧读回、非有限值兜底 / 钳位，以及 `xgc.add` 后同一帧写资产。

use std::path::{Path, PathBuf};

use xgc_script::ScriptRuntime;
use xgc_world::{Material, Name, Script, World};

fn temp_dir(label: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "xgc_lua_material_{label}_{}_{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn write_script(dir: &Path, source: &str) {
    std::fs::write(dir.join("material.lua"), source).unwrap();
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

fn material(world: &World, id: xgc_base::EntityId) -> Option<&Material> {
    world.key(id).and_then(|key| world.get::<Material>(key))
}

#[test]
fn material_api_preserves_asset_and_override_controls() {
    let dir = temp_dir("controls");
    write_script(
        &dir,
        r#"local frame = 0
function update(ctx)
    frame = frame + 1
    local me = self_id(ctx)
    local name = entity_name(ctx, me)
    if name == "existing" then
        if frame == 1 then
            assert(material_asset(ctx, me) == "Assets/a.mat")
            assert(set_material(ctx, me, 0.5, 0.25, 0.75, 1.0, 1.0, 0.2) == nil)
            assert(material_asset(ctx, me) == "Assets/a.mat")
        elseif frame == 2 then
            assert(material_asset(ctx, me) == "Assets/a.mat")
            assert(clear_material(ctx, me) == nil)
            assert(material_asset(ctx, me) == "Assets/a.mat")
        elseif frame == 3 then
            assert(material_asset(ctx, me) == "Assets/a.mat")
            assert(set_material_asset(ctx, me, "") == nil)
            assert(material_asset(ctx, me) == "")
        end
    elseif name == "plain" then
        if frame == 1 then
            assert(material_asset(ctx, me) == "")
            assert(clear_material(ctx, me) == nil)
            assert(set_material(ctx, me, 0/0, 2.0, -1.0, 1.0, math.huge, 9.0) == nil)
            assert(material_asset(ctx, me) == "")
        elseif frame == 2 then
            assert(set_material_asset(ctx, me, "Assets/plain.mat") == nil)
            assert(material_asset(ctx, me) == "Assets/plain.mat")
        end
    elseif name == "nan" then
        if frame == 1 then
            assert(set_material(ctx, me, 0/0, 0/0, 0/0, 0/0, 0/0, 0/0) == nil)
        end
    elseif name == "asset_only" then
        if frame == 1 then
            assert(material_asset(ctx, me) == "Assets/old.mat")
            assert(set_material_asset(ctx, me, "") == nil)
            assert(material_asset(ctx, me) == "")
        end
    elseif name == "added" then
        if frame == 1 then
            xgc.add(me, "render.material")
            assert(set_material_asset(ctx, me, "Assets/added.mat") == nil)
            assert(material_asset(ctx, me) == "Assets/added.mat")
        elseif frame == 2 then
            assert(material_asset(ctx, me) == "Assets/added.mat")
        end
    elseif name == "empty_only" then
        if frame == 1 then
            assert(set_material_asset(ctx, me, "") == nil)
            assert(material_asset(ctx, me) == "")
        end
    end
    local missing = 99999
    assert(material_asset(ctx, missing) == "")
    assert(set_material_asset(ctx, missing, "Assets/x.mat") == nil)
    assert(set_material(ctx, missing, 1, 1, 1, 1, 0, 0.5) == nil)
    assert(clear_material(ctx, missing) == nil)
    assert(material_asset(ctx, -1) == "")
end
"#,
    );
    let mut world = World::new();
    let mut spawn = |name: &str, material: Option<Material>| {
        if let Some(material) = material {
            world.spawn((
                Name {
                    value: name.to_string(),
                },
                material,
                Script {
                    paths: vec!["material.lua".into()],
                },
            ));
        } else {
            world.spawn((
                Name {
                    value: name.to_string(),
                },
                Script {
                    paths: vec!["material.lua".into()],
                },
            ));
        }
    };
    spawn(
        "existing",
        Some(Material {
            base_color: [0.2, 0.4, 0.6, 1.0],
            metallic: 0.3,
            metallic_override: true,
            roughness: 0.7,
            roughness_override: true,
            asset: "Assets/a.mat".into(),
        }),
    );
    spawn("plain", None);
    spawn("nan", None);
    spawn(
        "asset_only",
        Some(Material {
            asset: "Assets/old.mat".into(),
            ..Default::default()
        }),
    );
    spawn("added", None);
    spawn("empty_only", None);

    let mut runtime = ScriptRuntime::new(&dir);
    for _ in 0..3 {
        runtime.run_frame(&mut world, 1.0 / 60.0);
        assert!(runtime.take_error().is_none(), "脚本报错");
    }

    let existing = id_of(&world, "existing");
    assert!(
        material(&world, existing).is_none(),
        "清空资产且无覆盖后组件应移除"
    );
    let plain = id_of(&world, "plain");
    let m = material(&world, plain).expect("plain 应已补上材质组件");
    assert_eq!(m.base_color, [1.0, 2.0, -1.0, 1.0]);
    assert_eq!(m.metallic, 0.0);
    assert!(m.metallic_override);
    assert_eq!(m.roughness, 1.0);
    assert!(m.roughness_override);
    assert_eq!(m.asset, "Assets/plain.mat");

    let nan = id_of(&world, "nan");
    let m = material(&world, nan).expect("nan 应已补上材质组件");
    assert_eq!(m.base_color, [1.0; 4]);
    assert_eq!(m.metallic, 0.0);
    assert!(m.metallic_override);
    assert_eq!(m.roughness, 0.5);
    assert!(m.roughness_override);

    assert!(
        material(&world, id_of(&world, "asset_only")).is_none(),
        "asset-only 清空资产后应移除组件"
    );
    let added = id_of(&world, "added");
    let m = material(&world, added).expect("asset_only 之外的 added 应保留材质");
    assert_eq!(m.asset, "Assets/added.mat");
    assert!(!m.metallic_override);
    assert!(!m.roughness_override);
    assert!(
        material(&world, id_of(&world, "empty_only")).is_none(),
        "空资产写空不应创建材质组件"
    );

    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn material_api_clear_keeps_asset_and_explicit_empty_asset_removes_component() {
    let dir = temp_dir("clear");
    write_script(
        &dir,
        r#"local frame = 0
function update(ctx)
    frame = frame + 1
    local me = self_id(ctx)
    if frame == 1 then
        assert(clear_material(ctx, me) == nil)
        assert(material_asset(ctx, me) == "Assets/keep.mat")
    elseif frame == 2 then
        assert(material_asset(ctx, me) == "Assets/keep.mat")
        assert(set_material_asset(ctx, me, "") == nil)
        assert(material_asset(ctx, me) == "")
    end
end
"#,
    );
    let mut world = World::new();
    world.spawn((
        Name {
            value: "keep".into(),
        },
        Material {
            base_color: [0.5, 0.5, 0.5, 1.0],
            metallic: 0.8,
            metallic_override: true,
            roughness: 0.1,
            roughness_override: true,
            asset: "Assets/keep.mat".into(),
        },
        Script {
            paths: vec!["material.lua".into()],
        },
    ));
    let mut runtime = ScriptRuntime::new(&dir);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    assert!(runtime.take_error().is_none());
    let id = id_of(&world, "keep");
    let m = material(&world, id).expect("清覆盖后仍有资产，组件必须保留");
    assert_eq!(m.asset, "Assets/keep.mat");
    assert_eq!(m.base_color, [1.0; 4]);
    assert_eq!(m.metallic, 0.0);
    assert!(!m.metallic_override);
    assert_eq!(m.roughness, 0.5);
    assert!(!m.roughness_override);
    runtime.run_frame(&mut world, 1.0 / 60.0);
    assert!(runtime.take_error().is_none());
    assert!(material(&world, id).is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}
