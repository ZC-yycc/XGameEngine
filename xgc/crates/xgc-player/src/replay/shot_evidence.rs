//! 独立迁出工程的旧端截图对照。回放仍使用播放器的固定步、输入和世界轨迹。

use std::fs;
use std::path::PathBuf;

use serde_json::Value;
use xgc_render::{diff_images, parity_report, ImageData};

use super::{run_headless_with_capture, NativePluginTrust, PlayerStats, Replay};

#[test]
#[ignore = "需要独占 GPU 及同机生成的 LanternHarbor 旧端截图"]
fn lantern_harbor_replay_matches_legacy_shot_camera() {
    let acceptance = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../acceptance");
    let fixture = acceptance.join("real-project");
    let reference = PathBuf::from(
        std::env::var_os("XGC_PLAYER_REAL_REFERENCE").expect("同机旧端截图与 JSON 报告目录"),
    );
    let out = PathBuf::from(std::env::var_os("XGC_PLAYER_REAL_EVIDENCE").expect("新证据目录"));
    let captures = [300, 895];
    let replay = Replay::open(
        &fixture.join("inputs/voyage-895.input"),
        &out,
        Some(895),
        captures.to_vec(),
    )
    .unwrap();
    // 旧 `--headless --screenshot` 按场景包围球重算裁剪面，直接拿游戏相机的
    // near/far 对照会改变级联阴影分层和纹素密度。共用截图矩阵的正式入口。
    let stats = run_headless_with_capture(
        crate::Launch::new(&fixture.join("LanternHarbor-xgc"), None, None).unwrap(),
        replay,
        NativePluginTrust::default(),
        |view, runner| {
            view.render_shot(runner)
                .map(|_| ())
                .map_err(|err| err.to_string())
        },
    )
    .unwrap();
    assert_eq!(
        stats,
        PlayerStats {
            frames: 895,
            entities: 19,
            scripts: 2,
            state_hash: 0xae1dbd92756eec12,
        }
    );
    let expected_trace =
        fs::read_to_string(acceptance.join("m6-real/evidence/xgc-gpu/voyage-895-r1/trace.txt"))
            .unwrap();
    let actual_trace = fs::read_to_string(out.join("trace.txt")).unwrap();
    assert_eq!(actual_trace.lines().count(), 896);
    assert_eq!(expected_trace.lines().count(), 896);
    for (step, (actual, expected)) in actual_trace.lines().zip(expected_trace.lines()).enumerate() {
        assert_eq!(actual, expected, "第 {step} 步回放不一致");
    }

    let fingerprint = fs::read_to_string(out.join("gpu.txt")).unwrap();
    let mut failures = Vec::new();
    let mut results = Vec::new();
    for (step, old_frame, scene, entities, basename) in [
        (captures[0], 300, "Scenes/harbor.ron", 18, "harbor-300-r1"),
        (
            captures[1],
            350,
            "Scenes/lighthouse.ron",
            19,
            "lighthouse-350-r1",
        ),
    ] {
        let report: Value =
            serde_json::from_slice(&fs::read(reference.join(format!("{basename}.json"))).unwrap())
                .unwrap();
        assert_eq!(report["project"], "LanternHarbor");
        assert_eq!(report["scene_current"], scene);
        assert_eq!(report["frames"], old_frame);
        assert_eq!(report["fixed_steps"], old_frame);
        assert_eq!(report["entities"], entities);
        assert_eq!(report["logs"]["error"], 0);
        assert_eq!(report["ok"], true);
        let screenshot = &report["screenshot"];
        assert_eq!(screenshot["camera"]["mode"], "scene");
        let adapter = &screenshot["adapter"];
        let expected_fingerprint = ["gpu", "backend", "driver", "driver_info"]
            .map(|field| adapter[field].as_str().unwrap())
            .join("\n");
        assert_eq!(fingerprint.trim_end(), expected_fingerprint);

        let old = ImageData::load(&reference.join(format!("{basename}.png"))).unwrap();
        let new = ImageData::load(&out.join(format!("frame-{step}.png"))).unwrap();
        assert_eq!([old.width, old.height], [1280, 720]);
        let diff = diff_images(&old, &new, 0).unwrap();
        let parity = parity_report(&old, &new).unwrap();
        let pixels = u64::from(diff.pixels);
        let passed = u64::from(diff.different) * 50 <= pixels
            && u64::from(parity.structural) * 1000 <= pixels
            && u64::from(parity.interior_structural) * 10000 <= pixels;
        if !passed {
            failures.push(step);
        }
        let result = format!(
            "step={step} different={} structural={} edge={} interior={} pixels={pixels} passed={passed}",
            diff.different, parity.structural, parity.edge_structural, parity.interior_structural,
        );
        eprintln!("{result}");
        results.push(result);
    }
    fs::write(out.join("parity.txt"), results.join("\n") + "\n").unwrap();
    assert!(failures.is_empty(), "同机严格截图未通过：{failures:?}");
}
