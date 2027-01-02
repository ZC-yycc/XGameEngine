//! 编辑器、独立播放器实窗和无头回放使用相同的按下、短按、释放序列。
use super::super::game_input::Route;
use super::*;
use crate::{fixtures::static_project, game_view::GameView};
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
        frame.workspace.show(game).unwrap();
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
        assert!(frame.doc.playback.input.focus(MAIN, &mut frame.tree));
        let area = frame
            .tree
            .geometry(frame.dock.body(game).unwrap())
            .unwrap()
            .visible;
        let [x, y] = area.min;
        let [w, h] = area.size();
        let rect = [x as f32, y as f32, w as f32, h as f32];
        let image = GameView::default()
            .place(rect, rect, area.size(), 1., Default::default())
            .unwrap();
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
                    frame
                        .doc
                        .playback
                        .input
                        .route(MAIN, &mut frame.tree, Some(&image), event),
                    Route::Consumed
                );
            }
            frame
                .doc
                .update(at + dt * (n as u32 + 1), &mut frame.bar.feedback);
            assert_eq!(frame.doc.state.play_log.step, n as u64 + 1);
            frame.rgba().unwrap();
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
