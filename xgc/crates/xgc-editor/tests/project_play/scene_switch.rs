use std::fs;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_base::{
    scene_catalog::{SceneCatalog, SceneFile},
    EntityId,
};
use xgc_editor::EditorState;
use xgc_reflect::{Component, Value};
use xgc_sim::{InputState, KeyCode};
use xgc_store::{save_project, save_world, ProjectContent, ProjectManifest};
use xgc_world::{Script, Transform, World};

const A: &str = "Scenes/Hub.json";
const B: &str = "Scenes/zone/B.json";
const C: &str = "Scenes/final/C.json";

type FileSnapshot = Vec<(PathBuf, Vec<u8>, SystemTime)>;

#[test]
fn paused_play_switches_worlds_and_returns_to_the_authoring_draft() {
    let project = SceneProject::new();
    let before = project.snapshot();
    let mut editor = EditorState::open(&project.0).unwrap();
    let author_path = editor.path().unwrap().to_owned();
    let a = EntityId::from_raw(11);
    let b = EntityId::from_raw(22);
    let c = EntityId::from_raw(33);
    editor.select(Some(a));
    editor
        .edit_field(
            a,
            Transform::ID.0,
            "position",
            Value::Vec3([12.0, 0.0, 0.0]),
        )
        .unwrap();
    let draft = editor.world().world_data();
    assert!(editor.is_dirty());

    editor.play(Default::default()).unwrap();
    editor.pause();
    assert_eq!(editor.selected(), Some(a));
    let mut input = InputState::default();
    input.keys.extend([KeyCode::Space, KeyCode::KeyD]);
    editor.apply_input(&input);
    for (frame, entity, x, revision) in [
        (0, b, 20.0, 1),
        (1, b, 21.0, 2),
        (2, c, 30.0, 1),
        (3, c, 33.0, 2),
    ] {
        if frame == 2 {
            editor.select(Some(b));
            input.keys.clear();
            editor.apply_input(&input);
        }
        let record = editor.step().unwrap().unwrap();
        assert_eq!((record.frame, record.entities), (frame, 1));
        assert_eq!(record.revision, revision, "固定步 {frame}");
        assert_eq!(record.state_hash, editor.world().state_hash());
        assert_eq!(editor.entity_position(entity), Some([x, 0.0, 0.0]));
        assert_eq!(editor.selected(), None);
        assert_eq!(editor.path(), Some(author_path.as_path()));
        assert!(editor.is_paused());
    }
    editor.stop();
    assert_eq!(editor.world().world_data(), draft);
    assert_eq!(editor.selected(), Some(a));
    assert_eq!(editor.path(), Some(author_path.as_path()));
    assert!(editor.is_dirty());
    editor.undo().unwrap();
    assert_eq!(editor.entity_position(a), Some([10.0, 0.0, 0.0]));
    assert_eq!(project.snapshot(), before);
}

struct SceneProject(PathBuf);

impl SceneProject {
    fn new() -> Self {
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let root = std::env::temp_dir().join(format!(
            "xgc_editor_scene_switch_{}_{}",
            std::process::id(),
            time.as_nanos()
        ));
        fs::create_dir_all(&root).unwrap();
        let project = Self(root);
        for dir in ["scenes", "Scripts", "Resources", "Prefabs"] {
            fs::create_dir(project.0.join(dir)).unwrap();
        }
        let mut files = Vec::new();
        for (scene, name, id, x, source) in [
            (A, "hub", 11, 10.0, START),
            (B, "crossing", 22, 20.0, CROSSING),
            (C, "finish", 33, 30.0, FINISH),
        ] {
            let world_path = format!("scenes/{name}.json");
            let script = format!("Scripts/{name}.lua");
            fs::write(project.0.join(&script), source).unwrap();
            let mut world = World::new();
            world.reserve_entity_ids(id);
            world.spawn((
                Transform {
                    position: [x, 0.0, 0.0],
                    ..Default::default()
                },
                Script {
                    paths: vec![script],
                },
            ));
            save_world(&project.0.join(&world_path), &world.world_data()).unwrap();
            files.push(SceneFile {
                scene: scene.into(),
                world: world_path,
            });
        }
        fs::write(project.0.join(".xgc-project.lock"), []).unwrap();
        fs::write(
            project.0.join("input.json"),
            r#"InputMap(actions: {"Jump": [Key(Space)]}, axes: {"MoveX": (positive: [Key(KeyD)], negative: [Key(KeyA)])})"#,
        )
        .unwrap();
        save_project(
            &project.0.join("project.xgc"),
            &ProjectManifest {
                format_version: xgc_store::PROJECT_FORMAT_VERSION,
                game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
                native_plugins: Vec::new(),
                next_entity_id: 100,
                name: "Scene flow".into(),
                scene_catalog: SceneCatalog {
                    entry_scene: A.into(),
                    build_order: [A, B, C].map(str::to_owned).to_vec(),
                    files,
                },
                content: ProjectContent {
                    models: "Resources".into(),
                    textures: "Resources".into(),
                    audio: "Resources".into(),
                    shaders: None,
                    prefabs: "Prefabs".into(),
                    scripts: "Scripts".into(),
                },
                search_paths: Vec::new(),
                input: Some("input.json".into()),
                render: Default::default(),
                quality: Default::default(),
                layers: Default::default(),
            },
        )
        .unwrap();
        project
    }

    fn snapshot(&self) -> FileSnapshot {
        fn visit(root: &Path, dir: &Path, files: &mut FileSnapshot) {
            for entry in fs::read_dir(dir).unwrap() {
                let entry = entry.unwrap();
                let path = entry.path();
                if entry.file_type().unwrap().is_dir() {
                    visit(root, &path, files);
                } else {
                    files.push((
                        path.strip_prefix(root).unwrap().to_owned(),
                        fs::read(&path).unwrap(),
                        entry.metadata().unwrap().modified().unwrap(),
                    ));
                }
            }
        }
        let mut files = Vec::new();
        visit(&self.0, &self.0, &mut files);
        files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
        files
    }
}

impl Drop for SceneProject {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

const START: &str = r#"
function update(ctx)
    assert(current_scene(ctx) == 'Scenes/Hub.json' and scene_index(ctx) == 0)
    assert(pos(ctx).x == 12 and action_down(ctx, 'Jump') and axis(ctx, 'MoveX') == 1)
    load_scene_at(ctx, 1)
end
function on_destroy(ctx)
    assert(current_scene(ctx) == 'Scenes/Hub.json' and self_id(ctx) == 11 and delta(ctx) == 0)
    assert(ui_spawn_label(ctx, 'unload only', 0, 0, 12) >= 100)
    load_scene_at(ctx, 2)
end
"#;

const CROSSING: &str = r#"
function start(ctx)
    assert(current_scene(ctx) == 'Scenes/zone/B.json' and scene_index(ctx) == 1)
    assert(action_down(ctx, 'Jump') and not action_pressed(ctx, 'Jump'))
    assert(axis(ctx, 'MoveX') == 1)
    set_pos(ctx, 21, 0, 0)
end
function update(ctx)
    if not action_down(ctx, 'Jump') then
        assert(axis(ctx, 'MoveX') == 0)
        load_scene_at(ctx, 2)
    end
end
"#;

const FINISH: &str = r#"
function start(ctx)
    assert(current_scene(ctx) == 'Scenes/final/C.json' and scene_index(ctx) == 2)
    assert(not action_down(ctx, 'Jump') and not action_released(ctx, 'Jump'))
    assert(axis(ctx, 'MoveX') == 0)
    set_pos(ctx, 33, 0, 0)
end
"#;
