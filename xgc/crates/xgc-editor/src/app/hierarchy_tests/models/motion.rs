//! 在临时 Fox 上合并角色控制器、固定步输入与同一套分层状态机。
use super::{animation::fox_project, click, text, EditorState, EntityId, HierarchyUi};
use xgc_world::{CharacterController, ComponentData, Velocity};
const FOX: EntityId = EntityId::from_raw(25);

fn project() -> crate::scratch::Scratch {
    let tmp = fox_project();
    let path = tmp.0.join("showcase.json");
    let mut data = xgc_store::load_world(&path).unwrap();
    let components = &mut data.entities[0].components;
    components.push(ComponentData::from_component(
        &CharacterController::default(),
    ));
    components.push(ComponentData::from_component(&Velocity::default()));
    use xgc_world::{AnimEvent, Animator, Slope, Transform, World};
    let mut world = World::new();
    world.restore_world_data(&data).unwrap();
    let key = world.key(FOX).unwrap();
    world.get_mut::<Transform>(key).unwrap().position = [0.; 3];
    let a = world.get_mut::<Animator>(key).unwrap();
    a.root_motion.clear();
    a.events = vec![AnimEvent::new("Footfall", 1. / 60.)];
    world.spawn((
        Slope {
            origin: [0.48, 0., -1.],
            size: [3., 2.],
            rise: 0.7,
        },
        Transform::default(),
    ));
    xgc_store::save_world(&path, &world.world_data()).unwrap();
    let file = tmp.0.join("project.xgc");
    let mut manifest = xgc_store::load_project(&file).unwrap();
    manifest.next_entity_id = world.next_entity_id().raw();
    manifest.input = Some("controls.ron".into());
    xgc_store::save_project(&file, &manifest).unwrap();
    std::fs::write(tmp.0.join("controls.ron"),r#"InputMap(actions:{"Jump":[Key(Space)],"Run":[Key(KeyF)],"Reset":[Key(KeyR)]},axes:{"MoveX":(positive:[Key(KeyD)],negative:[Key(KeyA)])})"#).unwrap();
    std::fs::copy(
        std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../acceptance/m3-mouse/locomotion.lua"),
        tmp.0.join("Scripts/FoxLocomotion.lua"),
    )
    .unwrap();
    tmp
}

#[test]
fn motion_trace_excludes_body_driven_characters() {
    use xgc_world::{Component, PhysicsBody};
    let tmp = project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.add_component(FOX, PhysicsBody::NAME).unwrap();
    state.select(Some(FOX));
    state.play(Default::default()).unwrap();
    state.pause();
    state.step().unwrap();
    let key = state.world().key(FOX).unwrap();
    assert!(
        state
            .play
            .as_ref()
            .unwrap()
            .motion
            .frames(FOX, key)
            .is_none(),
        "刚体路径没有使用角色胶囊"
    );
    let mut ui = HierarchyUi::with_state(state, 1280);
    for label in ["Window", "Animator"] {
        click(&mut ui, label);
    }
    assert!(super::visible_text(&ui.frame(vec![]), "Motion").is_none());
}

#[test]
fn motion_trace_reads_the_paused_step() {
    let tmp = project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(FOX));
    state.play(Default::default()).unwrap();
    state.pause();
    state.step().unwrap();
    let before = state.world().state_hash();
    let mut ui = HierarchyUi::with_state(state, 1280);
    for label in ["Window", "Animator", "Motion"] {
        click(&mut ui, label);
    }
    let output = ui.frame(vec![]);
    for field in ["Grounded", "Velocity", "Capsule", "Ground normal", "Events"] {
        text(&output, field);
    }
    assert_eq!(ui.app.state.world().state_hash(), before);
    assert_eq!(ui.app.state.play_log.step, 1);
}

fn tick(state: &mut EditorState, input: &mut xgc_host::window::WindowInput, step: u64) {
    use xgc_sim::KeyCode::*;
    for (n, key, down) in [
        (3, KeyD, true),
        (38, KeyF, true),
        (69, Space, true),
        (70, Space, false),
        (142, KeyD, false),
        (142, KeyF, false),
        (155, KeyR, true),
        (156, KeyR, false),
    ] {
        if n == step {
            input.key(key, down);
        }
    }
    let dt = std::time::Duration::from_secs_f32(state.play.as_ref().unwrap().runner.fixed_dt());
    state
        .advance_play_with_io(dt, Some(input), |_, _| {})
        .unwrap();
    assert_eq!(state.play_log.step, step);
}

#[test]
fn motion_trace_reports_the_velocity_used_by_the_script() {
    let tmp = project();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(FOX));
    state.play(Default::default()).unwrap();
    let mut input = Default::default();
    let mut saw_slope = false;
    let mut airborne = false;
    let mut landed = false;
    let mut states = Vec::new();
    for step in 1..=170 {
        tick(&mut state, &mut input, step);
        let key = state.world().key(FOX).unwrap();
        let history = state
            .play
            .as_ref()
            .unwrap()
            .motion
            .frames(FOX, key)
            .unwrap();
        let s = history.back().unwrap();
        let v = s.velocity.unwrap();
        let actual = v[0].hypot(v[2]);
        let speed = s.parameters.iter().find(|(k, _)| k == "speed").unwrap().1;
        if states.last() != s.state.as_ref() {
            states.push(s.state.clone().unwrap());
            eprintln!(
                "Step {step} {:?} x={} y={} speed={speed}",
                s.state, s.position[0], s.position[1]
            );
        }
        assert!(
            (actual - speed).abs() < 1e-4,
            "Step {step} 窗口速度 {actual} 脚本读数 {speed}"
        );
        if step == 1 {
            assert_eq!(s.emitted, ["Footfall"]);
        }
        if step == 2 {
            assert_eq!(s.input.handled[0].name, "Footfall");
        }
        if step == 69 {
            assert!(s.input.actions["Jump"].pressed);
        }
        if step == 70 {
            assert!(s.input.actions["Jump"].released);
        }
        saw_slope |= s.controller.grounded && s.controller.ground_normal[0].abs() > 0.1;
        if step > 69 && !s.controller.grounded && s.position[1] > 1.2 {
            airborne = true;
        }
        if airborne && s.controller.grounded && step < 155 {
            landed = true;
        }
        if step == 156 {
            assert!(s.position.iter().all(|v| v.abs() < 0.001));
        }
    }
    assert!(
        saw_slope && airborne && landed,
        "坡面 {saw_slope} 起跳 {airborne} 落地 {landed}"
    );
    assert_eq!(states, ["Idle", "Walk", "Run", "Walk", "Idle"]);
}

#[test]
#[ignore = "真实 GPU 与 XGC_WINDOWS_OUTPUT"]
fn motion_trace_scrolls_without_advancing_play_at_three_sizes() {
    use crate::app::hierarchy_tests::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = project();
        let mut state = EditorState::open(&tmp.0).unwrap();
        state.select(Some(FOX));
        let baseline = state.world().world_data();
        state.play(Default::default()).unwrap();
        let mut input = Default::default();
        for step in 1..=70 {
            tick(&mut state, &mut input, step);
        }
        state.pause();
        let hash = state.world().state_hash();
        let mut app = super::EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |label: &str| out.join(format!("{label}-{w}.png"));
        for label in ["Window", "Animator", "Motion"] {
            press(w, &mut frame, &mut app, label, None);
        }
        press(
            w,
            &mut frame,
            &mut app,
            "Previous Sample",
            Some(&shot("launch")),
        );
        let (prev, _) = frame(&mut app, vec![], Some(&shot("slope")));
        for name in [
            "Sample   69   /   70",
            "Grounded",
            "Pressed",
            "Ground normal",
            "Velocity",
            "Capsule",
            "Lua handled",
        ] {
            text(&prev, name);
        }
        press(w, &mut frame, &mut app, "Next Sample", None);
        text(&frame(&mut app, vec![], None).0, "Released");
        assert_eq!(app.state.play_log.step, 70);
        assert_eq!(app.state.world().state_hash(), hash);
        app.state.resume();
        for step in 71..=92 {
            tick(&mut app.state, &mut input, step);
        }
        app.state.pause();
        let (air, _) = frame(&mut app, vec![], Some(&shot("air")));
        text(&air, "Airborne");
        press(w, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        let (side, _) = frame(&mut app, vec![], Some(&shot("side")));
        text(&side, "Sample   92");
        press(w, &mut frame, &mut app, "Stop", None);
        assert_eq!(app.state.world().world_data(), baseline);
        let (out, _) = frame(&mut app, vec![], None);
        assert!(super::visible_text(&out, "Sample   92").is_none());
    }
}

#[test]
fn motion_trace_does_not_claim_an_absent_callback_or_mix_objects() {
    let tmp = project();
    std::fs::write(
        tmp.0.join("Scripts/FoxLocomotion.lua"),
        "function fixed_update(ctx) end",
    )
    .unwrap();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(FOX));
    state.play(Default::default()).unwrap();
    state.pause();
    for _ in 1..=302 {
        state.step().unwrap();
    }
    let key = state.world().key(FOX).unwrap();
    let trace = state
        .play
        .as_ref()
        .unwrap()
        .motion
        .frames(FOX, key)
        .unwrap();
    assert_eq!(trace.len(), 300);
    assert_eq!(trace[0].step, 3);
    assert!(trace.iter().any(|s| !s.emitted.is_empty()));
    assert!(trace.iter().all(|s| s.input.handled.is_empty()));
    state.select(None);
    state.step().unwrap();
    assert!(state
        .play
        .as_ref()
        .unwrap()
        .motion
        .frames(FOX, key)
        .is_none());
    state.select(Some(FOX));
    state.step().unwrap();
    assert_eq!(
        state
            .play
            .as_ref()
            .unwrap()
            .motion
            .frames(FOX, key)
            .unwrap()
            .len(),
        1
    );
}

#[test]
#[ignore = "对照同版 xgc 和 xgc-player 的 170 步输入回放"]
fn motion_trace_project_and_pack_match_every_step() {
    use std::{fs, path::PathBuf, process::Command};
    let player = PathBuf::from(std::env::var_os("XGC_PLAYER").unwrap());
    let cli = player.with_file_name(format!("xgc{}", std::env::consts::EXE_SUFFIX));
    let tmp = project();
    let staging = crate::scratch::Scratch::new();
    let built = staging.0.join("Built");
    let pack = Command::new(cli)
        .arg("pack")
        .arg(&tmp.0)
        .arg(&built)
        .output()
        .unwrap();
    assert!(
        pack.status.success(),
        "{} {}",
        String::from_utf8_lossy(&pack.stdout),
        String::from_utf8_lossy(&pack.stderr)
    );
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(FOX));
    state.play(Default::default()).unwrap();
    let mut input = Default::default();
    let expected: Vec<_> = (1..=170)
        .map(|step| {
            tick(&mut state, &mut input, step);
            format!("{:016x}", state.world().state_hash())
        })
        .collect();
    let replay = staging.0.join("route.txt");
    fs::write(&replay,"frames 170\n3 D down\n38 F down\n69 Space down\n70 Space up\n142 D up\n142 F up\n155 R down\n156 R up\n").unwrap();
    let mut reference = None;
    for (name, root) in [("source", &tmp.0), ("packed", &built), ("repeat", &built)] {
        let out = staging.0.join(name);
        let run = Command::new(&player)
            .arg(root)
            .arg("--replay")
            .arg(&replay)
            .arg(&out)
            .output()
            .unwrap();
        assert!(
            run.status.success(),
            "{} {}",
            String::from_utf8_lossy(&run.stdout),
            String::from_utf8_lossy(&run.stderr)
        );
        let trace = fs::read_to_string(out.join("trace.txt")).unwrap();
        let hashes: Vec<_> = trace
            .lines()
            .skip(1)
            .map(|row| row.split('\t').nth(4).unwrap())
            .collect();
        assert_eq!(hashes.len(), 170);
        for (i, hash) in hashes.iter().enumerate() {
            assert_eq!(*hash, expected[i], "{name} step {}", i + 1);
        }
        eprintln!("{name} {} steps, last hash {}", hashes.len(), hashes[169]);
        if let Some(old) = &reference {
            assert_eq!(old, &trace);
        } else {
            reference = Some(trace);
        }
    }
}
