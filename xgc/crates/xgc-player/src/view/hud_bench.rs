//! XGame 展示场景 首步已提交的 HUD，按同一世界和目标重复测 CPU 提交与队列完成墙钟。

use std::path::PathBuf;
use std::time::Instant;

use xgc_render::GpuContext;
use xgc_world::{Name, UiElement, UiLayout};

use super::SceneView;
use crate::{load_scene, TestPluginGrant};

#[test]
#[ignore = "实测 XGame 展示场景 首帧 HUD，需 Release、原生项目和独占 GPU"]
fn sample_hud_frame() {
    if cfg!(debug_assertions) {
        panic!("HUD 基准须使用 --release");
    }
    let project = PathBuf::from(
        std::env::var_os("XGC_PLAYER_PLUGIN_PROJECT").expect("指定原生 XGame 项目目录"),
    );
    let grant = TestPluginGrant::from_env();
    let scene = load_scene(&project, Some("scenes/showcase.json")).unwrap();
    let mut player = scene
        .runner(grant.trust(), false, xgc_store::DataScope::Automation)
        .unwrap();
    let settings = scene.source.render_settings();
    drop(scene);
    player.runner.step().unwrap();
    let world = player.runner.world();
    assert_eq!((world.len(), world.count::<UiElement>()), (24, 7));
    let mut fill = None;
    world.for_each::<Name>(|key, name| {
        if name.value == "Bar.Fill" {
            assert!(fill.replace(key).is_none());
        }
    });
    let fill = fill.unwrap();
    let hit = *world.get::<UiLayout>(fill).unwrap();
    assert_eq!(hit.rect, [42.0, 102.0, 304.0, 14.0]);
    let element = world.get::<UiElement>(fill).unwrap();
    assert!((element.offset_max[0] - element.offset_min[0] - 159.49876).abs() < 0.0001);
    let identity = (world.state_hash(), world.revision());

    let gpu = GpuContext::headless().expect("HUD 基准需要真实 GPU");
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    let mut view = SceneView::new(
        gpu,
        xgc_render::Renderer::for_game(player.meshes, world, settings),
        settings,
        xgc_sim::DEFAULT_UI_VIEWPORT,
    );
    let context = &view.context;
    let target = &view.texture;
    let mut submit_ns = Vec::with_capacity(60);
    let mut complete_ns = Vec::with_capacity(60);
    for frame in 0..68 {
        context.clear_texture_rgba(target, [0.0; 4]).unwrap();
        context.device().poll(wgpu::Maintain::Wait);
        let start = Instant::now();
        let draws = view
            .renderer
            .render_ui(context, target, world, player.runner.game_text())
            .unwrap();
        let submit = start.elapsed();
        context.device().poll(wgpu::Maintain::Wait);
        let complete = start.elapsed();
        assert_eq!(draws, 8);
        if frame >= 8 {
            submit_ns.push(submit.as_nanos());
            complete_ns.push(complete.as_nanos());
        }
    }
    let pixels = context
        .read_texture_rgba8(target, target.width(), target.height())
        .unwrap();
    let offset = (109 * target.width() as usize + 300) * 4;
    // 这里在透明目标上只画 HUD。完整场景在同一点还会混入三维底色。
    let [red, green, blue, alpha]: [u8; 4] = pixels[offset..offset + 4].try_into().unwrap();
    assert!(red < 32 && green < 35 && blue < 38 && alpha >= 240);
    assert_eq!(world.get::<UiLayout>(fill), Some(&hit));
    assert_eq!((world.state_hash(), world.revision()), identity);
    println!(
        "hud adapter={:?} hash={:016x} submit_ns={submit_ns:?} complete_ns={complete_ns:?}",
        context.adapter_info(),
        identity.0
    );
}
