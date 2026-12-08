//! 用真实迁出项目验证播放器初始化与共享固定步，不另建插件宿主。

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use serde_json::Value;
use xgc_host::window::WindowInput;
use xgc_render::{RenderQuality, RenderSettings};
use xgc_world::{GlobalTransform, Name, Transform};

use super::{load_scene, run_headless_steps, NativePluginTrust, PlayerStats, PlayingScene};

mod visual;

const GRANT: &str = concat!(
    "a4e9d80073f30a5e98f21ee48184a0812bfe10356fa6b98e3c65c798498a69bc",
    ":",
    "b67f09103582f5c49081e91b38709330a5da55b3799d4efabe2e787fb848314f"
);
const OLD_POSES: &str =
    include_str!("../../../examples/behaviors-plugin/fixtures/old-checkpoints.json");

fn open_fixture(
    path: &Path,
    trusted_pair: &str,
) -> (PlayingScene, (RenderSettings, RenderQuality)) {
    let grant = [trusted_pair.parse().expect("可信 DLL 和原始描述摘要对")];
    // SAFETY: 忽略测试只由验收人显式运行。摘要来自已核对的构建产物，不从被测项目或包读取。
    let trust = unsafe { NativePluginTrust::from_explicit_grants(&grant) };
    let loaded = load_scene(path, Some("components")).unwrap();
    let settings = loaded.source.render_settings();
    (loaded.runner(trust, true).unwrap(), settings)
}

#[test]
#[ignore = "需要实测迁出项目和可信原始 DLL，由 XGC_PLAYER_PLUGIN_PROJECT 显式传入"]
fn actual_xgame_native_plugin_pose_evidence() {
    let path = PathBuf::from(std::env::var_os("XGC_PLAYER_PLUGIN_PROJECT").expect("迁出项目"));
    let out = PathBuf::from(std::env::var_os("XGC_PLAYER_PLUGIN_EVIDENCE").expect("证据目录"));
    let (PlayingScene { runner, input, .. }, _) = open_fixture(&path, GRANT);
    let mut spinner = None;
    let mut bobber = None;
    runner.world().for_each::<Name>(|key, name| {
        let id = runner.world().entity(key).expect("持久实体 ID").raw();
        match name.value.as_str() {
            "RustSpinner" => spinner = Some((key, id)),
            "RustBobber" => bobber = Some((key, id)),
            _ => {}
        }
    });
    let (spinner, 8) = spinner.expect("迁出工程里的 Spinner") else {
        panic!("Spinner 永久 ID 改变");
    };
    let (bobber, 9) = bobber.expect("迁出工程里的 Bobber") else {
        panic!("Bobber 永久 ID 改变");
    };
    let old: Value = serde_json::from_str(OLD_POSES).unwrap();
    let old = old["checkpoints"].as_object().unwrap();
    let mut device_input = WindowInput::default();
    let mut trace = String::from("step\tworld_hash\n");
    let mut poses = String::from("step\tqx\tqy\tqz\tqw\tx\ty\tz\n");
    let mut captured = 0;
    let stats = run_headless_steps(runner, 300, |runner, frame| {
        runner.step_window(input.as_ref(), &mut device_input)?;
        assert_eq!(runner.scene_generation(), 0);
        let world = runner.world();
        writeln!(trace, "{frame}\t{:016x}", world.state_hash()).unwrap();
        if let Some(reference) = old.get(&frame.to_string()) {
            let r = world.get::<Transform>(spinner).unwrap().rotation;
            let p = world.get::<GlobalTransform>(bobber).unwrap().position;
            let old_r: [f32; 4] = serde_json::from_value(reference["spinner_rotation"].clone()).unwrap();
            let old_p: [f32; 3] = serde_json::from_value(reference["bobber_position"].clone()).unwrap();
            let error = |sign: f32| r.iter().zip(old_r).map(|(a, b)| (a - b * sign).abs()).fold(0.0, f32::max);
            let quat_error = error(1.0_f32).min(error(-1.0));
            let y_error = (p[1] - old_p[1]).abs();
            assert!(quat_error <= 3e-6, "step {frame}: {:?} ≠ {:?}", r, old_r);
            assert!(y_error <= 5e-5, "step {frame}: {:?} ≠ {:?}", p, old_p);
            assert_eq!([p[0].to_bits(), p[2].to_bits()], [old_p[0].to_bits(), old_p[2].to_bits()]);
            let [qx, qy, qz, qw] = r;
            let [x, y, z] = p;
            writeln!(poses, "{frame}\t{qx}\t{qy}\t{qz}\t{qw}\t{x}\t{y}\t{z}").unwrap();
            eprintln!("native project pose: step={frame} quat_error={quat_error:.8e} bobber_y_error={y_error:.8e}");
            captured += 1;
        }
        Ok(())
    }).unwrap();
    assert_eq!(captured, 7);
    let PlayerStats {
        frames: 300,
        entities: 4,
        scripts: 1,
        state_hash,
    } = stats
    else {
        panic!("实际组件场景验收的步数、实体或脚本不符：{stats:?}");
    };
    eprintln!("native project oracle: frames=300 entities=4 scripts=1 hash={state_hash:016x}");
    std::fs::write(out.join("oracle.tsv"), trace).unwrap();
    std::fs::write(out.join("poses.tsv"), poses).unwrap();
}
