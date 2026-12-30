//! 用相同的属性控件和模拟器检查发射器编辑与隔离播放。
use super::{egui, key, text, unsaved::click, visible_text, EditorState, HierarchyUi, World};
use xgc_world::{
    EmissionShape, GlobalTransform, ParticleBlend, ParticleConfig, ParticleEmitter, Transform,
};

mod curves;

fn panel(emitter: ParticleEmitter, pose: bool) -> HierarchyUi<'static> {
    let mut world = World::new();
    let key = if pose {
        world.spawn((emitter, Transform::default(), GlobalTransform::default()))
    } else {
        world.spawn((emitter,))
    };
    let id = world.entity(key);
    let mut ui = HierarchyUi::new(world, 1280);
    ui.app.state.select(id);
    ui.app.field_query = "particle".into();
    ui
}

#[test]
fn particle_curve_runtime_reaches_authored_middle_key_and_replays() {
    let mut world = World::new();
    let key=world.spawn((GlobalTransform::default(),ParticleEmitter{
        emitting:false,seed:41,lifetime:[1.,1.],config:"(start_size:0.1,end_size:0.1,keys:[(age:0.5,size:0.75,color:(1.0,0.25,0.125,1.0))])".into(),
        ..Default::default()
    }));
    let id = world.entity(key).unwrap();
    let replay = || {
        let mut sim = xgc_sim::ParticleSystem::new();
        sim.request_burst(id, 3);
        let mut rows = vec![];
        for _ in 0..3 {
            sim.update(0.25, &world);
            rows.push(sim.quads().to_vec());
        }
        rows
    };
    let path = replay();
    assert_eq!(path, replay());
    assert_eq!(path[1][0].size, 0.75);
    assert_eq!(path[1][0].color, [1., 0.25, 0.125, 1.]);
    assert!(path[0][0].size < 0.75 && path[2][0].size < 0.75);
}

#[test]
fn particle_curve_open_from_selected_emitter_without_creating_an_edit() {
    let mut ui = panel(ParticleEmitter::default(), true);
    click(&mut ui, "Edit Curves");
    text(&ui.frame(vec![]), "Particle Curves");
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

fn emitter(state: &EditorState) -> &ParticleEmitter {
    let w = state.world();
    w.get(w.key(state.selected().unwrap()).unwrap()).unwrap()
}

#[test]
fn appearance_and_shape_write_only_the_snapshot_with_undo() {
    let original = ParticleEmitter {
        rate: 12.5,
        seed: 9007199254740993,
        config: ParticleEmitter::config_ron(&ParticleConfig {
            blend: ParticleBlend::Alpha,
            end_color: [1.3, 0.2, 0.25, 0.],
            ..Default::default()
        }),
        ..Default::default()
    };
    let mut ui = panel(original.clone(), true);
    let before = ui.app.state.world().world_data();
    ui.app.field_query = "Blend".into();
    click(&mut ui, "Alpha");
    click(&mut ui, "Additive");
    let mut expected = original.resolved();
    expected.blend = ParticleBlend::Additive;
    assert_eq!(emitter(&ui.app.state).resolved(), expected);
    assert_eq!(emitter(&ui.app.state).seed, 9007199254740993);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), before);
    ui.app.field_query = "shape".into();
    click(&mut ui, "Sphere");
    click(&mut ui, "Box");
    assert!(matches!(
        emitter(&ui.app.state).resolved().shape,
        EmissionShape::Box { .. }
    ));
    text(&ui.frame(vec![]), "Half extents (m)");
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn lifetime_limits_stop_the_left_endpoint_at_the_right_one() {
    let mut ui = panel(
        ParticleEmitter {
            lifetime: [1.24, 1.25],
            ..Default::default()
        },
        true,
    );
    ui.app.field_query = "Lifetime".into();
    let screen = ui.frame(vec![]);
    text(&screen, "Lifetime (s)");
    text(&screen, "to");
    click(&mut ui, "1.24");
    ui.frame(vec![key(egui::Key::ArrowUp)]);
    assert_eq!(emitter(&ui.app.state).lifetime, [1.25; 2]);
    ui.frame(vec![key(egui::Key::ArrowUp)]);
    assert_eq!(emitter(&ui.app.state).lifetime, [1.25; 2]);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(emitter(&ui.app.state).lifetime, [1.24, 1.25]);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn missing_pose_and_invalid_snapshot_cannot_be_silently_replaced() {
    let mut ui = panel(
        ParticleEmitter {
            config: "(shape:Broken)".into(),
            ..Default::default()
        },
        false,
    );
    let before = ui.app.state.world().world_data();
    let screen = ui.frame(vec![]);
    text(&screen, "Add World Transform");
    text(&screen, "Check the raw configuration first");
    assert!(visible_text(&screen, "Sphere").is_none());
    assert_eq!(ui.app.state.world().world_data(), before);
    click(&mut ui, "Add World Transform");
    text(&ui.frame(vec![]), "Preview");
    assert_eq!(emitter(&ui.app.state).config, "(shape:Broken)");
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ui.app.state.world().world_data(), before);
}

#[test]
fn preview_one_step_is_not_play_or_an_edit() {
    let mut ui = panel(ParticleEmitter::default(), true);
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Tick");
    let frame = ui.frame(vec![]);
    text(&frame, "1 live");
    text(&frame, "Resume");
    assert!(!ui.app.state.is_playing());
    assert!(ui.app.state.particle_quads().is_empty());
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
fn raw_extension_keys_cannot_be_lost_by_a_visual_edit() {
    for raw in [
        "(shape:Sphere(radius:0.2,extra:1))",
        "(blend:Alpha,extra:0.1)",
        "(drag:-3.0)",
    ] {
        let mut ui = panel(
            ParticleEmitter {
                config: raw.into(),
                ..Default::default()
            },
            true,
        );
        ui.app.field_query = "Blend".into();
        let screen = ui.frame(vec![]);
        text(&screen, "Check the raw configuration first");
        assert!(visible_text(&screen, "Blend mode").is_none());
        assert_eq!(emitter(&ui.app.state).config, raw);
        assert!(!ui.app.state.is_dirty());
    }
}

#[test]
fn seed_edit_preserves_large_integers_and_rebuilds_the_paused_frame() {
    let mut ui = panel(
        ParticleEmitter {
            seed: 9007199254740992,
            ..Default::default()
        },
        true,
    );
    ui.app.field_query = "seed".into();
    click(&mut ui, "Tick");
    let first = ui.app.particle_preview.as_ref().unwrap().quads().to_vec();
    assert_eq!(first.len(), 1);
    click(&mut ui, "9007199254740992");
    ui.frame(vec![
        key(egui::Key::End),
        key(egui::Key::Backspace),
        egui::Event::Text("3".into()),
    ]);
    assert_eq!(emitter(&ui.app.state).seed, 9007199254740992);
    ui.frame(vec![key(egui::Key::Enter)]);
    assert_eq!(emitter(&ui.app.state).seed, 9007199254740993);
    let changed = ui.app.particle_preview.as_ref().unwrap().quads();
    assert_eq!(changed.len(), 1);
    assert_ne!(changed, first);
    assert!(ui.app.state.undo().unwrap());
    ui.frame(vec![]);
    assert_eq!(ui.app.particle_preview.as_ref().unwrap().quads(), first);
    ui.app.state.play(Default::default()).unwrap();
    let screen = ui.frame(vec![]);
    assert!(ui.app.particle_preview.is_none());
    assert!(visible_text(&screen, "Restart").is_none());
    ui.app.state.stop();
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
}

#[test]
fn alpha_edit_retains_linear_color_at_zero_opacity() {
    let c = ParticleConfig {
        end_color: [1.8, 0.32, 0.11, 0.],
        ..Default::default()
    };
    let mut ui = panel(
        ParticleEmitter {
            config: ParticleEmitter::config_ron(&c),
            ..Default::default()
        },
        true,
    );
    ui.app.field_query = "End color".into();
    click(&mut ui, "0.00");
    ui.frame(vec![key(egui::Key::ArrowUp)]);
    assert_eq!(
        emitter(&ui.app.state).resolved().end_color,
        [1.8, 0.32, 0.11, 0.01]
    );
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(emitter(&ui.app.state).resolved(), c);
}

#[test]
fn timeline_shows_the_rendered_frame_on_step_and_scrub() {
    let mut ui = panel(ParticleEmitter::default(), true);
    let first = click(&mut ui, "Tick");
    let t = text(&first, "0.02 s");
    text(&first, "1 live");
    let step = text(&first, "Tick");
    let middle = egui::pos2(step.x - 76., t.y);
    ui.frame(vec![egui::Event::PointerMoved(middle)]);
    ui.button(middle, true);
    let dragged = ui.frame(vec![egui::Event::PointerMoved(
        middle + egui::vec2(22., 0.),
    )]);
    let count = ui.app.particle_preview.as_ref().unwrap().quads().len();
    assert!(count > 1);
    text(&dragged, &format!("{count} live"));
    let left = egui::pos2(t.x - 174., t.y);
    ui.frame(vec![egui::Event::PointerMoved(left)]);
    ui.button(left, false);
    let back = ui.frame(vec![]);
    text(&back, "0.00 s");
    text(&back, "0 live");
    text(&back, "Resume");
    click(&mut ui, "Tick");
    assert_eq!(ui.app.particle_preview.as_ref().unwrap().quads().len(), 1);
    ui.app.state.select(None);
    ui.frame(vec![]);
    assert!(ui.app.particle_preview.is_none() && !ui.app.state.is_dirty());
}

#[test]
fn snapshot_needs_explicit_valid_apply_and_undo_restores_raw_text() {
    let original = "(drag:0.4)";
    let mut ui = panel(
        ParticleEmitter {
            config: original.into(),
            ..Default::default()
        },
        true,
    );
    ui.app.field_query = "config".into();
    click(&mut ui, "Raw configuration");
    let replace = |ui: &mut HierarchyUi<'_>, old: &str, new: &str| {
        click(ui, old);
        let mut all = key(egui::Key::A);
        if let egui::Event::Key { modifiers, .. } = &mut all {
            *modifiers = egui::Modifiers::COMMAND;
        }
        ui.frame(vec![all, egui::Event::Paste(new.into())]);
    };
    replace(&mut ui, original, "(drag:");
    click(&mut ui, "Apply Config");
    assert_eq!(emitter(&ui.app.state).config, original);
    assert!(!ui.app.state.can_undo());
    let changed = "(shape:Point,drag:1.5)";
    replace(&mut ui, "(drag:", changed);
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Apply Config");
    assert_eq!(emitter(&ui.app.state).config, changed);
    assert_eq!(emitter(&ui.app.state).resolved().drag, 1.5);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(emitter(&ui.app.state).config, original);
    assert!(!ui.app.state.can_undo());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_PARTICLE_OUTPUT。只修改内存草稿"]
fn particle_preview_at_three_widths() {
    use super::{
        gpu::{frames, press},
        EditorApp, EntityId,
    };
    use std::path::PathBuf;
    use xgc_sim::{ParticleSystem, FIXED_DT};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_PARTICLE_OUTPUT").unwrap());
    for width in [1280, 1440, 1920] {
        let shot = |name: &str| dir.join(format!("{name}-{width}.png"));
        let state = EditorState::load(&root, false).unwrap();
        let before = state.world().world_data();
        let mut frame = frames(width);
        let mut app = EditorApp::new(state, Default::default());
        let mut reference = ParticleSystem::new();
        for _ in 0..120 {
            reference.update(FIXED_DT, app.state.world());
        }
        for (id, blend, name) in [
            (34, ParticleBlend::Alpha, "smoke"),
            (33, ParticleBlend::Additive, "torch"),
        ] {
            app.state.select(Some(EntityId::from_raw(id)));
            app.field_query = "particle".into();
            let (idle, area) = frame(&mut app, vec![], None);
            let focus = text(&idle, "Frame");
            press(width, &mut frame, &mut app, "Preview", None);
            press(width, &mut frame, &mut app, "Freeze", None);
            let expected: Vec<_> = reference
                .quads()
                .iter()
                .copied()
                .filter(|q| q.blend == blend)
                .collect();
            assert!(!expected.is_empty());
            for _ in 0..2 {
                app.particle_preview.as_mut().unwrap().seek(120, false);
                for _ in 0..10 {
                    frame(&mut app, vec![], None);
                }
                assert_eq!(app.particle_preview.as_ref().unwrap().quads(), expected);
                press(width, &mut frame, &mut app, "Frame", None);
                let (screen, canvas) = frame(&mut app, vec![], Some(&shot(name)));
                assert_eq!(canvas, area);
                assert_eq!(text(&screen, "Frame"), focus);
                text(&screen, "2.00 s");
                text(&screen, &format!("{} live", expected.len()));
                press(width, &mut frame, &mut app, "Restart", None);
                assert!(app.particle_preview.as_ref().unwrap().quads().is_empty());
            }
            app.field_query = "Appearance".into();
            press(
                width,
                &mut frame,
                &mut app,
                "Reset",
                Some(&shot(&format!("{name}-color"))),
            );
            assert!(app.particle_preview.is_none());
            frame(&mut app, vec![], Some(&shot(&format!("{name}-stop"))));
            assert!(!app.state.is_playing() && !app.state.is_dirty() && !app.state.can_undo());
            assert!(app.state.particle_quads().is_empty());
            assert_eq!(app.state.world().world_data(), before);
        }
    }
}
