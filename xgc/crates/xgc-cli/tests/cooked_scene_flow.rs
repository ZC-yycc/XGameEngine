//! 用正常命令验证多场景组包、源项目移开后的运行和失败重打包。

#[path = "../../xgc-player/tests/support/scene_flow.rs"]
mod fixture;

use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

use fixture::{file_bytes, Fixture, Scene, A, B, C, FLOW_A, FLOW_MARKERS, SELECTED_B_MARKERS};
use serde_json::{json, Value};
use xgc_base::EntityId;
use xgc_store::{
    load_project, load_world, load_world_binary, save_project, save_world, SceneCatalog,
};
use xgc_world::{Command as WorldCommand, ComponentData, MeshRenderer};

const D: Scene = Scene {
    key: "Scenes/extra/D.json",
    file: "scenes/bonus/side.json",
    script: "Scripts/d.lua",
    id: 44,
    x: 40.0,
};
const A_BINARY: &str = "Worlds/scenes/landing.xgcb";
const B_BINARY: &str = "Worlds/scenes/maps/crossing.xgcb";
const C_BINARY: &str = "Worlds/scenes/end.xgcb";
const D_BINARY: &str = "Worlds/scenes/bonus/side.xgcb";
const WORLDS: [(Scene, &str); 4] = [(A, A_BINARY), (B, B_BINARY), (C, C_BINARY), (D, D_BINARY)];
const UNUSED: &str = "Scripts/unreferenced.lua";
const B_META: &str = "Scripts/b.lua.meta";
const C_META: &str = "Scripts/c.lua.meta";

const EMPTY_A: &str = r#"
function start(ctx)
    assert(scene_count(ctx) == 0 and scene_index(ctx) == nil)
    assert(current_scene(ctx) == 'Scenes/Hub.json')
    log(ctx, 'SCENE_FLOW A empty id=' .. self_id(ctx))
end
function update(ctx)
    load_scene(ctx, 'Scenes/extra/D.json')
    assert(current_scene(ctx) == 'Scenes/Hub.json' and scene_index(ctx) == nil)
end
function on_destroy(ctx)
    assert(current_scene(ctx) == 'Scenes/Hub.json' and scene_index(ctx) == nil)
    log(ctx, 'SCENE_FLOW A destroy id=' .. self_id(ctx))
end
"#;

const UNLISTED_D: &str = r#"
function start(ctx)
    assert(current_scene(ctx) == 'Scenes/extra/D.json' and scene_index(ctx) == nil)
    log(ctx, 'SCENE_FLOW D start id=' .. self_id(ctx) .. ' count=' .. scene_count(ctx))
end
function fixed_update(ctx)
    local p = pos(ctx)
    set_pos(ctx, p.x + 4, p.y, p.z)
end
"#;

static EMPTY_MARKERS: [&str; 3] = ["A empty id=11", "A destroy id=11", "D start id=44 count=0"];

#[test]
fn project_pack_runs_after_the_source_is_moved() {
    assert_process_flow(None);
}

#[test]
#[ignore = "需要同次构建的 xgc-player，路径由 XGC_PLAYER_EXE 显式传入"]
fn native_and_cooked_processes_match_at_each_scene_step() {
    let player = PathBuf::from(std::env::var_os("XGC_PLAYER_EXE").expect("请设置 XGC_PLAYER_EXE"));
    assert!(
        player.is_absolute() && player.is_file(),
        "{}",
        player.display()
    );
    assert_process_flow(Some(&player));
}

fn assert_process_flow(player: Option<&Path>) {
    let project = source_project(false);
    let root = project.path();
    let sandbox = root.parent().unwrap();
    let package = sandbox.join("cooked");
    let relocated = sandbox.join("source-moved");
    let before = project.bytes();
    success(pack(root, &package));
    let bytes = file_bytes(&package);
    assert_package(root, &package, &[A.key, B.key, C.key], &bytes);
    // 同一输入从显式清单重打，文件表、签名和所有产物字节都要相同。
    success(pack(&root.join("project.xgc"), &package));
    assert_eq!(file_bytes(&package), bytes);
    assert_eq!(project.bytes(), before);

    let cases = [
        Case::new(0, A, 10.0, 0, &[]),
        Case::new(1, B, 20.0, 0, &FLOW_MARKERS[..3]),
        Case::new(2, C, 30.0, 0, &FLOW_MARKERS[..5]),
        Case::new(3, C, 33.0, 1, &FLOW_MARKERS),
        Case::new(1, C, 30.0, 0, SELECTED_B_MARKERS).select(B.file, B_BINARY),
        Case::new(1, C, 30.0, 0, SELECTED_B_MARKERS).select(B.key, B.key),
        Case::new(1, C, 30.0, 0, SELECTED_B_MARKERS).select("crossing", "crossing"),
        Case::new(1, D, 44.0, 1, &["D start id=44 count=3"]).select(D.key, D.key),
    ];
    assert_cases(root, &relocated, &package, player, &cases);
    assert_eq!(file_bytes(&relocated), before);
    assert_eq!(file_bytes(&package), bytes);
    assert_manifest_mutations_rejected(&package);
    assert_non_entry_assets_required(&package);

    fs::rename(&relocated, root).unwrap();
    // 同时留下另一个可打包的变化，误发布部分输入也不能产生相同字节。
    fs::write(root.join(C.script), b"function fixed_update(ctx) end\n").unwrap();
    fs::write(root.join(B.file), b"{ broken scene").unwrap();
    let invalid_source = project.bytes();
    let failed = pack(root, &package);
    assert_eq!(failed.status.code(), Some(2), "{failed:?}");
    let diagnostic = String::from_utf8_lossy(&failed.stderr).replace('\\', "/");
    assert!(
        diagnostic.contains(B.file) || diagnostic.contains(B.key),
        "{diagnostic}"
    );
    assert_eq!(project.bytes(), invalid_source);
    assert_eq!(file_bytes(&package), bytes);
    assert!(!package.join(".xgc-pack-transaction").exists());
    assert!(!sandbox.join(".xgc-pack-previous-cooked").exists());
    fs::rename(root, &relocated).unwrap();
    assert!(!root.exists());
    cases[3].assert_run(&run(cli_run(), "run-cooked:", &package, 3, None));
    if let Some(player) = player {
        cases[3].assert_run(&run(Command::new(player), "xgc-player:", &package, 3, None));
    }
    assert_eq!(file_bytes(&package), bytes);

    let empty = source_project(true);
    let root = empty.path();
    let sandbox = root.parent().unwrap();
    let package = sandbox.join("cooked");
    success(pack(root, &package));
    assert_package(root, &package, &[], &file_bytes(&package));
    let empty_cases = [
        Case::new(0, A, 10.0, 0, &[]),
        Case::new(1, D, 40.0, 0, &EMPTY_MARKERS[..2]),
        Case::new(2, D, 44.0, 1, &EMPTY_MARKERS),
    ];
    assert_cases(
        root,
        &sandbox.join("source-moved"),
        &package,
        player,
        &empty_cases,
    );
}

#[test]
fn project_pack_rejects_scene_script_excluded_from_inventory() {
    let project = source_project(false);
    let root = project.path();
    let package = root.parent().unwrap().join("cooked");
    success(pack(root, &package));
    let previous = file_bytes(&package);

    let hidden = Scene {
        script: "target/b.lua",
        ..B
    };
    hidden.write(root, "function fixed_update(ctx) end");
    let source = project.bytes();
    assert_unpublished_dependency(&project, &package, hidden.script, &source, &previous);
}

#[test]
fn project_pack_rejects_missing_external_model_buffer() {
    let project = source_project(false);
    let root = project.path();
    let package = root.parent().unwrap().join("cooked");
    let resource_dir = root.join("Resources");
    fs::create_dir_all(&resource_dir).unwrap();
    let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame/Resources");
    for name in ["Fox.gltf", "Fox.bin", "Texture.png"] {
        fs::copy(original.join(name), resource_dir.join(name)).unwrap();
    }
    let mut scene = B.world(B.x);
    let plan = scene.plan(vec![WorldCommand::AddComponent {
        entity: EntityId::from_raw(B.id),
        component: ComponentData::from_component(&MeshRenderer {
            model: "Resources/Fox.gltf".into(),
        }),
    }]);
    scene.apply(&plan).unwrap();
    save_world(&root.join(B.file), &scene.world_data()).unwrap();
    success(pack(root, &package));
    let previous = file_bytes(&package);
    assert!(previous.contains_key(Path::new("Resources/Fox.bin")));

    fs::remove_file(resource_dir.join("Fox.bin")).unwrap();
    let source = project.bytes();
    assert_unpublished_dependency(&project, &package, "Resources/Fox.bin", &source, &previous);
}

fn assert_unpublished_dependency(
    project: &Fixture,
    package: &Path,
    dependency: &str,
    source: &BTreeMap<PathBuf, Vec<u8>>,
    previous: &BTreeMap<PathBuf, Vec<u8>>,
) {
    let failed = pack(project.path(), package);
    assert_eq!(failed.status.code(), Some(1), "{failed:?}");
    let diagnostic = String::from_utf8_lossy(&failed.stderr).replace('\\', "/");
    assert!(diagnostic.contains(dependency), "{diagnostic}");
    assert_eq!(&project.bytes(), source);
    assert_eq!(&file_bytes(package), previous);
    Case::new(3, C, 33.0, 1, &FLOW_MARKERS).assert_run(&run(
        cli_run(),
        "run-cooked:",
        package,
        3,
        None,
    ));
}

fn source_project(empty: bool) -> Fixture {
    let project = Fixture::new(if empty { EMPTY_A } else { FLOW_A });
    let root = project.path();
    D.write(root, UNLISTED_D);
    let manifest_path = root.join("project.xgc");
    let mut manifest = load_project(&manifest_path).unwrap();
    manifest.scene_catalog.files.push(D.file_entry());
    if empty {
        manifest.scene_catalog.build_order.clear();
    }
    save_project(&manifest_path, &manifest).unwrap();
    fs::write(root.join(UNUSED), b"return true\n").unwrap();
    fs::write(
        root.join(B_META),
        r#"(guid: "00000000000000000000000000000022")"#,
    )
    .unwrap();
    fs::write(
        root.join(C_META),
        r#"(guid: "00000000000000000000000000000033")"#,
    )
    .unwrap();
    project
}

fn assert_package(
    root: &Path,
    package: &Path,
    order: &[&str],
    actual: &BTreeMap<PathBuf, Vec<u8>>,
) {
    let manifest: Value = serde_json::from_slice(&actual[Path::new("cook.json")]).unwrap();
    let content = &manifest["content"];
    assert_eq!(manifest["version"], 4);
    assert_eq!(content["kind"], "playable");
    assert_eq!(content["next_entity_id"], 100);
    let signature = manifest["signature"].as_str().unwrap();
    assert_eq!(
        blake3::Hash::from_hex(signature).unwrap().to_hex().as_str(),
        signature
    );
    let catalog: SceneCatalog = serde_json::from_value(content["scene_catalog"].clone()).unwrap();
    assert_eq!(catalog.entry_scene, A.key);
    assert_eq!(
        catalog
            .build_order
            .iter()
            .map(String::as_str)
            .collect::<Vec<_>>(),
        order
    );
    assert_eq!(catalog.files.len(), WORLDS.len());

    let mut expected = BTreeSet::from(["cook.json", B_META, C_META]);
    for (scene, binary) in WORLDS {
        let entry = catalog.find_scene(scene.key).unwrap().unwrap();
        assert_eq!(entry.world, binary);
        assert_eq!(
            load_world_binary(&package.join(binary)).unwrap(),
            load_world(&root.join(scene.file)).unwrap(),
            "{}",
            scene.key
        );
        expected.extend([binary, scene.script]);
    }
    let actual_names: BTreeSet<_> = actual
        .keys()
        .map(|path| path.to_str().unwrap().replace('\\', "/"))
        .collect();
    let expected_names: BTreeSet<_> = expected.into_iter().map(str::to_owned).collect();
    assert_eq!(actual_names, expected_names);
    let mut manifest_names = BTreeSet::new();
    for file in manifest["files"].as_array().unwrap() {
        let path = file["path"].as_str().unwrap();
        assert!(manifest_names.insert(path.to_owned()), "{path}");
        let bytes = &actual[Path::new(path)];
        assert_eq!(file["size"].as_u64(), Some(bytes.len() as u64), "{path}");
        assert_eq!(
            file["hash"],
            blake3::hash(bytes).to_hex().as_str(),
            "{path}"
        );
        if !path.ends_with(".xgcb") {
            assert_eq!(bytes, &fs::read(root.join(path)).unwrap(), "{path}");
        }
    }
    assert_eq!(
        manifest_names,
        expected_names
            .into_iter()
            .filter(|path| path != "cook.json")
            .collect()
    );
    assert!(xgc_asset::verify_manifest(package).is_ok());
}

fn assert_manifest_mutations_rejected(package: &Path) {
    let manifest_file = package.join("cook.json");
    let original = fs::read(&manifest_file).unwrap();
    let manifest: Value = serde_json::from_slice(&original).unwrap();
    // 每次只改一项并保留旧签名。目录改动也保持登记自洽。
    for (pointer, value) in [
        ("/content/next_entity_id", json!(101)),
        ("/content/scene_catalog/entry_scene", json!(B.key)),
        (
            "/content/scene_catalog/build_order",
            json!([C.key, B.key, A.key]),
        ),
        ("/runtime/search_paths", json!(["Scripts"])),
        ("/files/0/hash", json!("0".repeat(64))),
    ] {
        let mut changed = manifest.clone();
        let field = changed.pointer_mut(pointer).unwrap();
        assert_ne!(*field, value);
        *field = value;
        reject_bad_manifest(package, &manifest_file, &changed);
    }
    let mut changed = manifest;
    let first = changed["content"]["scene_catalog"]["files"][0]["world"].clone();
    let swapped = changed["content"]["scene_catalog"]["files"][1]["world"].clone();
    changed["content"]["scene_catalog"]["files"][0]["world"] = swapped;
    changed["content"]["scene_catalog"]["files"][1]["world"] = first;
    reject_bad_manifest(package, &manifest_file, &changed);
    fs::write(manifest_file, original).unwrap();
}

fn reject_bad_manifest(package: &Path, manifest_file: &Path, changed: &Value) {
    fs::write(manifest_file, serde_json::to_vec(changed).unwrap()).unwrap();
    let rejected = cli_run().arg(package).arg("0").output().unwrap();
    assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
    let stderr = String::from_utf8_lossy(&rejected.stderr);
    assert!(stderr.contains("签名"), "{stderr}");
}

fn assert_non_entry_assets_required(package: &Path) {
    for script in [B.script, C.script] {
        let path = package.join(script);
        let old = fs::read(&path).unwrap();
        fs::remove_file(&path).unwrap();
        let rejected = cli_run().arg(package).arg("3").output().unwrap();
        fs::write(path, old).unwrap();
        assert_eq!(rejected.status.code(), Some(1), "{rejected:?}");
        let stderr = String::from_utf8_lossy(&rejected.stderr).replace('\\', "/");
        assert!(stderr.contains(script), "{stderr}");
    }
}

struct Case {
    frames: u64,
    scene: Scene,
    x: f32,
    scripts: usize,
    markers: &'static [&'static str],
    native_selector: Option<&'static str>,
    cooked_selector: Option<&'static str>,
}

impl Case {
    fn new(
        frames: u64,
        scene: Scene,
        x: f32,
        scripts: usize,
        markers: &'static [&'static str],
    ) -> Self {
        Self {
            frames,
            scene,
            x,
            scripts,
            markers,
            native_selector: None,
            cooked_selector: None,
        }
    }

    fn select(mut self, native: &'static str, cooked: &'static str) -> Self {
        self.native_selector = Some(native);
        self.cooked_selector = Some(cooked);
        self
    }

    fn assert_run(&self, run: &Run) {
        assert_eq!(
            run.stats,
            Stats {
                frames: self.frames,
                entities: 1,
                scripts: self.scripts,
                state_hash: self.scene.world(self.x).state_hash(),
            },
            "{} 实体 {} x={}，启动选择 {:?}\n{}",
            self.scene.key,
            self.scene.id,
            self.x,
            self.cooked_selector,
            run.stderr
        );
        assert_eq!(run.markers(), self.markers, "{}", run.stderr);
        assert!(
            !run.stderr
                .lines()
                .any(|line| line.contains("切换场景 '") && line.contains("失败")),
            "{}",
            run.stderr
        );
    }
}

fn assert_cases(
    source: &Path,
    relocated: &Path,
    package: &Path,
    player: Option<&Path>,
    cases: &[Case],
) {
    let native = player.map(|exe| {
        cases
            .iter()
            .map(|case| {
                run(
                    Command::new(exe),
                    "xgc-player:",
                    source,
                    case.frames,
                    case.native_selector,
                )
            })
            .collect::<Vec<_>>()
    });
    fs::rename(source, relocated).unwrap();
    assert!(!source.exists());
    for (index, case) in cases.iter().enumerate() {
        let cli = run(
            cli_run(),
            "run-cooked:",
            package,
            case.frames,
            case.cooked_selector,
        );
        case.assert_run(&cli);
        if let (Some(exe), Some(native)) = (player, &native) {
            let reference = &native[index];
            let cooked = run(
                Command::new(exe),
                "xgc-player:",
                package,
                case.frames,
                case.cooked_selector,
            );
            case.assert_run(reference);
            case.assert_run(&cooked);
            assert_eq!(cli.stats, reference.stats);
            assert_eq!(cli.markers(), reference.markers());
            assert_eq!(cooked.stats, reference.stats, "{}", cooked.stderr);
            assert_eq!(cooked.markers(), reference.markers(), "{}", cooked.stderr);
        }
    }
}

#[derive(Debug, PartialEq, Eq)]
struct Stats {
    frames: u64,
    entities: usize,
    scripts: usize,
    state_hash: u64,
}

struct Run {
    stats: Stats,
    stderr: String,
}

impl Run {
    fn markers(&self) -> Vec<&str> {
        self.stderr
            .lines()
            .filter_map(|line| line.strip_prefix("[lua] SCENE_FLOW "))
            .collect()
    }
}

fn run(
    mut command: Command,
    prefix: &str,
    path: &Path,
    frames: u64,
    selector: Option<&str>,
) -> Run {
    command.arg(path).arg(frames.to_string());
    if let Some(selector) = selector {
        command.args(["--scene", selector]);
    }
    let output = success(command.output().unwrap());
    let stdout = String::from_utf8(output.stdout).unwrap();
    let stderr = String::from_utf8(output.stderr).unwrap();
    let fields: Vec<_> = stdout.split_whitespace().collect();
    let [actual_prefix, frames, entities, scripts, hash] = fields.as_slice() else {
        panic!("进程 stdout 格式错误：{stdout:?}\n{stderr}");
    };
    assert_eq!(*actual_prefix, prefix, "{stdout}");
    Run {
        stats: Stats {
            frames: frames.strip_prefix("frames=").unwrap().parse().unwrap(),
            entities: entities.strip_prefix("entities=").unwrap().parse().unwrap(),
            scripts: scripts.strip_prefix("scripts=").unwrap().parse().unwrap(),
            state_hash: u64::from_str_radix(hash.strip_prefix("hash=").unwrap(), 16).unwrap(),
        },
        stderr,
    }
}

fn pack(source: &Path, package: &Path) -> Output {
    Command::new(env!("CARGO_BIN_EXE_xgc"))
        .arg("pack")
        .args([source, package])
        .output()
        .unwrap()
}

fn cli_run() -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_xgc"));
    command.arg("run-cooked");
    command
}

fn success(output: Output) -> Output {
    assert!(
        output.status.success(),
        "退出码 {}\n{}\n{}",
        output.status,
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    output
}
