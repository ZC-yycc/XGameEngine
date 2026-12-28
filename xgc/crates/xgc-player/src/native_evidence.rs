//! 用原生 XGame 项目验证播放器初始化与共享固定步，不另建插件宿主。

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use xgc_host::window::WindowInput;
use xgc_world::{GlobalTransform, Name, Transform};

use super::{load_scene, run_headless_steps, PlayerStats, PlayingScene, TestPluginGrant};

#[path = "../../../examples/behaviors-plugin/fixtures/poses.rs"]
mod poses;

fn open_fixture(path: &Path) -> PlayingScene {
    let grant = TestPluginGrant::from_env();
    let loaded = load_scene(path, Some("scenes/components.json")).unwrap();
    loaded
        .runner(grant.trust(), true, xgc_store::DataScope::Automation)
        .unwrap()
}

#[test]
#[ignore = "需要原生项目和可信行为 DLL，由 XGC_PLAYER_PLUGIN_PROJECT 显式传入"]
fn actual_xgame_native_plugin_pose_evidence() {
    let path = PathBuf::from(std::env::var_os("XGC_PLAYER_PLUGIN_PROJECT").expect("原生项目"));
    let out = PathBuf::from(std::env::var_os("XGC_PLAYER_PLUGIN_EVIDENCE").expect("证据目录"));
    let PlayingScene { runner, input, .. } = open_fixture(&path);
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
    let (spinner, 8) = spinner.expect("原生项目里的 Spinner") else {
        panic!("Spinner 永久 ID 改变");
    };
    let (bobber, 9) = bobber.expect("原生项目里的 Bobber") else {
        panic!("Bobber 永久 ID 改变");
    };
    let mut device_input = WindowInput::default();
    let mut trace = String::from("step\tworld_hash\n");
    let mut poses = String::from("step\tqx\tqy\tqz\tqw\tx\ty\tz\n");
    let mut captured = 0;
    let stats = run_headless_steps(runner, 300, |runner, frame| {
        runner.step_window(input.as_ref(), &mut device_input)?;
        assert_eq!(runner.scene_generation(), 0);
        let world = runner.world();
        writeln!(trace, "{frame}\t{:016x}", world.state_hash()).unwrap();
        if poses::FRAMES.contains(&(frame as u32)) {
            let r = world.get::<Transform>(spinner).unwrap().rotation;
            let p = world.get::<GlobalTransform>(bobber).unwrap().position;
            let (expected_r, expected_p) = poses::expected(frame as u32);
            let error = |sign: f32| r.iter().zip(expected_r).map(|(a, b)| (a - b * sign).abs()).fold(0.0, f32::max);
            let quat_error = error(1.0_f32).min(error(-1.0));
            let y_error = (p[1] - expected_p[1]).abs();
            assert!(quat_error <= 3e-6, "step {frame}: {:?} ≠ {:?}", r, expected_r);
            assert!(y_error <= 5e-5, "step {frame}: {:?} ≠ {:?}", p, expected_p);
            assert_eq!([p[0].to_bits(), p[2].to_bits()], [expected_p[0].to_bits(), expected_p[2].to_bits()]);
            let [qx, qy, qz, qw] = r;
            let [x, y, z] = p;
            writeln!(poses, "{frame}\t{qx}\t{qy}\t{qz}\t{qw}\t{x}\t{y}\t{z}").unwrap();
            eprintln!("native project pose: step={frame} quat_error={quat_error:.8e} bobber_y_error={y_error:.8e}");
            captured += 1;
        }
        Ok(())
    }).unwrap();
    assert_eq!(captured, poses::FRAMES.len());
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
