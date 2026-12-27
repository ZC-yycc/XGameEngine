//! S1 的生成、打包和加载必须分进程，避免将已建世界或已载资产带入首帧。
#[path = "../../xgc-render/tests/static_city/fixture.rs"]
mod fixture;

use super::project_load::{first_frame, save_fixture, FirstFrame};
use fixture::{
    assert_cascades, assert_frame, assert_world, image_hash, target, City, Workload, HEIGHT, WIDTH,
};
use serde_json::json;
use xgc_render::{build_draw_list, GpuContext, QualityPreset, RenderQuality};

const SCENE: &str = "Scenes/city.json";

#[test]
#[ignore = "生成 S1 的磁盘原生项目和对照图像哈希"]
fn prepare() {
    let workload = Workload::from_env();
    let city = City::write_assets(workload.assets_subdir);
    let root = city.root.canonicalize().unwrap();
    let world = city.world(&workload);
    assert_world(&world, workload.instances);
    let materials = city.assert_extraction(&build_draw_list(&world), workload.instances);
    city.assert_assets();
    let manifest = save_fixture(
        &root,
        "S1",
        SCENE,
        &world,
        RenderQuality {
            preset: Some(QualityPreset::Medium),
            ..Default::default()
        },
        vec![],
    );
    let gpu = GpuContext::headless().unwrap();
    let texture = target(&gpu).into_texture().unwrap();
    let (mut renderer, resolved) = city.renderer(&gpu);
    assert_eq!(manifest.quality.resolve(gpu.scene_sample_count()), resolved);
    renderer.render(&gpu, &texture, &world).unwrap();
    let pixels = gpu.read_texture_rgba8(&texture, WIDTH, HEIGHT).unwrap();
    println!(
        "S1_PROJECT {}",
        json!({
            "root":root,"instances":workload.instances,"materials":materials,
            "points":fixture::POINT_LIGHTS,"packed_points":fixture::PACKED_LIGHT_LIMIT-1,
            "world":format!("{:016x}", world.state_hash()),"rgba8":image_hash(&pixels),
            "json_bytes":root.join(SCENE).metadata().unwrap().len(),
        })
    );
}

#[test]
#[ignore = "独立 Release 进程，XGC_S1_PROJECT 指向原生项目或发布包"]
fn cold() {
    let count = Workload::from_env().instances;
    let FirstFrame {
        runner,
        quality,
        stats,
        mut record,
    } = first_frame("XGC_S1_PROJECT", target, image_hash);
    assert_eq!(record["static_meshes"], 1);
    assert_eq!(quality.msaa, 4);
    assert_eq!(quality.shadow_resolution, 2048);
    assert_world(runner.world(), count);
    assert_frame(stats, count);
    assert_cascades(stats, count);
    let image = std::env::current_exe().unwrap();
    record["image"] = json!(image.file_name().unwrap().to_str().unwrap());
    record["instances"] = json!(count);
    record["main"] = json!(count - stats.culled_instances);
    record["shadow"] = json!(count * fixture::CSM_CASCADES - stats.culled_shadow_instances);
    println!("S1_COLD {record}");
}
