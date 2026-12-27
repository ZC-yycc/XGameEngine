//! 用实际运行旧插件的同机截图判定 BehaviorsDemo，不以姿态对表代替像素对表。

use std::fmt::Write as _;
use std::fs;
use std::path::PathBuf;

use serde_json::{json, Value};
use xgc_host::window::WindowInput;
use xgc_render::{diff_images, parity_report, GpuContext, ImageData};
use xgc_sim::{DEFAULT_UI_VIEWPORT, FIXED_DT};

use super::{open_fixture, run_headless_steps, PlayerStats, PlayingScene};
use crate::view::SceneView;

const CHECKPOINTS: [u64; 7] = [1, 30, 60, 90, 120, 150, 300];

#[test]
#[ignore = "需要真实 BehaviorsDemo 旧端同机截图、可信 DLL 和 GPU"]
fn actual_behaviors_old_visual_evidence() {
    let directory = |variable| PathBuf::from(std::env::var_os(variable).expect(variable));
    let path = directory("XGC_PLAYER_PLUGIN_PROJECT");
    let reference = directory("XGC_PLAYER_PLUGIN_OLD_REFERENCE");
    let out = directory("XGC_PLAYER_PLUGIN_EVIDENCE");
    let trusted_pair = std::env::var("XGC_PLAYER_PLUGIN_TRUST").expect("可信 DLL 和原始描述摘要对");
    let gpu = GpuContext::headless().expect("实机门禁不能跳过 GPU");
    let info = gpu.adapter_info();
    assert!(!info.name.is_empty() && !info.driver.is_empty() && !info.driver_info.is_empty());
    let fingerprint = json!({
        "gpu": info.name,
        "backend": format!("{:?}", info.backend),
        "driver": info.driver,
        "driver_info": info.driver_info,
    });
    let reports = CHECKPOINTS.map(|frame| {
        let report: Value = serde_json::from_slice(
            &fs::read(reference.join(format!("frame-{frame}.json"))).unwrap(),
        )
        .unwrap();
        assert_eq!(report["project"], "BehaviorsDemo");
        assert_eq!(report["scene"], "Scenes/components.ron");
        assert_eq!(report["scene_current"], report["scene"]);
        assert_eq!(report["ok"], true);
        assert_eq!(report["frames"], frame);
        assert_eq!(report["fixed_steps"], frame);
        assert_eq!(report["dt"], f64::from(FIXED_DT));
        assert_eq!(report["fixed_dt"], f64::from(FIXED_DT));
        assert_eq!(report["entities"], 4);
        assert_eq!(report["input_events"], 0);
        assert_eq!(report["scene_loads"], 0);
        assert_eq!(report["logs"]["error"], 0);
        let shot = &report["screenshot"];
        assert_eq!(shot["camera"]["mode"], "auto");
        assert_eq!(shot["adapter"], fingerprint, "第 {frame} 步 GPU 不同");
        assert_eq!(shot["width"], DEFAULT_UI_VIEWPORT[0]);
        assert_eq!(shot["height"], DEFAULT_UI_VIEWPORT[1]);
        let image = ImageData::load(&reference.join(format!("frame-{frame}.png"))).unwrap();
        assert_eq!([image.width, image.height], DEFAULT_UI_VIEWPORT);
        image
    });

    let (
        PlayingScene {
            runner,
            meshes,
            input,
        },
        settings,
    ) = open_fixture(&path, &trusted_pair);
    let msaa = settings.1.resolve(gpu.scene_sample_count()).msaa;
    assert_eq!(msaa, 4, "冻结的旧样例使用 4× MSAA");
    let mut view = SceneView::new(
        gpu,
        xgc_render::Renderer::for_game(meshes, runner.world(), settings),
        settings,
        true,
    );
    let mut device_input = WindowInput::default();
    let mut report = String::from(
        "step\tworld_hash\ttotal_pct\tstructural_pct\tinterior_pct\tmean_abs\tmax_delta\tpassed\n",
    );
    let mut failures = Vec::new();
    let stats = run_headless_steps(runner, 300, |runner, step| {
        runner.step_window(input.as_ref(), &mut device_input)?;
        assert_eq!(runner.scene_generation(), 0);
        let Ok(index) = CHECKPOINTS.binary_search(&step) else {
            return Ok(());
        };
        let screenshot = out.join(format!("frame-{step}.png"));
        let stats = view.render_shot(runner).map_err(|err| err.to_string())?;
        assert_eq!(stats.draws, 4, "第 {step} 步必须画出场景的四个模型");
        assert_eq!(stats.ui_draws, 0);
        view.capture(&screenshot)?;
        let actual = ImageData::load(&screenshot)?;
        let expected = &reports[index];
        let diff = diff_images(expected, &actual, 0)?;
        let parity = parity_report(expected, &actual)?;
        // 严格总差 ≤ 2%，同时沿用更严的视觉对等线（全部结构 ≤ 0.1%，内部 ≤ 0.01%）。
        // 用像素数比较整数比例，保留原始计数，不让显示精度移动门槛。
        let pixels = u64::from(diff.pixels);
        let passed = u64::from(diff.different) * 50 <= pixels
            && u64::from(parity.structural) * 1000 <= pixels
            && u64::from(parity.interior_structural) * 10000 <= pixels;
        if !passed {
            failures.push(step);
        }
        writeln!(
            report,
            "{step}\t{:016x}\t{:.6}\t{:.6}\t{:.6}\t{:.6}\t{}\t{passed}",
            runner.world().state_hash(),
            100.0 * f64::from(diff.different) / pixels as f64,
            100.0 * f64::from(parity.structural) / pixels as f64,
            100.0 * f64::from(parity.interior_structural) / pixels as f64,
            diff.mean_abs,
            diff.max_delta,
        )
        .unwrap();
        Ok(())
    })
    .unwrap();
    assert_eq!(
        stats,
        PlayerStats {
            frames: 300,
            entities: 4,
            scripts: 1,
            // 独立样例保留旧 ID 1–4，不能借用完整 XGame 迁出项目的世界摘要。
            state_hash: 0xc0c231e0607fe8d2,
        }
    );
    fs::write(
        out.join("env.json"),
        serde_json::to_vec_pretty(&fingerprint).unwrap(),
    )
    .unwrap();
    fs::write(out.join("visual.tsv"), &report).unwrap();
    eprintln!("{report}");
    assert!(
        failures.is_empty(),
        "同机严格画面对照未通过的固定步：{failures:?}"
    );
}
