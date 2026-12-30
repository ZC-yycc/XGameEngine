//! 对比真实有效值，写入各自的配置，其他发射器的曲线与精确种子不可移植过来。
use super::{
    click, egui, emitter, id, key, open, pair, text, visible_text, HierarchyUi, ParticleEmitter,
};
use xgc_world::ParticleConfig;

fn source(raw: &str) -> ParticleEmitter {
    ParticleEmitter {
        config: raw.into(),
        ..Default::default()
    }
}

fn read(ui: &HierarchyUi<'_>, n: u64) -> ParticleConfig {
    ParticleConfig::parse_for_edit(&emitter(&ui.app.state, n).config).unwrap()
}

#[test]
fn inspector_mixed_particle_settings_copy_one_field_and_undo_once() {
    let mut ui = pair(
        source("(drag:0.7,shape:Point)"),
        source(
            "(drag:2.5,seed:9007199254740993,keys:[(age:0.4,size:2.0,color:(0.0,0.0,0.0,0.8))])",
        ),
    );
    let initial = ui.app.state.world().world_data();
    let mut expected = read(&ui, 1);
    open(&mut ui, "Drag");
    text(&ui.frame(vec![]), "Mixed");
    click(&mut ui, "Use #0");
    expected.drag = 0.7;
    assert_eq!(read(&ui, 1), expected);
    assert_eq!(emitter(&ui.app.state, 0).config, "(drag:0.7,shape:Point)");
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == initial);
}

#[test]
fn inspector_mixed_particle_settings_zero_direction_cannot_reset_an_axis_silently() {
    let mut ui = pair(source("(direction:(0.01,0.0,0.0))"), source(""));
    click(&mut ui, "Fire");
    ui.app.field_query = "direction".into();
    let before = ui.app.state.world().world_data();
    click(&mut ui, "0.01");
    ui.frame(vec![key(egui::Key::ArrowDown)]);
    ui.frame(vec![key(egui::Key::Enter)]);
    assert!(
        ui.app.state.world().world_data() == before,
        "零方向会导致静默改写成 +Y"
    );
    assert!(!ui.app.state.can_undo());
}

#[test]
fn inspector_mixed_particle_settings_bad_source_stops_the_entire_group() {
    let mut ui = pair(source("(drag:0.2)"), source("(future:9)"));
    let initial = ui.app.state.world().world_data();
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("drag".into())]);
    click(&mut ui, "Drag");
    let out = ui.frame(vec![]);
    text(&out, "Invalid configuration on #1");
    assert!(visible_text(&out, "Reset Field").is_none() && visible_text(&out, "Use #0").is_none());
    assert!(ui.app.state.world().world_data() == initial && !ui.app.state.can_undo());
    click(&mut ui, "Inspect #1");
    assert_eq!(ui.app.state.selected(), Some(id(1)));
    assert!(!ui.app.state.can_undo());
}

#[test]
fn inspector_mixed_particle_settings_reset_each_parameter_preserves_unrelated_values() {
    use xgc_world::{EmissionShape, ParticleBlend};
    let custom = ParticleConfig {
        start_size: 0.43,
        end_size: 0.89,
        end_color: [1., 5., 0.1, 0.3],
        drag: 1.4,
        spread: 39.,
        duration: 1.,
        looping: false,
        shape: EmissionShape::Sphere { radius: 1.4 },
        blend: ParticleBlend::Alpha,
        direction: [1., 0., 0.],
        seed: 9007199254740993,
        ..Default::default()
    };
    let default = ParticleConfig::default();
    for label in [
        "Start radius (m)",
        "End radius (m)",
        "End color",
        "Blend mode",
        "Shape",
        "Half extents (m)",
        "Radius (m)",
        "Direction",
        "Half angle (°)",
        "Drag",
        "Duration (s)",
        "Loop",
    ] {
        let mut first = custom.clone();
        let mut second = custom.clone();
        second.seed = 5;
        if label == "Shape" || label == "Half extents (m)" {
            first.shape = EmissionShape::Box {
                half_extents: [1., 2., 3.],
            };
            second.shape = EmissionShape::Box {
                half_extents: [8., 9., 1.],
            };
        }
        let mut ui = pair(
            source(&ParticleEmitter::config_ron(&first)),
            source(&ParticleEmitter::config_ron(&second)),
        );
        let before = ui.app.state.world().world_data();
        open(&mut ui, label);
        click(&mut ui, "Reset Field");
        for (i, mut row) in [first, second].into_iter().enumerate() {
            match label {
                "Start radius (m)" => row.start_size = default.start_size,
                "End radius (m)" => row.end_size = default.end_size,
                "End color" => row.end_color = default.end_color,
                "Blend mode" => row.blend = default.blend,
                "Shape" | "Radius (m)" => row.shape = default.shape,
                "Half extents (m)" => {
                    row.shape = EmissionShape::Box {
                        half_extents: [0.5; 3],
                    }
                }
                "Direction" => row.direction = default.direction,
                "Half angle (°)" => row.spread = default.spread,
                "Drag" => row.drag = default.drag,
                "Duration (s)" => row.duration = 0.,
                "Loop" => row.looping = true,
                _ => unreachable!(),
            }
            assert_eq!(read(&ui, i as u64), row, "{label}");
        }
        click(&mut ui, "Reset Field");
        click(&mut ui, "Undo");
        assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    }
}

#[test]
fn inspector_mixed_particle_settings_axes_opacity_and_whole_group_validation() {
    for (field, before) in [
        ("Direction", "0.01"),
        ("Half extents (m)", "0.75"),
        ("End color", "0.25"),
    ] {
        let mut ui=pair(source("(shape:Box(half_extents:(0.75,0.8,1.0)),direction:(0.01,1.0,0.0),end_color:(1.0,3.0,0.0,0.25))"),
            source("(shape:Box(half_extents:(1.0,4.0,2.0)),direction:(1.0,0.0,0.0),end_color:(4.0,0.0,8.0,0.75))"));
        let start = ui.app.state.world().world_data();
        open(&mut ui, field);
        click(&mut ui, before);
        ui.frame(vec![key(egui::Key::ArrowDown)]);
        ui.frame(vec![key(egui::Key::Enter)]);
        if field == "Direction" {
            let msg = ui.app.status.as_deref().unwrap();
            assert!(msg.contains("#1") && msg.contains("Direction"), "{msg}");
            assert!(!ui.app.state.can_undo() && ui.app.state.world().world_data() == start);
            click(&mut ui, "Use #0");
            assert_eq!(read(&ui, 1).direction, [0.01, 1., 0.]);
        } else if field == "End color" {
            assert_eq!(read(&ui, 1).end_color, [4., 0., 8., 0.24]);
        } else {
            assert_eq!(
                read(&ui, 1).shape,
                xgc_world::EmissionShape::Box {
                    half_extents: [0.74, 4., 2.]
                }
            );
        }
        click(&mut ui, "Undo");
        assert!(ui.app.state.world().world_data() == start);
    }
}

#[test]
fn inspector_mixed_particle_settings_shape_and_duration_require_active_targets() {
    let mut ui = pair(
        source("(duration:2.0,shape:Sphere(radius:0.75))"),
        source("(shape:Point)"),
    );
    let initial = ui.app.state.world().world_data();
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("config.radius".into())]);
    click(&mut ui, "Radius (m)");
    text(&ui.frame(vec![]), "Inactive on #1");
    assert!(visible_text(&ui.frame(vec![]), "Use #0").is_none());
    let mut ui = pair(
        source("(duration:2.0,shape:Sphere(radius:0.75))"),
        source("(shape:Point)"),
    );
    open(&mut ui, "Shape");
    click(&mut ui, "Use #0");
    assert_eq!(
        read(&ui, 0).shape,
        xgc_world::EmissionShape::Sphere { radius: 0.75 }
    );
    assert_eq!(read(&ui, 1).shape, ParticleConfig::default().shape);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == initial);
    let mut ui = pair(source("(duration:2.0,looping:false)"), source(""));
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("loop".into())]);
    click(&mut ui, "Loop");
    text(&ui.frame(vec![]), "Inactive on #1");
    assert!(!ui.app.state.can_undo());
}

#[test]
fn inspector_mixed_particle_settings_draft_blocks_new_write_and_can_be_found() {
    let mut ui = pair(source("(drag:0.4)"), source("(drag:0.7)"));
    click(&mut ui, "Fire");
    ui.app.field_query = "config".into();
    click(&mut ui, "Raw configuration");
    click(&mut ui, "(drag:0.4)");
    let mut all = key(egui::Key::A);
    if let egui::Event::Key { modifiers, .. } = &mut all {
        *modifiers = egui::Modifiers::COMMAND;
    }
    ui.frame(vec![all, egui::Event::Paste("(drag:3.0)".into())]);
    super::super::super::parenting::extend(&mut ui, "Smoke", false);
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("drag".into())]);
    click(&mut ui, "Drag");
    text(&ui.frame(vec![]), "Finish the raw draft on #0");
    assert!(visible_text(&ui.frame(vec![]), "Reset Field").is_none());
    click(&mut ui, "Inspect #0");
    assert_eq!(ui.app.state.selected(), Some(id(0)));
    text(&ui.frame(vec![]), "(drag:3.0)");
    click(&mut ui, "Apply Config");
    assert_eq!(read(&ui, 0).drag, 3.);
    assert_eq!(emitter(&ui.app.state, 1).config, "(drag:0.7)");
}

#[test]
fn inspector_mixed_particle_settings_blend_survives_play_and_reopen() {
    use super::{run, EditorState, World};
    use xgc_world::{GlobalTransform, ParticleBlend, Transform};
    let tmp = super::super::static_project();
    let mut w = World::new();
    for (label, raw) in [
        ("Torch", "(blend:Additive,drag:0.7)"),
        ("Smoke", "(blend:Alpha)"),
        ("Other", "(blend:Additive)"),
    ] {
        w.spawn((
            super::super::super::name(label),
            Transform::default(),
            GlobalTransform::default(),
            source(raw),
        ));
    }
    xgc_store::save_world(&tmp.0.join("showcase.json"), &w.world_data()).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    super::group(&mut ui, 0, 1);
    let before = run(&mut ui.app.state);
    assert_eq!(before.len(), 3);
    let mut expected = before.clone();
    expected
        .iter_mut()
        .find(|q| q.emitter == id(0))
        .unwrap()
        .blend = ParticleBlend::Alpha;
    assert_ne!(expected, before);
    open(&mut ui, "Blend mode");
    click(&mut ui, "Use #1");
    assert_eq!(run(&mut ui.app.state), expected);
    click(&mut ui, "Undo");
    assert_eq!(run(&mut ui.app.state), before);
    click(&mut ui, "Redo");
    click(&mut ui, "Save");
    let mut reopened = EditorState::open(&tmp.0).unwrap();
    assert_eq!(run(&mut reopened), expected);
    assert_eq!(emitter(&reopened, 1).config, "(blend:Alpha)");
    assert_eq!(emitter(&reopened, 2).config, "(blend:Additive)");
}

#[test]
#[ignore = "实际 GPU 与只读 XGame，需要 XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn inspector_mixed_particle_settings_at_three_widths() {
    use super::super::super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    use super::{simulate, EditorState};
    use std::{path::PathBuf, time::Instant};
    use xgc_world::ParticleBlend;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("settings-{name}-{w}.png"));
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        app.object_query = "t:particle.emitter".into();
        app.state.select_many(vec![id(33), id(34)]);
        let original = app.state.world().world_data();
        let before = simulate(&app.state);
        let smoke = emitter(&app.state, 34).clone();
        let mut frame = frames_at(w, h, Instant::now);
        press(w, &mut frame, &mut app, "Search common properties", None);
        frame(&mut app, vec![egui::Event::Text("blend mode".into())], None);
        press(w, &mut frame, &mut app, "Blend mode", None);
        press(w, &mut frame, &mut app, "Use #34", Some(&shot("mixed")));
        frame(&mut app, vec![], Some(&shot("same")));
        assert_eq!(emitter(&app.state, 34), &smoke);
        let mut expected = before.clone();
        assert!(expected.iter().all(|v| !v.is_empty()));
        for q in &mut expected[0] {
            assert_eq!(q.blend, ParticleBlend::Additive);
            q.blend = ParticleBlend::Alpha;
        }
        eprintln!(
            "{w} frame 120, additive -> alpha on {} torch quads, {} smoke quads unchanged",
            expected[0].len(),
            expected[1].len()
        );
        assert_eq!(simulate(&app.state), expected);
        press(w, &mut frame, &mut app, "Reset Field", None);
        frame(&mut app, vec![], Some(&shot("reset")));
        assert!(simulate(&app.state)
            .iter()
            .flatten()
            .all(|q| q.blend == ParticleBlend::Additive));
        press(w, &mut frame, &mut app, "Undo", None);
        assert_eq!(simulate(&app.state), expected);
        press(w, &mut frame, &mut app, "Undo", None);
        assert_eq!(simulate(&app.state), before);
        assert!(app.state.world().world_data() == original && !app.state.is_dirty());

        // 只污染独立内存副本，必须能从禁写提示回到原文。
        let world = app.state.world_mut().unwrap();
        let key = world.key(id(34)).unwrap();
        world.get_mut::<ParticleEmitter>(key).unwrap().config = "(future:9)".into();
        press(
            w,
            &mut frame,
            &mut app,
            "Inspect #34",
            Some(&shot("blocked")),
        );
        let (screen, _) = frame(&mut app, vec![], Some(&shot("source")));
        assert_eq!(app.state.selected(), Some(id(34)));
        text(&screen, "Check the raw configuration first");
        // world_mut 注入无效原文本身占一步，定位不能再产生额外编辑。
        assert_eq!(emitter(&app.state, 34).config, "(future:9)");
        press(w, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == original && !app.state.can_undo());
    }
}
