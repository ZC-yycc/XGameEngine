//! 只提供元数据与不可加载的文件。测试不需要原生执行权限。
use super::project::{INSTANCE_ID, MANIFEST, PROJECT_NEXT_ID, SCENE, SCENE_NEXT_ID};
use std::{fmt::Write as _, fs, path::Path};
use xgc_base::sha256;
use xgc_reflect::ComponentId;
use xgc_store::{
    save_project, save_world, NativePluginDeclaration, ProjectContent, ProjectManifest,
    SceneCatalog, PROJECT_FORMAT_VERSION,
};
use xgc_world::{ComponentData, EntityData, WorldData};

pub(crate) const SPINNER: ComponentId = ComponentId(0x8000_0001);
pub(crate) const METADATA: &str = "behaviors.json";
pub(crate) const LIBRARY: &str = "behaviors.dll";
pub(crate) const SCHEMA: &[u8] = include_bytes!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../../examples/behaviors-plugin/plugin.json"
));
pub(crate) const AN_INVALID_LIBRARY: &[u8] = b"authoring does not require a loadable PE";

pub(crate) fn plugin_sources(root: &Path) -> [Vec<u8>; 3] {
    [MANIFEST, METADATA, LIBRARY].map(|path| fs::read(root.join(path)).unwrap())
}

fn hex_digest(bytes: &[u8]) -> String {
    let mut hex = String::with_capacity(64);
    for byte in sha256(bytes).unwrap() {
        write!(hex, "{byte:02x}").unwrap();
    }
    hex
}

pub(crate) fn write_project(root: &Path) {
    let mut instance = EntityData::new(INSTANCE_ID);
    instance.components.push(ComponentData {
        component: SPINNER,
        fields: Vec::new(),
    });
    save_world(
        &root.join(SCENE),
        &WorldData {
            revision: 9,
            next_id: SCENE_NEXT_ID,
            entities: vec![instance],
            ..WorldData::default()
        },
    )
    .unwrap();
    fs::write(root.join(METADATA), SCHEMA).unwrap();
    fs::write(root.join(LIBRARY), AN_INVALID_LIBRARY).unwrap();
    save_project(
        &root.join(MANIFEST),
        &ProjectManifest {
            format_version: PROJECT_FORMAT_VERSION,
            game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
            native_plugins: vec![NativePluginDeclaration {
                metadata: METADATA.into(),
                library: LIBRARY.into(),
                metadata_sha256: hex_digest(SCHEMA),
                library_sha256: hex_digest(AN_INVALID_LIBRARY),
            }],
            next_entity_id: PROJECT_NEXT_ID,
            name: "只读组件目录".into(),
            scene_catalog: SceneCatalog::from_world_paths(SCENE, [SCENE]),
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
}

pub(crate) fn prepend_other(root: &Path) {
    // 插件按清单登记，ID、名字前缀和磁盘文件名都不能用来猜来源。
    let manifest = root.join(MANIFEST);
    let mut project = xgc_store::load_project(&manifest).unwrap();
    let other = String::from_utf8(SCHEMA.to_vec())
        .unwrap()
        .replace("behaviors-demo", "z-first")
        .replace("21474836", "21474837")
        .replace("behaviors.spinner", "behaviors.spin")
        .replace("behaviors.bobber", "behaviors.float");
    fs::write(root.join("one.json"), &other).unwrap();
    fs::write(root.join("one.dll"), b"other").unwrap();
    project.native_plugins.insert(
        0,
        NativePluginDeclaration {
            metadata: "one.json".into(),
            library: "one.dll".into(),
            metadata_sha256: hex_digest(other.as_bytes()),
            library_sha256: hex_digest(b"other"),
        },
    );
    save_project(&manifest, &project).unwrap();
}
