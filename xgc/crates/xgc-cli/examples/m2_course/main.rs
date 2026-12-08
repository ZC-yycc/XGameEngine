//! 从 XGame 原生迁出物派生三关接力。源工程只读，目标目录要求全新。

mod author;
mod layout;

#[cfg(test)]
mod render_tests;

use std::env;
use std::error::Error;
use std::fs;
use std::path::Path;

use xgc_store::{save_project, save_world, ProjectSession, SceneCatalog};
use xgc_world::World;

use author::{AuthoredScene, Templates};

const BOX: &str = "guid://43b41a2008432f77ca7fbca93854f890";
const BEEP: &str = "guid://9b1f53440712e1c691708b1f952e9208";
const PLAYER_SCRIPT: &str = "guid://d26d40ff68c4cd53b20c309e3b9db92d";
const COURSE_GUID: &str = "0cb943e9cee14772a1b983d15cc2e916";
const COURSE_SCRIPT: &str = "Scripts/M2Course.lua";

const INPUT: &str = r#"InputMap(
    actions: {
        "Jump": [Key(Space)],
        "Confirm": [Key(Enter)],
        "Rescue": [Key(KeyR)],
    },
    axes: {
        "MoveX": (positive: [Key(KeyD)], negative: [Key(KeyA)]),
        "MoveY": (positive: [Key(KeyS)], negative: [Key(KeyW)]),
    },
)
"#;

fn main() -> Result<(), Box<dyn Error>> {
    let args: Vec<_> = env::args_os().skip(1).collect();
    let [source, target] = args.as_slice() else {
        return Err("用法：m2_course <XGame 原生迁出目录> <全新目标目录>".into());
    };
    generate(Path::new(source), Path::new(target))
}

fn generate(source: &Path, target: &Path) -> Result<(), Box<dyn Error>> {
    let project = ProjectSession::open(source)?;
    let root = project.root().canonicalize()?;
    let parent = target
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or_else(|| Path::new("."))
        .canonicalize()?;
    if parent.starts_with(&root) {
        return Err("目标目录不能位于源工程下".into());
    }
    let assets = xgc_asset::scan(&root)?;
    let asset_paths = [BOX, BEEP, PLAYER_SCRIPT].map(|reference| assets.resolve_unique(reference));
    let [box_model, chime, player_script] = asset_paths;
    let asset_paths = [box_model?, chime?, player_script?];
    let templates = Templates::new(&project)?;
    let mut manifest = project.manifest().clone();
    let mut next_id = manifest.next_entity_id;
    let mut worlds = Vec::new();
    for stage in layout::STAGES {
        let mut scene = AuthoredScene::new(&mut next_id, stage);
        scene.add_templates(&templates, stage.start_height)?;
        (stage.build)(&mut scene);
        worlds.push(scene.finish());
    }

    let paths: Vec<_> = layout::STAGES
        .iter()
        .map(|stage| format!("scenes/{}.json", stage.file))
        .collect();
    manifest.name = "远岸接力".into();
    manifest.scene_catalog = SceneCatalog::from_world_paths(&paths[0], &paths);
    manifest.scene_catalog.build_order.clone_from(&paths);
    manifest.next_entity_id = next_id;
    manifest.input = Some("input.ron".into());
    manifest.render.exposure = 1.0;
    manifest.render.taa.enabled = false;
    manifest.quality.msaa = Some(1);
    // 只从迁出物取角色和 HUD；独立接力工程既不复制 DLL，也不声明源项目的插件。
    manifest.native_plugins.clear();
    let registry = xgc_world::builtin_registry();
    for (path, world) in paths.iter().zip(&worlds) {
        if let Some(error) = World::validate_data(world, &registry).into_iter().next() {
            return Err(format!("接力模板 {path} 不能脱离源项目使用：{error}").into());
        }
    }

    // 清单最后发布。即使写盘中断，已有源工程和其他工程都不受影响。
    fs::create_dir(target)?;
    for path in asset_paths {
        let destination = target.join(path.strip_prefix(&root)?);
        fs::create_dir_all(destination.parent().ok_or("资产缺少父目录")?)?;
        fs::copy(path, &destination)?;
        fs::copy(meta_path(path), meta_path(&destination))?;
    }
    for directory in [
        &manifest.content.models,
        &manifest.content.textures,
        &manifest.content.audio,
        &manifest.content.prefabs,
        &manifest.content.scripts,
    ] {
        fs::create_dir_all(target.join(directory))?;
    }
    fs::create_dir_all(target.join("Scripts"))?;
    fs::write(target.join(COURSE_SCRIPT), include_str!("course.lua"))?;
    fs::write(
        meta_path(&target.join(COURSE_SCRIPT)),
        format!("(guid: \"{COURSE_GUID}\", kind: Script)\n"),
    )?;
    fs::write(target.join("input.ron"), INPUT)?;
    for (path, world) in paths.iter().zip(&worlds) {
        save_world(&target.join(path), world)?;
    }
    save_project(&target.join("project.xgc"), &manifest)?;
    println!("已生成远岸接力：{}", target.display());
    Ok(())
}

fn meta_path(path: &Path) -> std::path::PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(".meta");
    name.into()
}
