//! 编辑器、独立播放器实窗和无头回放使用相同的按下、短按、释放序列。
use super::super::game_input::Route;
use super::*;
use crate::fixtures::static_project;
use std::{fs, process::Command, time::Duration};
use xgc_ui::{
    input::ModifiersState,
    native::{PhysicalKey as Key, ViewInput},
};
use xgc_world::{Camera, GlobalTransform, MeshRenderer, Script, Transform, World};

#[test]
#[ignore = "需要显卡、同批 XGC_PLAYER 和新的 XGC_WINDOWS_OUTPUT 目录"]
fn physical_keys_match_player_and_replay_at_three_widths() {
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    fs::create_dir(&out).unwrap();
    let project = static_project();
    let root = &project.0;
    let mut world = World::new();
    let eye = Transform {
        position: [0., 0., 5.],
        ..Default::default()
    };
    world.spawn((eye, GlobalTransform::from_local(&eye), Camera::default()));
    let transform = Transform::default();
    let object = world.spawn((
        transform,
        GlobalTransform::from_local(&transform),
        MeshRenderer {
            model: "builtin://cube".into(),
        },
        Script {
            paths: vec!["Scripts/probe.lua".into()],
        },
    ));
    let id = world.entity(object).unwrap();
    // 静态 HUD 与逐步移动的网格同帧比较，避免仅靠世界哈希漏掉相机或合成差异。
    world.spawn((
        xgc_world::UiElement {
            text: "Test".into(),
            kind: "button".into(),
            anchor_min: [0., 0.],
            anchor_max: [0., 0.],
            offset_min: [12., 12.],
            offset_max: [158., 76.],
            background: [0.05, 0.66, 0.23, 1.],
            ..Default::default()
        },
        xgc_world::UiLayout::default(),
        xgc_world::UiInteraction::default(),
    ));
    fs::create_dir_all(root.join("Scripts")).unwrap();
    fs::write(
        root.join("Scripts/probe.lua"),
        r#"
        local x, y = 0, 0
        function update(ctx)
            if key_down(ctx, "W") then x = x + 0.25 end
            if key_pressed(ctx, "Space") then y = y + 0.5 end
            set_pos(ctx, x, y, 0)
        end
    "#,
    )
    .unwrap();
    xgc_store::save_world(&root.join("showcase.json"), &world.world_data()).unwrap();
    let file = out.join("input.txt");
    fs::write(
        &file,
        "frames 4\n1 W down\n2 Space down\n2 Space up\n4 W up\n",
    )
    .unwrap();
    for name in ["headless", "window"] {
        let mut launch = Command::new(std::env::var_os("XGC_PLAYER").unwrap());
        launch.arg(root);
        if name == "headless" {
            launch.arg("4");
        }
        let result = launch
            .arg("--replay")
            .arg(&file)
            .arg(out.join(name))
            .args(["--capture", "1,2,3,4"])
            .output()
            .unwrap();
        assert!(
            result.status.success(),
            "{}",
            String::from_utf8_lossy(&result.stderr)
        );
    }
    let trace = fs::read_to_string(out.join("window/trace.txt")).unwrap();
    assert_eq!(
        trace,
        fs::read_to_string(out.join("headless/trace.txt")).unwrap()
    );
    let hashes: Vec<_> = trace
        .lines()
        .skip(1)
        .map(|l| l.split('\t').nth(4).unwrap())
        .collect();
    assert_eq!(hashes.len(), 4);
    let mut gpu = GpuContext::headless().unwrap();
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    let fonts = fonts::install(fonts::Sources::WithSystem).unwrap();
    for size in [[1280, 720], [1440, 900], [1920, 1080]] {
        let mut state = EditorState::load(root, false).unwrap();
        state.select(Some(id));
        let before = state.world().world_data();
        let mut frame = Snapshot::new(state, gpu, &fonts, size).unwrap();
        let game = frame.workspace.primary(Kind::Game);
        if size[0] == 1280 {
            frame.workspace.show(game).unwrap();
        } else {
            let scene = frame.workspace.primary(Kind::Scene);
            frame
                .workspace
                .place(
                    game,
                    crate::workspace::Place::Split(scene, crate::workspace::Side::Right),
                )
                .unwrap();
        }
        frame
            .dock
            .sync(
                &mut frame.tree,
                &mut frame.workspace,
                &mut |s, h| fonts.measure(s, h),
                |_, _| true,
            )
            .unwrap();
        frame.doc.control(Control::PlayStop).unwrap();
        frame.rgba().unwrap();
        if size[0] != 1280 {
            frame.inspect_pixels();
        }
        assert!(frame.doc.playback.input.focus(MAIN, &mut frame.tree));
        assert_eq!(frame.doc.game_size(), xgc_sim::DEFAULT_UI_VIEWPORT);
        let at = Instant::now();
        let dt = Duration::from_secs_f32(1. / 60.);
        frame.doc.update(at, &mut frame.bar.feedback);
        for (n, events) in [
            &[(Key::KeyW, true)][..],
            &[(Key::Space, true), (Key::Space, false)][..],
            &[][..],
            &[(Key::KeyW, false)][..],
        ]
        .into_iter()
        .enumerate()
        {
            for &(code, down) in events {
                let event = ViewInput::Key(code, ModifiersState::empty(), down, false);
                assert_eq!(
                    frame.doc.playback.input.route(
                        MAIN,
                        &mut frame.tree,
                        frame.doc.game.placement.as_ref(),
                        event
                    ),
                    Route::Consumed
                );
            }
            frame
                .doc
                .update(at + dt * (n as u32 + 1), &mut frame.bar.feedback);
            assert_eq!(frame.doc.state.play_log.step, n as u64 + 1);
            frame.rgba().unwrap();
            let rgba = frame.game_pixels();
            let mut different = Vec::new();
            for name in ["window", "headless"] {
                let file = out.join(name).join(format!("frame-{}.png", n + 1));
                let mut reader = png::Decoder::new(fs::File::open(&file).unwrap())
                    .read_info()
                    .unwrap();
                let mut expected = vec![0; reader.output_buffer_size()];
                let info = reader.next_frame(&mut expected).unwrap();
                assert_eq!([info.width, info.height], frame.doc.game_size());
                assert_eq!(info.buffer_size(), rgba.len());
                let changed = rgba.iter().zip(&expected).filter(|(a, b)| a != b).count();
                eprintln!(
                    "rgba width={} step={} reference={name} different={changed}",
                    size[0],
                    n + 1
                );
                different.push(changed);
            }
            assert_eq!(different, [0, 0]);
            let hash = format!("{:016x}", frame.doc.state.world().state_hash());
            assert_eq!(hash, hashes[n]);
            let pos = frame.doc.state.entity_position(id).unwrap();
            assert_eq!(
                pos,
                [
                    0.25 * (n + 1).min(3) as f32,
                    if n > 0 { 0.5 } else { 0. },
                    0.
                ]
            );
            eprintln!("width={} step={} state={hash} pos={pos:?}", size[0], n + 1);
        }
        frame.doc.control(Control::PlayStop).unwrap();
        assert_eq!(frame.doc.state.world().world_data(), before);
        assert_eq!(frame.doc.state.selected(), Some(id));
        gpu = frame.doc.gpu;
    }
}
