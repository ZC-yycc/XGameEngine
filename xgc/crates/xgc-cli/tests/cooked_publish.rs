use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};

use xgc_store::{save_prefab, save_world, PrefabDefinition};
use xgc_world::{Component, PrefabFieldOverride, PrefabInstance, Script, Transform, Value, World};

const MARKER: &str = ".xgc-pack-transaction";
const PREVIOUS: &str = ".xgc-pack-previous-cooked";
const LOCK: &str = ".xgc-pack.lock";

#[test]
fn a_failed_repack_keeps_the_previous_package_runnable() {
    let fixture = Fixture::new();
    let scene = fixture.scene();
    let source = fixture.source();
    let cooked = fixture.cooked();
    fs::write(source.join("Scripts/a.lua"), first_script(1)).unwrap();
    save_scene(&scene, &["Scripts/a.lua"]);
    success(fixture.pack(&cooked));
    let before = success(cooked_run(&cooked));
    let bytes = package_bytes(&cooked);

    // 新资产会占用世界输出目录，旧包必须保持可运行。
    fs::write(source.join("Scripts/a.lua"), first_script(2)).unwrap();
    fs::create_dir(source.join("Worlds")).unwrap();
    fs::write(source.join("Worlds/b.lua"), first_script(3)).unwrap();
    save_scene(&scene, &["Scripts/a.lua", "Worlds/b.lua"]);
    let failed = fixture.pack(&cooked);
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    assert!(String::from_utf8_lossy(&failed.stderr).contains("Worlds/b.lua"));
    assert_eq!(success(cooked_run(&cooked)), before);
    assert_eq!(package_bytes(&cooked), bytes);
}

#[test]
fn repeats_publish_and_serializes_concurrent_releases() {
    let fixture = Fixture::new();
    let build = fixture.source().join("Build");
    let cooked = build.join("cooked");
    fixture.set_source(1);
    assert_eq!(
        success(fixture.pack(&cooked)).trim_end(),
        format!(
            "pack: 2 个文件（含 1 个 XGCB 世界） -> {}",
            cooked.display()
        )
    );
    let bytes = package_bytes(&cooked);
    let before = success(cooked_run(&cooked));
    assert!(build.join(LOCK).is_file());

    let spawn = || {
        fixture
            .pack_command(&cooked)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let first = spawn();
    let second = spawn();
    success(first.wait_with_output().unwrap());
    success(second.wait_with_output().unwrap());
    assert_eq!(package_bytes(&cooked), bytes);
    assert_eq!(success(cooked_run(&cooked)), before);
    check_transaction_is_clean(&cooked);

    fixture.set_source(2);
    success(fixture.pack(&cooked));
    assert_ne!(success(cooked_run(&cooked)), before);
    check_transaction_is_clean(&cooked);
}

#[test]
fn recovers_reserved_boundaries_before_a_failed_new_pack() {
    let fixture = Fixture::new();
    let cooked = fixture.cooked();
    let previous = fixture.0.join(PREVIOUS);
    let staged_new = fixture.0.join("next");
    let unrelated_staging = fixture.0.join(".xgc-pack-staging-7-0");
    fs::create_dir(&unrelated_staging).unwrap();
    fs::write(unrelated_staging.join("keep.txt"), b"unowned").unwrap();
    let stranded_staging = fixture.0.join(".xgc-pack-staging-8-0");
    fs::create_dir_all(stranded_staging.join(MARKER)).unwrap();
    fs::write(stranded_staging.join("package-fragment"), b"partial").unwrap();

    fixture.set_source(1);
    success(fixture.pack(&cooked));
    let old = success(cooked_run(&cooked));
    let (source, scene) = (fixture.source(), fixture.scene());
    fs::write(source.join("Scripts/a.lua"), first_script(2)).unwrap();
    success(fixture.pack(&staged_new));
    let new = success(cooked_run(&staged_new));
    assert_ne!(old, new);
    fs::write(&scene, "{broken:").unwrap();

    fs::create_dir(cooked.join(MARKER)).unwrap();
    assert_eq!(fixture.pack(&cooked).status.code(), Some(2));
    assert_eq!(success(cooked_run(&cooked)), old);
    assert!(!cooked.join(MARKER).exists());

    fs::create_dir(cooked.join(MARKER)).unwrap();
    fs::rename(&cooked, &previous).unwrap();
    fs::remove_file(&scene).unwrap();
    let missing = fixture.pack(&cooked);
    assert_eq!(missing.status.code(), Some(2));
    assert!(String::from_utf8_lossy(&missing.stderr).contains("读取世界失败"));
    assert_eq!(success(cooked_run(&cooked)), old);
    assert!(!previous.exists());
    assert!(!cooked.join(MARKER).exists());

    fs::create_dir(cooked.join(MARKER)).unwrap();
    fs::rename(&cooked, &previous).unwrap();
    fs::rename(&staged_new, &cooked).unwrap();
    assert_eq!(fixture.pack(&cooked).status.code(), Some(2));
    assert_eq!(success(cooked_run(&cooked)), new);
    assert!(!previous.exists());
    assert_eq!(
        fs::read(unrelated_staging.join("keep.txt")).unwrap(),
        b"unowned"
    );
    assert_eq!(
        fs::read(stranded_staging.join("package-fragment")).unwrap(),
        b"partial"
    );
}

#[test]
fn refuses_to_replace_source_or_unowned_content() {
    let fixture = Fixture::new();
    let source = fixture.source();
    let cooked = fixture.cooked();
    fixture.set_source(1);
    success(fixture.pack(&cooked));
    let package = package_bytes(&cooked);
    let source_bytes = fs::read(fixture.scene()).unwrap();
    for out in [&source, &fixture.0, &source.join("Scripts")] {
        assert_eq!(fixture.pack(out).status.code(), Some(1));
    }
    assert_eq!(fs::read(fixture.scene()).unwrap(), source_bytes);
    assert_eq!(
        fs::read_to_string(source.join("Scripts/a.lua")).unwrap(),
        first_script(1)
    );

    let previous = fixture.0.join(PREVIOUS);
    fs::create_dir(&previous).unwrap();
    fs::write(previous.join("keep.txt"), b"untouched").unwrap();
    assert_eq!(fixture.pack(&cooked).status.code(), Some(1));
    assert_eq!(fs::read(previous.join("keep.txt")).unwrap(), b"untouched");
    assert_eq!(package_bytes(&cooked), package);

    fs::create_dir(previous.join(MARKER)).unwrap();
    fs::write(
        previous.join(MARKER).join("keep.txt"),
        b"not an empty marker",
    )
    .unwrap();
    assert_eq!(fixture.pack(&cooked).status.code(), Some(1));
    assert_eq!(
        fs::read(previous.join(MARKER).join("keep.txt")).unwrap(),
        b"not an empty marker"
    );

    let other = fixture.0.join("other-package");
    success(fixture.pack(&other));
    fs::write(other.join("notes.txt"), b"keep in place").unwrap();
    assert_eq!(fixture.pack(&other).status.code(), Some(1));
    assert_eq!(fs::read(other.join("notes.txt")).unwrap(), b"keep in place");
    assert_eq!(package_bytes(&other), package);

    let world_inside_output = other.join("user-scene.json");
    save_scene(&world_inside_output, &["Scripts/a.lua"]);
    let rejected = xgc()
        .arg("pack")
        .args([&world_inside_output, &source, &other])
        .output()
        .unwrap();
    assert_eq!(rejected.status.code(), Some(1));
    assert!(String::from_utf8_lossy(&rejected.stderr).contains("发布路径覆盖源项目或世界"));
    assert!(world_inside_output.is_file());
}

#[test]
fn a_failed_transitive_prefab_read_keeps_the_previous_package() {
    const PARENT: &str = "Prefabs/parent.prefab.json";
    const PARENT_META: &str = "Prefabs/parent.prefab.json.meta";
    const CHILD: &str = "Prefabs/Nested/child.prefab.json";
    const CHILD_META: &str = "Prefabs/Nested/child.prefab.json.meta";
    const UNUSED: &str = "Prefabs/unreferenced.prefab.json";
    const CHILD_SCRIPT: &str = "Scripts/prefab.lua";
    let fixture = Fixture::new();
    let source = fixture.source();
    let cooked = fixture.cooked();
    fs::create_dir_all(source.join("Prefabs/Nested")).unwrap();

    fs::write(source.join(UNUSED), b"{ broken").unwrap();
    fs::write(source.join(CHILD_SCRIPT), "return 1").unwrap();
    fs::write(source.join("Scripts/a.lua"), first_script(1)).unwrap();

    let id = xgc_base::EntityId::from_raw;
    let parent_path = PARENT;
    let child_path = CHILD;
    let base_path = "Prefabs/base.prefab.json";
    let mut base = World::new();
    base.reserve_entity_ids(1);
    base.spawn((xgc_world::Transform::default(),));
    save_prefab(
        &source.join(base_path),
        &PrefabDefinition::Flat {
            world: base.world_data(),
        },
    )
    .unwrap();
    let root_guid = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    let parent_guid = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    let nested_guid = "cccccccccccccccccccccccccccccccc";
    for (file, guid) in [
        (base_path, root_guid),
        (parent_path, parent_guid),
        (child_path, nested_guid),
    ] {
        fs::write(
            source.join(format!("{file}.meta")),
            format!("(guid: {guid:?})"),
        )
        .unwrap();
    }
    save_prefab(
        &source.join(parent_path),
        &PrefabDefinition::Variant {
            base: format!("guid://{root_guid}"),
            structure: vec![xgc_store::PrefabOp::Mount {
                nested: xgc_store::NestedPrefab {
                    guid: format!("guid://{nested_guid}"),
                    parent: id(1),
                    members: vec![(id(2), id(5))],
                },
            }],
            overrides: vec![],
        },
    )
    .unwrap();
    let mut child = World::new();
    child.reserve_entity_ids(2);
    child.spawn((
        Script {
            paths: vec![CHILD_SCRIPT.into()],
        },
        Transform::default(),
    ));
    save_prefab(
        &source.join(CHILD),
        &PrefabDefinition::Flat {
            world: child.world_data(),
        },
    )
    .unwrap();
    let mut scene = World::new();
    scene.spawn((
        PrefabInstance {
            source: format!("guid://{parent_guid}"),
            source_id: 1,
            root: true,
        },
        Script {
            paths: vec!["Scripts/a.lua".into()],
        },
        Transform::default(),
    ));
    save_world(&fixture.scene(), &scene.world_data()).unwrap();

    success(fixture.pack(&cooked));
    assert!(!cooked.join(UNUSED).exists());
    let before_run = success(cooked_run(&cooked));
    let before = package_bytes(&cooked);
    let prefab_files = [PARENT, PARENT_META, CHILD, CHILD_META, CHILD_SCRIPT];
    let installed = || prefab_files.map(|path| fs::read(cooked.join(path)).unwrap());
    let before_prefabs = installed();
    assert_eq!(
        before_prefabs,
        prefab_files.map(|path| fs::read(source.join(path)).unwrap())
    );

    // 这个预制体只能沿着场景 → 父预制体 → 子预制体找到。子预制体独占脚本依赖。
    fs::write(source.join(CHILD), b"{ broken").unwrap();
    fs::write(source.join("Scripts/a.lua"), first_script(2)).unwrap();
    assert_prefab_read_error(fixture.pack(&cooked), "child.prefab.json");
    assert_eq!(success(cooked_run(&cooked)), before_run);
    assert_eq!(package_bytes(&cooked), before);
    assert_eq!(installed(), before_prefabs);
    check_transaction_is_clean(&cooked);
}

#[test]
fn an_unreadable_prefab_leaves_previous_cooked_assets_unchanged() {
    let fixture = Fixture::new();
    let source = fixture.source();
    let cooked = fixture.cooked();
    fs::create_dir_all(source.join("Prefabs")).unwrap();
    let prefab = "Prefabs/plain.prefab.json";
    let script = "Scripts/a.lua";
    let mut template = World::new();
    template.spawn((Transform::default(),));
    save_prefab(
        &source.join(prefab),
        &PrefabDefinition::Flat {
            world: template.world_data(),
        },
    )
    .unwrap();
    fs::write(source.join(script), "return 1").unwrap();
    let cook = || xgc().arg("cook").args([&source, &cooked]).output().unwrap();
    success(cook());
    let cooked_files = ["cook.json", prefab, script];
    let installed = || cooked_files.map(|path| fs::read(cooked.join(path)).unwrap());
    let before = installed();
    fs::write(source.join(prefab), b"{ broken").unwrap();
    fs::write(source.join(script), "return 2").unwrap();

    assert_prefab_read_error(cook(), "plain.prefab.json");
    assert_eq!(installed(), before);
    xgc_asset::verify_manifest(&cooked).unwrap();
}

#[test]
fn pack_and_cook_read_the_same_variant_chain_before_publishing() {
    const BASE: &str = "Prefabs/base.PREFAB.JSON";
    const MIDDLE: &str = "Prefabs/middle.prefab.json";
    const LEAF: &str = "Prefabs/leaf.prefab.json";
    const BASE_GUID: &str = "11111111111111111111111111111111";
    const MIDDLE_GUID: &str = "22222222222222222222222222222222";
    const LEAF_GUID: &str = "33333333333333333333333333333333";
    const SCRIPT: &str = "Scripts/base.lua";

    let fixture = Fixture::new();
    let source = fixture.source();
    let packed = fixture.cooked();
    let cooked = fixture.0.join("assets-only");
    fs::create_dir_all(source.join("Prefabs")).unwrap();
    for (prefab, guid) in [(BASE, BASE_GUID), (MIDDLE, MIDDLE_GUID), (LEAF, LEAF_GUID)] {
        fs::write(
            source.join(format!("{prefab}.meta")),
            format!("(guid: \"{guid}\")"),
        )
        .unwrap();
    }
    fs::write(source.join(SCRIPT), first_script(3)).unwrap();
    fs::write(source.join("Scripts/a.lua"), first_script(1)).unwrap();
    let mut base = World::new();
    base.reserve_entity_ids(10);
    let base_key = base.spawn((
        Script {
            paths: vec![SCRIPT.into()],
        },
        Transform::default(),
    ));
    let source_id = base.entity(base_key).unwrap();
    save_prefab(
        &source.join(BASE),
        &PrefabDefinition::Flat {
            world: base.world_data(),
        },
    )
    .unwrap();
    let variant = |base: &str, x| PrefabDefinition::Variant {
        structure: vec![],
        base: format!("guid://{base}"),
        overrides: vec![PrefabFieldOverride {
            source_id,
            component: Transform::ID,
            field_path: "position".into(),
            value: Value::Vec3([x, 0.0, 0.0]),
        }],
    };
    save_prefab(&source.join(MIDDLE), &variant(BASE_GUID, 1.0)).unwrap();
    save_prefab(&source.join(LEAF), &variant(MIDDLE_GUID, 2.0)).unwrap();
    let mut scene = World::new();
    scene.spawn((
        PrefabInstance {
            source: format!("guid://{LEAF_GUID}"),
            source_id: source_id.raw(),
            root: true,
        },
        Script {
            paths: vec!["Scripts/a.lua".into()],
        },
        Transform::default(),
    ));
    save_world(&fixture.scene(), &scene.world_data()).unwrap();

    let cook = || xgc().arg("cook").args([&source, &cooked]).output().unwrap();
    success(fixture.pack(&packed));
    success(cook());
    let files = [BASE, MIDDLE, LEAF, SCRIPT].map(str::to_owned);
    let files: Vec<_> = files
        .into_iter()
        .chain([BASE, MIDDLE, LEAF].map(|path| format!("{path}.meta")))
        .collect();
    let read_assets = |root: &Path| {
        files
            .iter()
            .map(|file| fs::read(root.join(file)).unwrap())
            .collect::<Vec<_>>()
    };
    let before = read_assets(&source);
    assert_eq!(read_assets(&packed), before);
    assert_eq!(read_assets(&cooked), before);
    let packed_world = success(cooked_run(&packed));
    let packed_bytes = package_bytes(&packed);
    let cooked_manifest = fs::read(cooked.join("cook.json")).unwrap();

    save_prefab(&source.join(MIDDLE), &variant(LEAF_GUID, 1.0)).unwrap();
    for failed in [fixture.pack(&packed), cook()] {
        assert_eq!(failed.status.code(), Some(1), "{failed:?}");
        let error = String::from_utf8_lossy(&failed.stderr);
        assert!(
            error.contains("循环") && error.contains(".prefab.json"),
            "{error}"
        );
    }
    assert_eq!(read_assets(&packed), before);
    assert_eq!(read_assets(&cooked), before);
    assert_eq!(package_bytes(&packed), packed_bytes);
    assert_eq!(success(cooked_run(&packed)), packed_world);
    assert_eq!(fs::read(cooked.join("cook.json")).unwrap(), cooked_manifest);
    check_transaction_is_clean(&packed);
}

#[test]
fn script_audio_reference_is_packed_with_the_world() {
    let fixture = Fixture::new();
    let source = fixture.source();
    let cooked = fixture.cooked();
    fs::create_dir_all(source.join("Resources/Audio")).unwrap();
    let wav = tone_wav();
    fs::write(source.join("Resources/Audio/bell.wav"), &wav).unwrap();
    fs::write(
        source.join("Scripts/a.lua"),
        "function update(ctx) play_sound(ctx, \"Resources/Audio/bell.wav\", 0.8, 1.0) end",
    )
    .unwrap();
    save_scene(&fixture.scene(), &["Scripts/a.lua"]);

    let packed = success(fixture.pack(&cooked));
    assert_eq!(
        packed.trim_end(),
        format!(
            "pack: 3 个文件（含 1 个 XGCB 世界） -> {}",
            cooked.display()
        )
    );
    assert_eq!(
        fs::read(cooked.join("Resources/Audio/bell.wav")).unwrap(),
        wav
    );
    assert!(fs::read_to_string(cooked.join("cook.json"))
        .unwrap()
        .contains("Resources/Audio/bell.wav"));
    let run = cooked_run(&cooked);
    assert!(run.status.success(), "{run:?}");
}

#[test]
fn packed_scene_and_lua_audio_reach_different_mixer_frames() {
    // 世界哈希不含混音。首步只有场景自动播放，第二步只有 Lua 路径触发的声音。
    use xgc_host::{CookedSession, ScriptedRunner, AUDIO_SAMPLE_RATE};
    let fixture = Fixture::new();
    let root = fixture.source();
    let package = fixture.cooked();
    fs::create_dir_all(root.join("Resources/Audio")).unwrap();
    let write = |file: &str, value| {
        let path = root.join("Resources/Audio").join(file);
        xgc_sim::write_wav_mono(&path, AUDIO_SAMPLE_RATE, &[value; 800]).unwrap();
        xgc_sim::load_wav(&path).unwrap().samples
    };
    let scene_sound = write("Scene.wav", 0.25);
    let lua_sound = write("Script.wav", -0.5);
    write("Unused.wav", 0.75);
    fs::write(
        root.join("Scripts/a.lua"),
        "local n = 0\nfunction update(ctx) n = n+1; if n == 2 then play_sound(ctx, 'Resources/Audio/Script.wav', 1, 1) end end",
    ).unwrap();
    let mut world = World::new();
    world.spawn((
        Script {
            paths: vec!["Scripts/a.lua".into()],
        },
        xgc_world::AudioSource {
            clip: "Resources/Audio/Scene.wav".into(),
            spatial: false,
            autoplay: true,
            ..Default::default()
        },
    ));
    save_world(&fixture.scene(), &world.world_data()).unwrap();
    let check = |mut runner: ScriptedRunner| {
        for expected in [&scene_sound[..], &lua_sound[..], &[0.; 800]] {
            runner.step().unwrap();
            assert_eq!(runner.audio_samples(), expected);
        }
    };
    check(ScriptedRunner::with_assets(world, xgc_host::asset_paths(Some(&root), &[])).0);
    success(fixture.pack(&package));
    assert!(!package.join("Resources/Audio/Unused.wav").exists());
    fs::rename(&root, fixture.0.join("offline")).unwrap();
    let (session, scene) = CookedSession::open(&package, None, None).unwrap();
    let world = session.restore_world().unwrap();
    check(
        session
            .runner(
                world,
                scene,
                Default::default(),
                false,
                xgc_store::DataScope::Automation,
            )
            .unwrap()
            .0,
    );
}

#[test]
fn script_string_scan_only_follows_real_asset_references() {
    let fixture = Fixture::new();
    let source = fixture.source();
    let cooked = fixture.cooked();
    fs::create_dir_all(source.join("Resources/Audio")).unwrap();
    let wav = tone_wav();
    for name in ["bell.wav", "comment.wav", "disconnected.wav"] {
        fs::write(source.join("Resources/Audio").join(name), &wav).unwrap();
    }
    fs::write(source.join("Resources/notes.txt"), b"not an asset").unwrap();
    let script = r#"
-- play_sound(ctx, "Resources/Audio/comment.wav", 1.0, 1.0)
--[[ play_sound(ctx, "Resources/Audio/comment.wav", 1.0, 1.0) ]]
--[==[ play_sound(ctx, "Resources/Audio/comment.wav", 1.0, 1.0) ]==]
local label = "Harbor -- cast off"
local note = "Resources/notes.txt"
function update(ctx)
  play_sound(ctx, 'Resources/Audio/bell.wav', 0.8, 1.0)
  play_sound(ctx, "Resources/Audio/missing.wav", 0.8, 1.0)
  log(ctx, label)
  log(ctx, note)
end
"#;
    fs::write(source.join("Scripts/a.lua"), script).unwrap();
    save_scene(&fixture.scene(), &["Scripts/a.lua"]);

    let packed = success(fixture.pack(&cooked));
    assert_eq!(
        packed.trim_end(),
        format!(
            "pack: 3 个文件（含 1 个 XGCB 世界） -> {}",
            cooked.display()
        )
    );
    for absent in [
        "Resources/Audio/comment.wav",
        "Resources/Audio/disconnected.wav",
        "Resources/Audio/missing.wav",
        "Resources/notes.txt",
    ] {
        assert!(!cooked.join(absent).exists(), "{absent} 不应进包");
    }
    assert!(cooked.join("Resources/Audio/bell.wav").is_file());
    let run = cooked_run(&cooked);
    assert!(run.status.success(), "{run:?}");
}

#[test]
fn script_string_assets_expand_prefabs_and_transitive_scripts() {
    const PREFAB: &str = "Prefabs/crate.prefab.json";
    const PREFAB_META: &str = "Prefabs/crate.prefab.json.meta";
    const PREFAB_SCRIPT: &str = "Scripts/crate.lua";
    const PREFAB_AUDIO: &str = "Resources/Audio/beep.wav";
    const IMAGE: &str = "Resources/Images/panel.png";
    const MATERIAL: &str = "Resources/Materials/wood.mat";

    let fixture = Fixture::new();
    let source = fixture.source();
    let cooked = fixture.cooked();
    fs::create_dir_all(source.join("Resources/Audio")).unwrap();
    fs::create_dir_all(source.join("Resources/Images")).unwrap();
    fs::create_dir_all(source.join("Resources/Materials")).unwrap();
    fs::create_dir_all(source.join("Prefabs")).unwrap();
    fs::write(source.join(PREFAB_META), r#"(guid: "aabbccdd")"#).unwrap();
    let wav = tone_wav();
    fs::write(source.join(PREFAB_AUDIO), &wav).unwrap();
    fs::write(
        source.join(PREFAB_SCRIPT),
        "function update(ctx) play_sound(ctx, \"Resources/Audio/beep.wav\", 0.6, 1.0) end",
    )
    .unwrap();
    fs::write(source.join(IMAGE), b"existent image bytes").unwrap();
    fs::write(source.join(MATERIAL), b"(base_color: (0.6, 0.4, 0.2, 1.0))").unwrap();
    let mut prefab = World::new();
    prefab.spawn((
        Script {
            paths: vec![PREFAB_SCRIPT.into()],
        },
        Transform::default(),
    ));
    save_prefab(
        &source.join(PREFAB),
        &PrefabDefinition::Flat {
            world: prefab.world_data(),
        },
    )
    .unwrap();
    fs::write(
        source.join("Scripts/a.lua"),
        concat!(
            "function update(ctx)\n",
            "  spawn_prefab(ctx, \"Prefabs/crate.prefab.json\", 0, 0, 0)\n",
            "  ui_set_image(ctx, 1, \"Resources/Images/panel.png\")\n",
            "  set_material_asset(ctx, 1, \"Resources/Materials/wood.mat\")\n",
            "end\n",
        ),
    )
    .unwrap();
    save_scene(&fixture.scene(), &["Scripts/a.lua"]);

    let packed = success(fixture.pack(&cooked));
    assert_eq!(
        packed.trim_end(),
        format!(
            "pack: 8 个文件（含 1 个 XGCB 世界） -> {}",
            cooked.display()
        )
    );
    for expected in [
        PREFAB,
        PREFAB_META,
        PREFAB_SCRIPT,
        PREFAB_AUDIO,
        IMAGE,
        MATERIAL,
        "Scripts/a.lua",
        "Worlds/scene.xgcb",
    ] {
        assert!(cooked.join(expected).is_file(), "{expected} 应进包");
    }
    assert_eq!(fs::read(cooked.join(PREFAB_AUDIO)).unwrap(), wav);
    let manifest = fs::read_to_string(cooked.join("cook.json")).unwrap();
    assert!(manifest.contains(PREFAB_AUDIO), "{manifest}");
    assert!(manifest.contains(IMAGE), "{manifest}");
    assert!(manifest.contains(MATERIAL), "{manifest}");

    // 只留下两件成品。脚本运行时才生成的预制体、材质和声音不能偷偷重开源文件。
    let mut app = xgc_asset::game::GameLaunch {
        name: "Prefab".into(),
        version: "1.0.0".into(),
        diagnostics: false,
        icon: false,
        package: String::new(),
        index: String::new(),
        publisher: None,
        grants: vec![],
    };
    let dir = fixture.0.join("standalone");
    fs::create_dir(&dir).unwrap();
    xgc_asset::game::assemble(&cooked, &dir, &mut app, String::new(), None, |exe, _| {
        fs::write(exe, "test").map_err(|e| e.to_string())
    })
    .unwrap();
    fs::rename(source, fixture.0.join("offline")).unwrap();
    fs::rename(cooked, fixture.0.join("intermediate")).unwrap();
    let (session, scene) =
        xgc_host::CookedSession::open(&dir.join("Prefab.xgpak"), None, None).unwrap();
    let (mut runner, mut meshes, _) = session
        .runner(
            session.restore_world().unwrap(),
            scene,
            Default::default(),
            false,
            xgc_store::DataScope::Automation,
        )
        .unwrap();
    assert!(meshes.material(MATERIAL).unwrap().is_some());
    runner.step().unwrap();
    assert_eq!(runner.world().world_data().entities.len(), 2);
    runner.step().unwrap();
    assert!(runner.audio_samples().iter().any(|&s| s != 0.0));
    assert_eq!(fs::read_dir(&dir).unwrap().count(), 2);
}

fn assert_prefab_read_error(output: std::process::Output, file_name: &str) {
    assert_eq!(output.status.code(), Some(1), "{output:?}");
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(
        error.contains("读取预制体") && error.contains(file_name),
        "{error}"
    );
}

fn first_script(x: u32) -> String {
    format!("function update(ctx) set_pos(ctx, {x}, 0, 0) end")
}

/// 合法 WAV（48 kHz 单声道 PCM16，0.05 s 正弦）；音频加载不认占位字节。
fn tone_wav() -> Vec<u8> {
    let samples: Vec<i16> = (0..2400)
        .map(|i| ((i as f32 * 2.0 * std::f32::consts::PI * 440.0 / 48000.0).sin() * 12000.0) as i16)
        .collect();
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + data_len as usize);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVE");
    bytes.extend_from_slice(b"fmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&48000u32.to_le_bytes());
    bytes.extend_from_slice(&96000u32.to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        bytes.extend_from_slice(&sample.to_le_bytes());
    }
    bytes
}

fn save_scene(path: &Path, scripts: &[&str]) {
    let mut world = World::new();
    for path in scripts {
        world.spawn((
            Script {
                paths: vec![(*path).into()],
            },
            Transform::default(),
        ));
    }
    save_world(path, &world.world_data()).unwrap();
}

fn package_bytes(path: &Path) -> Vec<Vec<u8>> {
    ["cook.json", "Worlds/scene.xgcb", "Scripts/a.lua"]
        .map(|name| fs::read(path.join(name)).unwrap())
        .into()
}

fn xgc() -> Command {
    Command::new(env!("CARGO_BIN_EXE_xgc"))
}

fn cooked_run(path: &Path) -> std::process::Output {
    xgc().arg("run-cooked").arg(path).arg("1").output().unwrap()
}

fn success(output: std::process::Output) -> String {
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

struct Fixture(PathBuf);

impl Fixture {
    fn new() -> Self {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let dir = std::env::temp_dir().join(format!(
            "xgc-cooked-publish-{}-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        fs::create_dir(&dir).unwrap();
        let fixture = Self(dir);
        fs::create_dir_all(fixture.source().join("Scripts")).unwrap();
        fixture
    }

    fn source(&self) -> PathBuf {
        self.0.join("source")
    }

    fn scene(&self) -> PathBuf {
        self.source().join("scene.json")
    }

    fn cooked(&self) -> PathBuf {
        self.0.join("cooked")
    }

    fn pack_command(&self, out: &Path) -> Command {
        let mut command = xgc();
        command
            .arg("pack")
            .args([self.scene().as_path(), self.source().as_path(), out]);
        command
    }

    fn pack(&self, out: &Path) -> std::process::Output {
        self.pack_command(out).output().unwrap()
    }

    fn set_source(&self, position: u32) {
        fs::write(self.source().join("Scripts/a.lua"), first_script(position)).unwrap();
        save_scene(&self.scene(), &["Scripts/a.lua"]);
    }
}

fn check_transaction_is_clean(cooked: &Path) {
    assert!(!cooked.join(MARKER).exists());
    let parent = cooked.parent().unwrap();
    assert!(!parent.join(PREVIOUS).exists());
    assert!(fs::read_dir(parent).unwrap().all(|entry| !entry
        .unwrap()
        .file_name()
        .to_string_lossy()
        .starts_with(".xgc-pack-staging-")));
}

impl Drop for Fixture {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
