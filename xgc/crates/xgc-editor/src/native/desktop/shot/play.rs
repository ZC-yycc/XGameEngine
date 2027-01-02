//! 正式截图与实窗共用同一个文档。重绘前后均不得推进固定步。
use super::*;

#[test]
#[ignore = "需要显卡，单线程执行"]
fn play_redraw_does_not_step_or_replace_the_authoring_camera() {
    let gpu = GpuContext::headless().unwrap();
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    let fonts = fonts::install(fonts::Sources::WithSystem).unwrap();
    let mut frame = Snapshot::new(EditorState::demo(), gpu, &fonts, [1280, 720]).unwrap();
    let original = frame.rgba().unwrap();
    let state = &mut frame.doc.state;
    let world = state.world().world_data();
    let camera = state.scene_view().unwrap().orbit.view([1280, 720]);
    state.play(Default::default()).unwrap();
    frame.doc.changed();
    for _ in 0..2 {
        frame.rgba().unwrap();
        assert_eq!(frame.doc.state.play_log.step, 0);
    }
    frame.doc.state.pause();
    frame.doc.state.step().unwrap().unwrap();
    frame.rgba().unwrap();
    assert_eq!(frame.doc.state.play_log.step, 1);
    frame.doc.state.stop();
    frame.doc.changed();
    assert_eq!(frame.doc.state.world().world_data(), world);
    assert_eq!(
        frame
            .doc
            .state
            .scene_view()
            .unwrap()
            .orbit
            .view([1280, 720]),
        camera
    );
    let after = frame.rgba().unwrap();
    assert_eq!(
        original.iter().zip(&after).filter(|(a, b)| a != b).count(),
        0
    );
}

/// 使用同样的时刻，切换一个或两个视口，比较状态和两张真实纹理的变动。
fn run_clock(gpu: GpuContext, fonts: &Fonts, split: bool) -> (GpuContext, Vec<u64>) {
    use crate::workspace::{Place, Side};
    use std::time::Duration;
    use xgc_world::{Camera, GlobalTransform, MeshRenderer, Transform, Velocity, World};
    let mut world = World::new();
    let eye = Transform {
        position: [0., 0., 5.],
        ..Default::default()
    };
    world.spawn((eye, GlobalTransform::from_local(&eye), Camera::default()));
    let transform = Transform::default();
    let key = world.spawn((
        transform,
        GlobalTransform::from_local(&transform),
        Velocity {
            linear: [6., 0., 0.],
        },
        MeshRenderer {
            model: "builtin://cube".into(),
        },
    ));
    let id = world.entity(key).unwrap();
    let mut frame = Snapshot::new(EditorState::new(world), gpu, fonts, [1440, 900]).unwrap();
    let scene = frame.workspace.primary(Kind::Scene);
    let game = frame.workspace.primary(Kind::Game);
    if split {
        frame
            .workspace
            .place(game, Place::Split(scene, Side::Right))
            .unwrap();
        frame
            .dock
            .sync(
                &mut frame.tree,
                &mut frame.workspace,
                &mut |s, h| fonts.measure(s, h),
                |_, _| true,
            )
            .unwrap();
    }
    let mut views = vec![scene];
    if split {
        views.push(game);
    }
    let pixels = |f: &Snapshot<'_>, rgba: &[u8]| {
        views
            .iter()
            .map(|id| {
                let body = f.dock.body(*id).unwrap();
                let rect = f.tree.geometry(body).unwrap().visible;
                assert!(rect.size()[0] > 100 && rect.size()[1] > 100);
                (rect.min[1]..rect.max[1])
                    .flat_map(|y| {
                        let at = ((y * 1440 + rect.min[0]) * 4) as usize;
                        &rgba[at..at + (rect.size()[0] * 4) as usize]
                    })
                    .copied()
                    .collect::<Vec<_>>()
            })
            .collect::<Vec<_>>()
    };
    frame.rgba().unwrap();
    let original = frame.doc.state.world().world_data();
    frame.doc.control(Control::PlayStop).unwrap();
    let at = Instant::now();
    let dt = Duration::from_secs_f32(1. / 60.);
    let mut states = Vec::new();
    let mut last = None;
    for n in 0..3 {
        let time = at + dt * n;
        let (next, changed) = frame.doc.update(time, &mut frame.bar.feedback);
        assert_eq!(next, Some(time + dt));
        assert_eq!(changed, n > 0);
        let rgba = frame.rgba().unwrap();
        let current = pixels(&frame, &rgba);
        if let Some(previous) = last.replace(current.clone()) {
            for (i, (a, b)) in previous.iter().zip(&current).enumerate() {
                assert!(a != b, "view {i} did not move");
            }
        }
        let state = &frame.doc.state;
        assert_eq!(state.play_log.step, u64::from(n));
        assert!((state.entity_position(id).unwrap()[0] - n as f32 * 0.1).abs() < 1e-5);
        states.push(state.world().state_hash());
        if split {
            frame.rgba().unwrap();
            assert_eq!(
                frame.doc.state.world().state_hash(),
                *states.last().unwrap()
            );
        }
    }
    frame.doc.control(Control::PauseResume).unwrap();
    let later = at + Duration::from_secs(10);
    assert!(!frame.doc.update(later, &mut frame.bar.feedback).1);
    frame.doc.control(Control::Step).unwrap();
    frame.rgba().unwrap();
    assert_eq!(frame.doc.state.play_log.step, 3);
    states.push(frame.doc.state.world().state_hash());
    frame.doc.control(Control::PlayStop).unwrap();
    assert_eq!(frame.doc.state.world().world_data(), original);
    (frame.doc.gpu, states)
}

#[test]
#[ignore = "需要显卡，单线程执行"]
fn scene_and_game_observe_one_application_clock() {
    let gpu = GpuContext::headless().unwrap();
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    let fonts = fonts::install(fonts::Sources::WithSystem).unwrap();
    let (gpu, single) = run_clock(gpu, &fonts, false);
    let (_, dual) = run_clock(gpu, &fonts, true);
    assert_eq!(single, dual);
    eprintln!("single={single:?} dual={dual:?}");
}
