//! 无窗口操作与交互回归使用相同的隔离工程，避免依赖编辑器窗口初始化。
pub(crate) mod containers;
pub(crate) mod play;
#[cfg(windows)]
pub(crate) mod plugins;
pub(crate) mod prefabs;
pub(crate) mod project;
pub(crate) mod resources;

use crate::scratch::Scratch;
use serde_json::{json, Value as Json};
use std::{fs, path::Path};
use xgc_agent::Mcp;
use xgc_base::EntityId;
use xgc_store::{save_project, save_world, ProjectContent, ProjectManifest, SceneCatalog};
use xgc_world::{Camera, GlobalTransform, MeshRenderer, Transform, World};

pub(crate) const SCENE: &str = "showcase.json";
pub(crate) const CHILDREN: [(u64, [f32; 3]); 4] = [
    (14, [-5., 1.55, 0.]),
    (15, [-5., 2.35, 0.]),
    (23, [-9., 1.7, 0.]),
    (24, [-9., 2.9, 0.]),
];

pub(crate) fn invoke_mcp(mcp: &mut Mcp, name: &str, arguments: Json) -> Json {
    let request = json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": name, "arguments": arguments},
    });
    let response = mcp.handle_line(&request.to_string()).expect("MCP 应答");
    let response: Json = serde_json::from_str(&response).unwrap();
    let result = &response["result"];
    assert_eq!(result["isError"], false, "{name}: {response}");
    serde_json::from_str(result["content"][0]["text"].as_str().unwrap()).unwrap()
}

pub(crate) fn showcase() -> &'static Path {
    Path::new(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../../projects/XGame/scenes/showcase.json"
    ))
}

pub(super) fn static_project() -> Scratch {
    let scratch = Scratch::new();
    let root = &scratch.0;
    let mut data = xgc_store::load_world(showcase()).unwrap();
    data.entities
        .retain(|e| matches!(e.id.raw(), 13..=15 | 22..=24));
    let mut world = World::new();
    world.restore_world_data(&data).unwrap();
    // 不依赖项目清单、外部模型或 DLL。特意留下过期全局值，即使示例日后重存也能回归。
    for (raw, _) in CHILDREN {
        let key = world.key(EntityId::from_raw(raw)).unwrap();
        *world.get_mut::<GlobalTransform>(key).unwrap() = GlobalTransform::default();
    }
    for raw in 22..=24 {
        let key = world.key(EntityId::from_raw(raw)).unwrap();
        world.get_mut::<MeshRenderer>(key).unwrap().model = "builtin://cube".into();
    }
    let camera = Transform {
        position: [-7., 1.5, 6.],
        ..Default::default()
    };
    world.spawn((
        Camera::default(),
        camera,
        GlobalTransform::from_local(&camera),
    ));
    save_world(&root.join(SCENE), &world.world_data()).unwrap();
    save_world(&root.join("empty.json"), &World::new().world_data()).unwrap();
    save_project(
        &root.join("project.xgc"),
        &ProjectManifest {
            format_version: xgc_store::PROJECT_FORMAT_VERSION,
            game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
            name: "首帧".into(),
            next_entity_id: world.next_entity_id().raw(),
            scene_catalog: SceneCatalog::from_world_paths(SCENE, [SCENE, "empty.json"]),
            content: ProjectContent {
                models: "Resources".into(),
                textures: "Resources".into(),
                audio: "Resources".into(),
                shaders: None,
                prefabs: "Prefabs".into(),
                scripts: "Scripts".into(),
            },
            native_plugins: vec![],
            search_paths: vec![],
            input: None,
            render: Default::default(),
            quality: Default::default(),
            layers: Default::default(),
        },
    )
    .unwrap();
    scratch
}

pub(crate) const SPINNER: EntityId = EntityId::from_raw(16);

pub(super) fn model_project() -> Scratch {
    let tmp = static_project();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let mut data = xgc_store::load_world(&src.join("scenes/showcase.json")).unwrap();
    data.entities.retain(|e| e.id == SPINNER);
    xgc_store::save_world(&tmp.0.join("showcase.json"), &data).unwrap();
    let assets = tmp.0.join("Resources");
    fs::create_dir_all(&assets).unwrap();
    for file in [
        "Box.glb",
        "Box.glb.meta",
        "Fox.gltf",
        "Fox.gltf.meta",
        "Fox.bin",
        "Texture.png",
    ] {
        fs::copy(src.join("Resources").join(file), assets.join(file)).unwrap();
    }
    fs::write(assets.join("bad.mat"), "()").unwrap();
    tmp
}

pub(crate) fn membership(state: &crate::EditorState, branch: &[u64], exists: bool) {
    let w = state.world();
    for &n in branch {
        assert_eq!(w.key(EntityId::from_raw(n)).is_some(), exists, "#{n}");
    }
    w.for_each::<xgc_world::Parent>(|_, p| {
        assert!(w.key(p.entity).is_some(), "悬空父级 #{}", p.entity)
    });
}

pub(crate) fn tree_prefab(path: &Path, x: f32) {
    let mut source = World::new();
    let key = source.spawn((
        Transform {
            position: [x, 0., 0.],
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    let parent = source.entity(key).unwrap();
    source.spawn((
        xgc_world::Parent { entity: parent },
        Transform {
            position: [1., 0., 0.],
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    xgc_store::save_prefab(
        path,
        &xgc_store::PrefabDefinition::Flat {
            world: source.world_data(),
        },
    )
    .unwrap();
}

/// 模拟工程外部复制。常规保存不能修改身份，先在另一目录生成新清单再替换测试副本。
pub(crate) fn replace_game(root: &Path) {
    let file = root.join("project.xgc");
    let mut project = xgc_store::load_project(&file).unwrap();
    let temp = Scratch::new();
    let replacement = temp.0.join("project.xgc");
    project.game_id = xgc_base::GameId::generate().unwrap();
    xgc_store::save_project(&replacement, &project).unwrap();
    std::fs::copy(&replacement, &file).unwrap();
    assert_eq!(
        xgc_store::load_project(&file).unwrap().game_id,
        project.game_id
    );
}
