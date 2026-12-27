//! S3 使用与宿主基准相同的 glTF、骨骼和层栈，项目生成进程提供独立首帧对照。
#[path = "../../xgc-host/tests/crowd/fixture.rs"]
mod fixture;

use fixture::{
    assert_frame, fixture_assets, fixture_world, restore, target, ANIMATION_INSTANCES, CHARACTERS,
    HEIGHT, JOINTS, WIDTH,
};
use serde_json::json;
use std::{fs, path::PathBuf};
use xgc_host::{asset_paths, ScriptedRunner};
use xgc_render::{build_draw_list, GpuContext, MeshCache, RenderQuality, Renderer};
use xgc_world::World;

use super::project_load::{first_frame, save_fixture, FirstFrame};

fn image_hash(pixels: &[u8]) -> String {
    format!("{:016x}", fixture::frame_hash(pixels))
}

const SCENE: &str = "Scenes/crowd.json";

fn assert_playing(world: &World) {
    let list = build_draw_list(world);
    assert_eq!(list.len(), CHARACTERS);
    assert_eq!(world.len(), CHARACTERS + 1);
    for item in &list.items {
        assert_eq!(item.model.as_ref(), fixture::MODEL);
        assert_eq!(item.animation.as_ref().unwrap().clip, fixture::CLIPS[0]);
        assert_eq!(item.layers.len(), fixture::CLIPS.len() - 1);
    }
}

#[test]
#[ignore = "生成 S3 的原生项目和首步对照，不在冷启动进程预热模型"]
fn prepare() {
    let root = PathBuf::from(std::env::var_os("XGC_S3_PROJECT").unwrap());
    fs::create_dir(&root).unwrap();
    let models = root.join("Models");
    fs::create_dir(&models).unwrap();
    let bytes = fixture_assets(&models);
    let world = fixture_world();
    assert_eq!(world.state_hash(), 0x237957b9916bf134);
    let manifest = save_fixture(
        &root,
        "S3",
        SCENE,
        &world,
        RenderQuality {
            msaa: Some(1),
            ..Default::default()
        },
        vec!["Models".into()],
    );
    // 对照进程单独导入并检查四条剪辑覆盖全部关节，不给首帧带入缓存。
    let mut imported = MeshCache::with_assets(asset_paths(Some(&root), &manifest.search_paths));
    fixture::assert_mesh(imported.get(fixture::MODEL).unwrap().unwrap());
    let (mut runner, meshes) = ScriptedRunner::with_assets(
        restore(&world.world_data()),
        asset_paths(Some(&root), &manifest.search_paths),
    );
    runner.step().unwrap();
    assert_playing(runner.world());
    let gpu = GpuContext::headless().unwrap();
    let texture = target(&gpu).into_texture().unwrap();
    let mut renderer = Renderer::new(meshes);
    renderer.apply_project_settings(&gpu, manifest.render, manifest.quality);
    assert_frame(
        renderer
            .render_game(&gpu, &texture, runner.world())
            .unwrap(),
        true,
    );
    let pixels = gpu.read_texture_rgba8(&texture, WIDTH, HEIGHT).unwrap();
    println!(
        "S3_PROJECT {}",
        json!({
            "root":root,"instances":CHARACTERS,"joints":JOINTS,"animations":ANIMATION_INSTANCES,
            "asset_bytes":bytes,"world":format!("{:016x}",runner.world().state_hash()),"rgba8":image_hash(&pixels)
        })
    );
}

#[test]
#[ignore = "独立 Release 进程，XGC_S3_PROJECT 指向原生项目或发布包"]
fn cold() {
    let FirstFrame {
        runner,
        quality,
        stats,
        mut record,
    } = first_frame("XGC_S3_PROJECT", target, image_hash);
    assert_eq!(quality.msaa, 1);
    assert_eq!(record["skin_meshes"], 1);
    assert_playing(runner.world());
    assert_frame(stats, true);
    // 在首帧计量之外记录进程与轮次，复核原生和发布包交替执行的顺序。
    record["pid"] = json!(std::process::id());
    record["finished_ns"] = json!(std::time::UNIX_EPOCH.elapsed().unwrap().as_nanos());
    record["instances"] = json!(CHARACTERS);
    record["joints"] = json!(JOINTS);
    record["animations"] = json!(ANIMATION_INSTANCES);
    record["main"] = json!(stats.draw_calls);
    record["msaa"] = json!(quality.msaa);
    println!("S3_COLD {record}");
}
