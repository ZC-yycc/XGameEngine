use super::{click, egui, emitter, key, panel, text, ParticleEmitter};
use xgc_reflect::{Component, Value};

#[test]
fn particle_curve_draft_survives_visual_changes_and_rejects_stale_apply() {
    let mut ui = panel(
        ParticleEmitter {
            config: "(drag:0.4)".into(),
            ..Default::default()
        },
        true,
    );
    let id = ui.app.state.selected().unwrap();
    ui.app.field_query = "config".into();
    click(&mut ui, "Raw configuration");
    click(&mut ui, "(drag:0.4)");
    let mut all = key(egui::Key::A);
    if let egui::Event::Key { modifiers, .. } = &mut all {
        *modifiers = egui::Modifiers::COMMAND;
    }
    ui.frame(vec![all, egui::Event::Paste("(drag:1.5)".into())]);
    text(&ui.frame(vec![]), "(drag:1.5)");
    ui.app
        .state
        .edit_field(
            id,
            ParticleEmitter::ID.0,
            "config",
            Value::String("(drag:0.8)".into()),
        )
        .unwrap();
    text(&ui.frame(vec![]), "(drag:1.5)");
    click(&mut ui, "Apply Config");
    assert_eq!(emitter(&ui.app.state).config, "(drag:0.8)");
    assert!(!ui.app.can_leave_project());
    ui.app.state.select(None);
    ui.frame(vec![]);
    click(&mut ui, "Return to Emitter");
    assert_eq!(ui.app.state.selected(), Some(id));
    assert!(ui.app.state.undo().unwrap());
    click(&mut ui, "Apply Config");
    assert_eq!(emitter(&ui.app.state).config, "(drag:1.5)");
    assert!(ui.app.can_leave_project());
}
#[test]
fn particle_curve_drag_is_one_undo_and_keeps_authored_keys_on_disk() {
    let mut ui = panel(
        ParticleEmitter {
            start_color: [3., 0.5, 0.4, 1.],
            config: "(drag:0.4)".into(),
            ..Default::default()
        },
        true,
    );
    let id = ui.app.state.selected();
    let c = emitter(&ui.app.state).resolved();
    click(&mut ui, "Edit Curves");
    click(&mut ui, "Add Key");
    ui.frame(vec![]);
    let area = ui.app.windows.curve_area();
    let k = c.appearance_at(0.5);
    let original = emitter(&ui.app.state).config.clone();
    assert_eq!(emitter(&ui.app.state).resolved().keys, [k]);
    let a = egui::pos2(
        area.center().x,
        area.bottom() - area.height() * k.size / 0.25,
    );
    let b = egui::pos2(
        area.left() + area.width() * 0.6,
        area.top() + area.height() * 0.2,
    );
    for cancel in [true, false] {
        ui.frame(vec![egui::Event::PointerMoved(a)]);
        ui.button(a, true);
        for t in [0.25, 0.5, 1.0] {
            ui.frame(vec![egui::Event::PointerMoved(a.lerp(b, t))]);
        }
        assert_eq!(emitter(&ui.app.state).config, original);
        if cancel {
            ui.frame(vec![key(egui::Key::Escape)]);
        }
        ui.button(b, false);
        if cancel {
            assert_eq!(emitter(&ui.app.state).config, original);
        }
    }
    let changed = emitter(&ui.app.state).resolved();
    eprintln!(
        "area={area:?} from={a:?} to={b:?} key={:?}",
        changed.keys[0]
    );
    assert!(
        (changed.keys[0].age - 0.6).abs() < 0.001 && (changed.keys[0].size - 0.2).abs() < 0.001
    );
    assert_eq!(changed.keys[0].color, k.color);
    assert_eq!(changed.drag, 0.4);
    let temp = crate::scratch::Scratch::new();
    let file = temp.0.join("particle.json");
    ui.app.state.save_as(&file).unwrap();
    let mut state = crate::EditorState::open(&file).unwrap();
    state.select(id);
    assert_eq!(emitter(&state).resolved(), changed);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(emitter(&ui.app.state).config, original);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(emitter(&ui.app.state).config, "(drag:0.4)");
    assert!(!ui.app.state.can_undo());
}

#[test]
fn particle_curve_rejects_reordered_duplicate_or_unknown_keys() {
    use xgc_world::ParticleConfig;
    let k = "(age:0.4,size:0.3,color:(0.1,0.2,0.3,0.4))";
    let earlier = k.replace("age:0.4", "age:0.2");
    for text in [
        format!("{k},{earlier}"),
        format!("{k},{k}"),
        k.replace("age:0.4", "age:1.0"),
        k.replace("age:", "unused:42,age:"),
        k.replace("size:0.3", "size:-1.0"),
    ] {
        let raw = format!("(keys:[{text}])");
        assert!(ParticleConfig::parse_for_edit(&raw).is_err(), "{raw}");
    }
}
#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_PARTICLE_OUTPUT。只改内存场景"]
fn particle_curve_preview_and_docking_at_three_widths() {
    use super::super::{
        gpu::{frames_at, pointer, press},
        EditorApp, EditorState, EntityId,
    };
    use std::{path::PathBuf, time::Instant};
    use xgc_sim::{ParticleSystem, FIXED_DT};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_PARTICLE_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let mut frame = frames_at(width, height, Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        for (id, name) in [(34, "smoke-curve"), (33, "torch-curve")] {
            let id = EntityId::from_raw(id);
            app.state.select(Some(id));
            app.field_query = "particle".into();
            press(width, &mut frame, &mut app, "Tick", None);
            press(width, &mut frame, &mut app, "Edit Curves", None);
            press(width, &mut frame, &mut app, "Add Key", None);
            frame(&mut app, vec![], None);
            let plot = app.windows.curve_area();
            let c = emitter(&app.state).resolved();
            let ceiling = (c.start_size.max(c.end_size) * 1.35).max(0.25);
            let a = egui::pos2(
                plot.center().x,
                plot.bottom() - plot.height() * c.keys[0].size / ceiling,
            );
            let b = egui::pos2(
                plot.left() + plot.width() * 0.4,
                plot.top() + plot.height() * 0.1,
            );
            assert!(
                plot.height() > 60. && plot.bottom() < height as f32 - 25.,
                "{plot:?}"
            );
            frame(&mut app, vec![egui::Event::PointerMoved(a)], None);
            frame(&mut app, vec![pointer(a, true)], None);
            frame(&mut app, vec![egui::Event::PointerMoved(b)], None);
            assert_eq!(emitter(&app.state).resolved(), c);
            frame(&mut app, vec![pointer(b, false)], None);
            let curve = emitter(&app.state).resolved();
            assert!(
                (curve.keys[0].age - 0.4).abs() < 0.001
                    && (curve.keys[0].size - ceiling * 0.9).abs() < 0.001,
                "{:?}",
                curve.keys
            );
            let mut reference = ParticleSystem::new();
            for _ in 0..120 {
                reference.update(FIXED_DT, app.state.world());
            }
            let quads = reference
                .quads()
                .iter()
                .copied()
                .filter(|q| q.emitter == id)
                .collect::<Vec<_>>();
            assert!(!quads.is_empty());
            for _ in 0..2 {
                app.particle_preview.as_mut().unwrap().seek(0, false);
                app.particle_preview.as_mut().unwrap().seek(120, false);
                for _ in 0..11 {
                    frame(&mut app, vec![], None);
                }
                assert_eq!(app.particle_preview.as_ref().unwrap().quads(), quads);
            }
            eprintln!(
                "{width} {name} area={plot:?} age={} radius={} quads={}",
                curve.keys[0].age,
                curve.keys[0].size,
                quads.len()
            );
            press(width, &mut frame, &mut app, "Frame", None);
            frame(&mut app, vec![], Some(&shot(name)));
            if id.raw() == 34 {
                press(width, &mut frame, &mut app, "Dock Right", None);
                press(width, &mut frame, &mut app, "Opacity", None);
                press(width, &mut frame, &mut app, "Maximize", Some(&shot("side")));
                press(width, &mut frame, &mut app, "Restore", Some(&shot("max")));
                press(width, &mut frame, &mut app, "Dock Bottom", None);
            }
            press(width, &mut frame, &mut app, "Close", None);
            assert!(app.state.undo().unwrap());
            assert_eq!(emitter(&app.state).resolved(), c);
            assert!(app.state.undo().unwrap());
            assert!(!app.state.can_undo());
            assert_eq!(app.state.world().world_data(), before);
            assert!(!app.state.is_dirty() && !app.state.is_playing());
            press(width, &mut frame, &mut app, "Reset", None);
        }
        press(width, &mut frame, &mut app, "Window", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Particle Curves",
            Some(&shot("menu")),
        );
        let (screen, _) = frame(&mut app, vec![], None);
        text(&screen, "Add Key");
        assert!(!app.state.can_undo());
    }
}
#[test]
fn particle_curve_explicit_empty_keys_can_be_edited() {
    let c = xgc_world::ParticleConfig::parse_for_edit("(keys:[])").unwrap();
    assert_eq!(c, xgc_world::ParticleConfig::default());
}
#[test]
fn particle_curve_cancel_on_revision_change_does_not_overwrite_external_edit() {
    let mut ui = panel(ParticleEmitter::default(), true);
    let id = ui.app.state.selected().unwrap();
    click(&mut ui, "Edit Curves");
    click(&mut ui, "Add Key");
    ui.frame(vec![]);
    let area = ui.app.windows.curve_area();
    let k = emitter(&ui.app.state).resolved().keys[0];
    let a = egui::pos2(
        area.center().x,
        area.bottom() - area.height() * k.size / 0.25,
    );
    let b = a + egui::vec2(60., 10.);
    ui.frame(vec![egui::Event::PointerMoved(a)]);
    ui.button(a, true);
    ui.frame(vec![egui::Event::PointerMoved(b)]);
    let mut c = emitter(&ui.app.state).resolved();
    c.drag = 0.55;
    ui.app
        .state
        .edit_field(
            id,
            ParticleEmitter::ID.0,
            "config",
            Value::String(ParticleEmitter::config_ron(&c)),
        )
        .unwrap();
    ui.button(b, false);
    assert_eq!(emitter(&ui.app.state).resolved(), c);
    click(&mut ui, "Remove Key");
    assert!(emitter(&ui.app.state).resolved().keys.is_empty());
}

enum Press {
    Normal,
    Move,
    Leave,
}

fn curve_release_test(press: Press, blur: bool) {
    let mut ui = panel(ParticleEmitter::default(), true);
    click(&mut ui, "Edit Curves");
    click(&mut ui, "Add Key");
    ui.frame(vec![]);
    let area = ui.app.windows.curve_area();
    let original = emitter(&ui.app.state).config.clone();
    let k = emitter(&ui.app.state).resolved().keys[0];
    let a = egui::pos2(
        area.center().x,
        area.bottom() - area.height() * k.size / 0.25,
    );
    let b = area.lerp_inside(egui::vec2(0.6, 0.2));
    let after = area.lerp_inside(egui::vec2(0.9, 0.8));
    let button = |pos, pressed| egui::Event::PointerButton {
        pos,
        button: egui::PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    ui.frame(vec![egui::Event::PointerMoved(a)]);
    let mut down = vec![button(a, true)];
    match press {
        Press::Normal => {}
        Press::Move => down.push(egui::Event::PointerMoved(a.lerp(b, 0.8))),
        Press::Leave => down.push(egui::Event::PointerGone),
    }
    ui.frame(down);
    if matches!(press, Press::Leave) {
        ui.frame(vec![]);
    }
    ui.frame(vec![egui::Event::PointerMoved(a.lerp(b, 0.9))]);
    assert_eq!(emitter(&ui.app.state).config, original);
    let mut up = vec![button(b, false)];
    if blur {
        up.insert(0, egui::Event::WindowFocused(false));
    } else {
        up.push(egui::Event::PointerMoved(after));
    }
    ui.frame(up);
    if !blur {
        let key = emitter(&ui.app.state).resolved().keys[0];
        assert!((key.age - 0.6).abs() < 0.001, "{key:?}");
        assert!((key.size - 0.2).abs() < 0.001, "{key:?}");
        assert_eq!(key.color, k.color);
        assert!(ui.app.state.undo().unwrap());
    }
    assert_eq!(emitter(&ui.app.state).config, original);
    assert!(ui.app.state.undo().unwrap());
    assert!(!ui.app.state.can_undo());
}

#[test]
fn particle_curve_release_not_later_hover() {
    curve_release_test(Press::Normal, false);
}

#[test]
fn particle_curve_release_interrupted_does_not_write() {
    curve_release_test(Press::Normal, true);
}

#[test]
fn particle_curve_release_starts_from_press_before_move() {
    curve_release_test(Press::Move, false);
}

#[test]
fn particle_curve_release_after_exit_and_return() {
    curve_release_test(Press::Leave, false);
}
