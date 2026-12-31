//! 真实原生插件的固定步、场景代际和编辑事务，窗口只负责产生相应输入。
use crate::EditorState;
use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};
use xgc_base::EntityId;
use xgc_host::native::NativePluginTrust;
use xgc_reflect::Value;
use xgc_sim::{InputState, KeyCode};
use xgc_store::NativePluginGrant;
pub(crate) const SCENE: &str = "scenes/components.json";
pub(crate) const SPINNER: EntityId = EntityId::from_raw(8);
pub(crate) const BOBBER: EntityId = EntityId::from_raw(9);
pub(crate) const LUA_SPINNER: EntityId = EntityId::from_raw(10);
const STEPS: usize = 300;
const ENTITIES: usize = 4;
const FINAL_HASH: u64 = 0x24cb_b54f_b1a0_9fc6;
const TRACE_HEADER: &str =
    "step\tgeneration\tscene\tentities\tworld_hash\tpcm_samples\tpcm_nonzero\tpcm_hash";

pub(crate) fn env_path(key: &str) -> PathBuf {
    std::env::var_os(key)
        .unwrap_or_else(|| panic!("请设置 {key}"))
        .into()
}

pub(crate) fn fixture_grants() -> [NativePluginGrant; 1] {
    [std::env::var("XGC_EDITOR_PLUGIN_TRUST")
        .expect("请显式设置可信样例的 XGC_EDITOR_PLUGIN_TRUST")
        .parse()
        .expect("授权格式为 DLL_SHA256:METADATA_SHA256")]
}

pub(crate) fn fixture_trust(grants: &[NativePluginGrant; 1]) -> NativePluginTrust<'_> {
    // SAFETY: 忽略测试由验收启动者显式运行，启动者须信任样例 DLL、依赖、ABI 和路径命名空间。
    // 授权只来自启动者提供的样例摘要对，不从项目声明、盘上 DLL 或 Player 轨迹生成。
    unsafe { NativePluginTrust::from_explicit_grants(grants) }
}

pub(crate) fn player_hashes(path: &Path, switch: bool) -> Vec<u64> {
    let content = fs::read_to_string(path)
        .unwrap_or_else(|err| panic!("无法读取 Player 轨迹 {}：{err}", path.display()));
    let mut lines = content.lines();
    assert_eq!(lines.next(), Some(TRACE_HEADER));
    let scene = format!("{SCENE:?}");
    let hashes: Vec<_> = lines
        .enumerate()
        .map(|(index, line)| {
            let step = index + 1;
            let mut fields = line.split('\t');
            assert_eq!(fields.next().and_then(|s| s.parse().ok()), Some(step));
            assert_eq!(
                fields.next(),
                Some(if switch && step > 1 { "1" } else { "0" }),
                "Player 第 {step} 步代际不符"
            );
            assert_eq!(fields.next(), Some(scene.as_str()), "Player 第 {step} 步");
            assert_eq!(fields.next().and_then(|s| s.parse().ok()), Some(ENTITIES));
            let hash = fields.next().expect("缺少 world_hash 列");
            assert_eq!(hash.len(), 16, "Player 第 {step} 步哈希格式不符");
            assert_eq!(fields.count(), 3, "Player 第 {step} 步列数不符");
            u64::from_str_radix(hash, 16).expect("world_hash 必须是十六进制")
        })
        .collect();
    if switch {
        assert_eq!(
            hashes,
            [
                0xb121_9076_b1a0_9fc6,
                0x0a70_5e8f_b1a0_9fc6,
                0xb121_9076_b1a0_9fc6
            ]
        );
    } else {
        assert_eq!(hashes.len(), STEPS);
        assert_eq!(hashes.last(), Some(&FINAL_HASH));
    }
    hashes
}

pub(crate) type ProjectFiles = BTreeMap<PathBuf, (Vec<u8>, SystemTime)>;

pub(crate) fn project_files(root: &Path) -> ProjectFiles {
    fn visit(root: &Path, dir: &Path, files: &mut ProjectFiles) {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let kind = entry.file_type().unwrap();
            if kind.is_dir() {
                visit(root, &path, files);
            } else {
                assert!(kind.is_file(), "样例应只含目录和普通文件：{path:?}");
                files.insert(
                    path.strip_prefix(root).unwrap().to_owned(),
                    (
                        fs::read(&path).unwrap(),
                        entry.metadata().unwrap().modified().unwrap(),
                    ),
                );
            }
        }
    }
    let mut files = BTreeMap::new();
    visit(root, root, &mut files);
    files
}

pub(crate) fn assert_project_unchanged(root: &Path, before: &ProjectFiles) {
    let after = project_files(root);
    assert_eq!(
        before.keys().collect::<Vec<_>>(),
        after.keys().collect::<Vec<_>>(),
        "Play 不能新增或删除项目文件"
    );
    for (path, (bytes, modified)) in before {
        let (after_bytes, after_modified) = &after[path];
        assert!(bytes == after_bytes, "文件字节改变：{path:?}");
        assert_eq!(modified, after_modified, "文件修改时间改变：{path:?}");
    }
}

pub(crate) fn fixed_step() -> Duration {
    Duration::from_secs_f32(1.0 / 60.0)
}

pub(crate) fn assert_sample_step(state: &EditorState, host: &str, step: usize, expected: u64) {
    assert_eq!(
        state.world().state_hash(),
        expected,
        "{host} 第 {step} 步与 Player 不同"
    );
    assert_eq!(state.world().len(), ENTITIES, "{host} 第 {step} 步");
    assert_eq!(state.script_entity_count(), 1, "{host} 第 {step} 步");
    let runner = &state.play.as_ref().unwrap().runner;
    assert_eq!(runner.current_scene().as_deref(), Some(SCENE));
    assert_eq!(runner.scene_generation(), 0, "{host} 第 {step} 步");
}

/// 留下真实的可撤销编辑，同时让草稿内容与独立 Player 输入一致。
pub(crate) fn edit_and_restore(state: &mut EditorState) -> (u32, Value, xgc_world::WorldData) {
    let original_hash = state.world().state_hash();
    let bobber = state
        .inspector()
        .into_iter()
        .find(|row| row.name == "behaviors.bobber")
        .expect("未授权的编辑态也应能读取 Bobber 描述");
    let amplitude = bobber
        .fields
        .into_iter()
        .find(|row| row.schema.name == "amplitude")
        .expect("Bobber 描述缺少 amplitude")
        .value;
    let changed = Value::F64(0.25);
    assert_ne!(amplitude, changed);
    for value in [changed.clone(), amplitude] {
        state
            .edit_field(BOBBER, bobber.id, "amplitude", value)
            .unwrap();
    }
    // 两次作者编辑留下真正的撤销记录，但运行值恢复为 Player 基准的输入。
    let draft = state.world().world_data();
    assert!(state.is_dirty());
    assert!(state.can_undo());
    assert_eq!(state.world().state_hash(), original_hash);
    (bobber.id, changed, draft)
}

#[test]
#[ignore = "需要明确授权的本地行为插件和独立 Player 的 300 步轨迹"]
fn native_plugin_editor_play_matches_player() {
    let root = env_path("XGC_EDITOR_PLUGIN_SAMPLE");
    let hashes = player_hashes(&env_path("XGC_EDITOR_PLUGIN_TRACE"), false);
    let mut state = EditorState::open(root.join(SCENE)).unwrap();
    let files = project_files(&root);
    let path = state.path().unwrap().to_owned();

    // 连续运行和带暂停的脏草稿各走一轮，防止单步掩盖连续计时回归。
    let grants = fixture_grants();
    let fixed = fixed_step();
    let clean = state.world().world_data();
    state.play(fixture_trust(&grants)).unwrap();
    for (index, &hash) in hashes.iter().enumerate() {
        assert_eq!(
            state.advance_play(fixed),
            Ok(Some(fixed)),
            "连续第 {} 步",
            index + 1
        );
        assert_sample_step(&state, "连续", index + 1, hash);
    }
    state.stop();
    assert_eq!(state.world().world_data(), clean);
    assert!(!state.is_dirty() && !state.can_undo());
    assert_project_unchanged(&root, &files);

    state.select(Some(BOBBER));
    state.toggle_inspector_pin();
    let (component, changed, draft) = edit_and_restore(&mut state);
    assert!(state.play(Default::default()).is_err());
    assert!(!state.is_playing() && state.world().world_data() == draft);
    state.play(fixture_trust(&grants)).unwrap();
    let spinner = state.entity_rotation(SPINNER).unwrap();
    let bobber = state.entity_position(BOBBER).unwrap()[1];
    let lua = state.entity_rotation(LUA_SPINNER).unwrap();
    for (index, hash) in hashes.into_iter().enumerate() {
        if index == 1 {
            state.pause();
            let paused = state.world().world_data();
            assert!(state.save().is_err());
            assert!(state.save_as(root.join("blocked.json")).is_err());
            assert_eq!(state.advance_play(Duration::from_secs(10)), Ok(None));
            assert_eq!(state.world().world_data(), paused);
            assert!(state.step().unwrap().is_some());
            assert!(state.is_paused());
            state.resume();
            assert_eq!(state.advance_play(Duration::ZERO), Ok(Some(fixed)));
        } else {
            assert_eq!(
                state.advance_play(fixed),
                Ok(Some(fixed)),
                "第 {} 步",
                index + 1
            );
        }
        assert_sample_step(&state, "EditorState", index + 1, hash);
        if index == 0 {
            assert_ne!(state.entity_rotation(SPINNER).unwrap(), spinner);
            assert!(state.entity_position(BOBBER).unwrap()[1] > bobber);
            assert_ne!(state.entity_rotation(LUA_SPINNER).unwrap(), lua);
        }
    }
    state.select(Some(SPINNER));
    state.stop();
    assert_eq!(state.world().world_data(), draft);
    assert_eq!(state.path(), Some(path.as_path()));
    assert_eq!(state.selected(), Some(BOBBER));
    assert_eq!(state.inspector_pin(), Some(BOBBER));
    assert!(state.is_dirty() && state.undo().unwrap());
    assert_eq!(
        state
            .world()
            .get_field(BOBBER, xgc_world::ComponentId(component), "amplitude"),
        Some(changed)
    );
    assert!(state.redo().unwrap());
    assert_eq!(state.world().world_data(), draft);
    assert_project_unchanged(&root, &files);
}

#[test]
#[ignore = "需要带坏关及同场景重开输入的真实 Windows 样例 DLL；用外部日志核对 Start/Destroy"]
fn native_plugin_editor_play_scene_transition() {
    let root = env_path("XGC_EDITOR_PLUGIN_TRANSITION");
    let hashes = player_hashes(&env_path("XGC_EDITOR_PLUGIN_TRANSITION_TRACE"), true);
    // 项目清单的默认入口并不是 components，必须从已登记的世界文件打开。
    let mut editor = EditorState::open(root.join(SCENE)).unwrap();
    let files = project_files(&root);
    let author_path = editor.path().unwrap().to_owned();
    let draft = editor.world().world_data();
    let bobber = EntityId::from_raw(9);
    editor.select(Some(bobber));
    let grants = fixture_grants();
    editor.play(fixture_trust(&grants)).unwrap();
    assert_eq!(editor.selected(), Some(bobber));
    let fixed = fixed_step();

    // 首步读坏关、第二步重新进入当前关、第三步恢复更新。暂停 Step 会丢弃输入边沿。
    for (index, (key, generation, selection)) in [
        (Some(KeyCode::KeyE), 0, Some(bobber)),
        (Some(KeyCode::KeyR), 1, None),
        (None, 1, None),
    ]
    .into_iter()
    .enumerate()
    {
        editor.apply_input(&InputState {
            keys: key.into_iter().collect(),
            ..Default::default()
        });
        let step = index + 1;
        assert_eq!(
            editor.advance_play(fixed),
            Ok(Some(fixed)),
            "切关第 {step} 步"
        );
        assert_eq!(
            editor.play_scene_generation(),
            Some(generation),
            "第 {step} 步代际"
        );
        assert_eq!(editor.selected(), selection, "第 {step} 步选择");
        assert_eq!(
            editor.path(),
            Some(author_path.as_path()),
            "第 {step} 步作者路径"
        );
        assert_eq!(
            editor
                .play
                .as_ref()
                .unwrap()
                .runner
                .current_scene()
                .as_deref(),
            Some(SCENE)
        );
        if step == 1 {
            assert!(
                editor.play_log.entries.iter().any(|(at, issue)| *at == 1
                    && issue.kind == crate::play_log::Kind::Runtime
                    && issue.scene == SCENE
                    && issue.message.contains("scenes/character.json")),
                "必须证明确实尝试了坏关"
            );
        }
        assert_eq!(
            editor.world().state_hash(),
            hashes[index],
            "第 {step} 步运行状态"
        );
    }
    assert_eq!(editor.script_entity_count(), 1);
    assert_eq!(editor.world().len(), ENTITIES);
    editor.stop();
    assert_eq!(editor.world().world_data(), draft);
    assert_eq!(editor.selected(), Some(bobber));
    assert_project_unchanged(&root, &files);
}
