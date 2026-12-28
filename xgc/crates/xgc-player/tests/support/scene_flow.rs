//! 原生播放器和项目组包使用同一组三关世界和 Lua 行为。

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_store::{
    save_project, save_world, ProjectContent, ProjectManifest, SceneCatalog, SceneFile,
};
use xgc_world::{Script, Transform, World};

#[derive(Clone, Copy)]
pub struct Scene {
    pub key: &'static str,
    pub file: &'static str,
    pub script: &'static str,
    pub id: u64,
    pub x: f32,
}

pub const A: Scene = Scene {
    key: "Scenes/Hub.json",
    file: "scenes/landing.json",
    script: "Scripts/a.lua",
    id: 11,
    x: 10.0,
};
pub const B: Scene = Scene {
    key: "Scenes/zone/B.json",
    file: "scenes/maps/crossing.json",
    script: "Scripts/b.lua",
    id: 22,
    x: 20.0,
};
pub const C: Scene = Scene {
    key: "Scenes/final/C.json",
    file: "scenes/end.json",
    script: "Scripts/c.lua",
    id: 33,
    x: 30.0,
};

pub const FLOW_A: &str = r#"
function start(ctx)
    log(ctx, 'SCENE_FLOW A start id=' .. self_id(ctx))
    assert(scene_count(ctx) == 3 and scene_index(ctx) == 0)
    assert(current_scene(ctx) == 'Scenes/Hub.json')
end
function update(ctx)
    load_scene(ctx, 'Scenes/final/C.json')
    load_scene(ctx, [[  Scenes\zone\B.json  ]])
    assert(current_scene(ctx) == 'Scenes/Hub.json' and scene_index(ctx) == 0)
    log(ctx, 'SCENE_FLOW A queued')
end
function on_destroy(ctx)
    assert(current_scene(ctx) == 'Scenes/Hub.json')
    log(ctx, 'SCENE_FLOW A destroy id=' .. self_id(ctx))
end
"#;

pub static FLOW_MARKERS: [&str; 7] = [
    "A start id=11",
    "A queued",
    "A destroy id=11",
    r"B start id=22 current=[  Scenes\zone\B.json  ] index=1",
    "B destroy id=22",
    "C start id=33",
    "C fixed id=33",
];
pub const SELECTED_B_MARKERS: &[&str] = &[
    "B start id=22 current=[Scenes/zone/B.json] index=1",
    "B destroy id=22",
];

const FLOW_B: &str = r#"
function start(ctx)
    assert(scene_count(ctx) == 3)
    log(ctx, 'SCENE_FLOW B start id=' .. self_id(ctx) .. ' current=['
        .. current_scene(ctx) .. '] index=' .. tostring(scene_index(ctx)))
end
function update(ctx)
    load_scene_at(ctx, 2)
    assert(scene_index(ctx) == 1)
end
function on_destroy(ctx)
    assert(scene_index(ctx) == 1)
    log(ctx, 'SCENE_FLOW B destroy id=' .. self_id(ctx))
end
"#;

const FLOW_C: &str = r#"
function start(ctx)
    assert(scene_count(ctx) == 3 and scene_index(ctx) == 2)
    assert(current_scene(ctx) == 'Scenes/final/C.json')
    log(ctx, 'SCENE_FLOW C start id=' .. self_id(ctx))
end
function fixed_update(ctx)
    local p = pos(ctx)
    set_pos(ctx, p.x + 3, p.y, p.z)
    log(ctx, 'SCENE_FLOW C fixed id=' .. self_id(ctx))
end
"#;

impl Scene {
    pub fn world(self, x: f32) -> World {
        let mut world = World::new();
        world.reserve_entity_ids(self.id);
        let key = world.spawn((
            Transform {
                position: [x, 0.0, 0.0],
                ..Transform::default()
            },
            Script {
                paths: vec![self.script.into()],
            },
        ));
        assert_eq!(world.entity(key).unwrap().raw(), self.id);
        world
    }

    pub fn write(self, root: &Path, lua: &str) {
        let world = root.join(self.file);
        let script = root.join(self.script);
        fs::create_dir_all(world.parent().unwrap()).unwrap();
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(script, lua).unwrap();
        save_world(&world, &self.world(self.x).world_data()).unwrap();
    }

    pub fn file_entry(self) -> SceneFile {
        SceneFile {
            scene: self.key.into(),
            world: self.file.into(),
        }
    }
}

pub struct Fixture {
    path: PathBuf,
}

impl Fixture {
    pub fn new(a: &str) -> Self {
        static NEXT_FIXTURE: AtomicUsize = AtomicUsize::new(0);
        let serial = NEXT_FIXTURE.fetch_add(1, Ordering::Relaxed);
        let time = SystemTime::now().duration_since(UNIX_EPOCH).unwrap();
        let sandbox = std::env::temp_dir().join(format!(
            "xgc_scene_flow_{}_{}_{serial}",
            std::process::id(),
            time.as_nanos(),
        ));
        fs::create_dir(&sandbox).unwrap();
        let fixture = Self {
            path: sandbox.join("project"),
        };
        let root = fixture.path();
        for (scene, script) in [(A, a), (B, FLOW_B), (C, FLOW_C)] {
            scene.write(root, script);
        }
        save_project(
            &root.join("project.xgc"),
            &ProjectManifest {
                format_version: xgc_store::PROJECT_FORMAT_VERSION,
                game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
                native_plugins: Vec::new(),
                next_entity_id: 100,
                name: "scene-flow".into(),
                scene_catalog: SceneCatalog {
                    entry_scene: A.key.into(),
                    build_order: [A, B, C].map(|scene| scene.key.into()).to_vec(),
                    files: [C, A, B].map(Scene::file_entry).to_vec(),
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
                input: None,
                render: Default::default(),
                quality: Default::default(),
                layers: Default::default(),
            },
        )
        .unwrap();
        fixture
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn bytes(&self) -> BTreeMap<PathBuf, Vec<u8>> {
        file_bytes(self.path())
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        // 源项目可能已经移走，包与两个名字都属于同一个测试目录。
        let _ = fs::remove_dir_all(self.path.parent().unwrap());
    }
}

pub fn file_bytes(root: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut pending = vec![root.to_path_buf()];
    let mut files = BTreeMap::new();
    while let Some(dir) = pending.pop() {
        for entry in fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let kind = entry.file_type().unwrap();
            let path = entry.path();
            if kind.is_dir() {
                pending.push(path);
            } else {
                assert!(kind.is_file(), "{}", path.display());
                files.insert(
                    path.strip_prefix(root).unwrap().to_path_buf(),
                    fs::read(&path).unwrap(),
                );
            }
        }
    }
    files
}
