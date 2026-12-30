//! 多选发射器只提交显式修改的独立参数，不能整份覆盖曲线、形状和原文草稿。
use super::{click, egui, group, id, key, text, visible_text, EditorState, HierarchyUi, World};
use xgc_world::{GlobalTransform, ParticleEmitter, Transform};

fn pair(a: ParticleEmitter, b: ParticleEmitter) -> HierarchyUi<'static> {
    let mut world = World::new();
    for (name, e) in [("Fire", a), ("Smoke", b)] {
        world.spawn((
            super::super::name(name),
            e,
            Transform::default(),
            GlobalTransform::default(),
        ));
    }
    let mut ui = HierarchyUi::new(world, 1280);
    group(&mut ui, 0, 1);
    ui
}

fn emitter(state: &EditorState, n: u64) -> &ParticleEmitter {
    let w = state.world();
    w.get(w.key(id(n)).unwrap()).unwrap()
}

fn open(ui: &mut HierarchyUi<'_>, name: &str) {
    click(ui, "Search common properties");
    ui.frame(vec![egui::Event::Text(name.to_lowercase())]);
    click(ui, name);
    let screen = ui.frame(vec![]);
    assert!(
        visible_text(&screen, "Compare only").is_none(),
        "{name} 缺少多选编辑"
    );
    text(&screen, "Reset Field");
}

#[test]
fn inspector_mixed_particle_independent_fields_reset_without_touching_raw_sources() {
    let custom = ParticleEmitter {
        emitting: false,
        rate: 7.5,
        max_particles: 117,
        lifetime: [1.1, 4.],
        speed: [0.4, 0.7],
        gravity: [-2., -1., 0.],
        start_color: [1.7, 0.4, 0.5, 0.8],
        seed: 9007199254740993,
        config: "(future:42)".into(),
    };
    let other = ParticleEmitter {
        config: "(blend:Additive)".into(),
        ..Default::default()
    };
    for label in [
        "Rate per second",
        "Max particles",
        "Continuous",
        "Lifetime (s)",
        "Speed (m/s)",
        "Gravity (m/s²)",
        "Start color",
        "Random seed",
    ] {
        let mut ui = pair(custom.clone(), other.clone());
        let start = ui.app.state.world().world_data();
        open(&mut ui, label);
        text(&ui.frame(vec![]), "Mixed");
        click(&mut ui, "Use #0");
        let mut expected = other.clone();
        match label {
            "Continuous" => expected.emitting = custom.emitting,
            "Rate per second" => expected.rate = custom.rate,
            "Max particles" => expected.max_particles = custom.max_particles,
            "Lifetime (s)" => expected.lifetime = custom.lifetime,
            "Speed (m/s)" => expected.speed = custom.speed,
            "Gravity (m/s²)" => expected.gravity = custom.gravity,
            "Start color" => expected.start_color = custom.start_color,
            "Random seed" => expected.seed = custom.seed,
            _ => unreachable!(),
        }
        assert_eq!(emitter(&ui.app.state, 0), &custom);
        assert_eq!(emitter(&ui.app.state, 1), &expected);
        click(&mut ui, "Reset Field");
        assert_eq!(emitter(&ui.app.state, 1), &other);
        assert_eq!(emitter(&ui.app.state, 0).config, custom.config);
        click(&mut ui, "Reset Field");
        click(&mut ui, "Undo");
        assert_eq!(emitter(&ui.app.state, 1), &expected);
        click(&mut ui, "Undo");
        assert!(ui.app.state.world().world_data() == start && !ui.app.state.is_dirty());
    }
}

#[test]
fn inspector_mixed_particle_endpoints_respect_other_ranges_or_reject_the_whole_group() {
    let a = ParticleEmitter {
        lifetime: [1.24, 2.],
        ..Default::default()
    };
    for max in [1.24, 1.5] {
        let mut ui = pair(
            a.clone(),
            ParticleEmitter {
                lifetime: [0.9, max],
                ..Default::default()
            },
        );
        let start = ui.app.state.world().world_data();
        open(&mut ui, "Lifetime (s)");
        click(&mut ui, "1.24");
        ui.frame(vec![key(egui::Key::ArrowUp)]);
        ui.frame(vec![key(egui::Key::Enter)]);
        if max < 1.25 {
            let msg = ui.app.status.as_deref().unwrap();
            assert!(msg.contains("#1") && msg.contains("Lifetime"), "{msg}");
            assert!(ui.app.state.world().world_data() == start && !ui.app.state.can_undo());
            click(&mut ui, "Use #0");
            assert_eq!(emitter(&ui.app.state, 1).lifetime, a.lifetime);
        } else {
            assert_eq!(emitter(&ui.app.state, 0).lifetime, [1.25, 2.]);
            assert_eq!(emitter(&ui.app.state, 1).lifetime, [1.25, max]);
        }
        click(&mut ui, "Undo");
        assert!(ui.app.state.world().world_data() == start);
    }
}

#[test]
fn inspector_mixed_particle_alpha_preserves_hdr_rgb_and_gravity_preserves_other_axes() {
    for (name, start) in [("Start color", "0.25"), ("Gravity (m/s²)", "2.25")] {
        let first = ParticleEmitter {
            gravity: [2.25, -0.4, 3.],
            start_color: [4., 0.5, 0.7, 0.25],
            ..Default::default()
        };
        let second = ParticleEmitter {
            gravity: [8., 0.4, -3.],
            start_color: [0., 1., 6., 0.7],
            ..Default::default()
        };
        let mut ui = pair(first.clone(), second.clone());
        open(&mut ui, name);
        click(&mut ui, start);
        ui.frame(vec![key(egui::Key::ArrowUp)]);
        ui.frame(vec![key(egui::Key::Enter)]);
        for (n, mut e) in [first, second].into_iter().enumerate() {
            if name == "Start color" {
                e.start_color[3] = 0.26;
            } else {
                e.gravity[0] = 2.26;
            }
            assert_eq!(emitter(&ui.app.state, n as u64), &e);
        }
    }
}

#[test]
fn inspector_mixed_particle_escape_in_inspector_keeps_selection_and_hierarchy_filter() {
    for multi in [true, false] {
        let mut ui = pair(Default::default(), Default::default());
        if !multi {
            click(&mut ui, "Fire");
        }
        let before = ui.app.state.selection();
        click(
            &mut ui,
            if multi {
                "Search common properties"
            } else {
                "Search properties"
            },
        );
        ui.frame(vec![egui::Event::Text("seed".into())]);
        assert!(ui.ctx.wants_keyboard_input());
        ui.frame(super::super::focus::tap(egui::Key::Escape));
        assert_eq!(ui.app.state.selection(), before);
        assert!(!ui.ctx.wants_keyboard_input());
        ui.frame(super::super::focus::tap(egui::Key::Escape));
        assert!(ui.app.state.selection().is_empty());
        assert!(!ui.app.state.can_undo());
    }
}

#[test]
fn inspector_mixed_particle_seed_is_an_integer_and_escape_keeps_original_values() {
    let mut ui = pair(
        ParticleEmitter {
            seed: 9007199254740992,
            ..Default::default()
        },
        ParticleEmitter::default(),
    );
    open(&mut ui, "Random seed");
    let start = ui.app.state.world().world_data();
    for end in [egui::Key::Escape, egui::Key::Enter] {
        click(&mut ui, "9007199254740992");
        ui.frame(vec![
            key(egui::Key::End),
            key(egui::Key::Backspace),
            egui::Event::Text("3".into()),
        ]);
        assert!(ui.app.state.world().world_data() == start);
        ui.frame(vec![key(end)]);
        if end == egui::Key::Escape {
            assert_eq!(
                ui.app.state.group(),
                [id(0), id(1)],
                "取消种子输入不能取消选区"
            );
            assert!(ui.app.state.world().world_data() == start && !ui.app.state.can_undo());
        }
    }
    for n in [0, 1] {
        assert_eq!(emitter(&ui.app.state, n).seed, 9007199254740993);
    }
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == start);
}

#[test]
fn inspector_mixed_particle_raw_remains_individual_and_draft_can_return_after_group_edit() {
    let mut ui = pair(
        ParticleEmitter {
            config: "(drag:0.4)".into(),
            ..Default::default()
        },
        ParticleEmitter {
            rate: 24.,
            config: "(drag:0.7)".into(),
            ..Default::default()
        },
    );
    let original = ui.app.state.world().world_data();
    click(&mut ui, "Fire");
    ui.app.field_query = "config".into();
    click(&mut ui, "Raw configuration");
    click(&mut ui, "(drag:0.4)");
    let mut all = key(egui::Key::A);
    if let egui::Event::Key { modifiers, .. } = &mut all {
        *modifiers = egui::Modifiers::COMMAND;
    }
    ui.frame(vec![all, egui::Event::Paste("(drag:1.5)".into())]);
    text(&ui.frame(vec![]), "(drag:1.5)");
    super::super::parenting::extend(&mut ui, "Smoke", false);
    open(&mut ui, "Rate per second");
    click(&mut ui, "Use #1");
    assert_eq!(emitter(&ui.app.state, 0).rate, 24.);
    assert!(!ui.app.can_leave_project());
    click(&mut ui, "Return to Emitter");
    assert_eq!(ui.app.state.selected(), Some(id(0)));
    text(&ui.frame(vec![]), "(drag:1.5)");
    click(&mut ui, "Apply Config");
    assert_eq!(emitter(&ui.app.state, 0).config, "(drag:1.5)");
    assert_eq!(emitter(&ui.app.state, 0).rate, 24.);
    assert_eq!(emitter(&ui.app.state, 1).config, "(drag:0.7)");
    click(&mut ui, "Undo");
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == original);
    group(&mut ui, 1, 0);
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("raw configuration".into())]);
    click(&mut ui, "Raw configuration");
    let s = ui.frame(vec![]);
    text(&s, "Compare only");
    assert!(visible_text(&s, "Reset Field").is_none() && visible_text(&s, "Use #0").is_none());
}

#[test]
fn inspector_mixed_particle_rejects_invalid_sources_and_recovers_by_reset() {
    for (name, bad) in [
        (
            "Speed (m/s)",
            ParticleEmitter {
                speed: [4., 3.],
                ..Default::default()
            },
        ),
        (
            "Rate per second",
            ParticleEmitter {
                rate: -1.,
                ..Default::default()
            },
        ),
        (
            "Max particles",
            ParticleEmitter {
                max_particles: xgc_world::MAX_PARTICLES_LIMIT + 1,
                ..Default::default()
            },
        ),
        (
            "Start color",
            ParticleEmitter {
                start_color: [0.1, 0.3, 70., 1.],
                ..Default::default()
            },
        ),
        (
            "Gravity (m/s²)",
            ParticleEmitter {
                gravity: [0., 0., -10001.],
                ..Default::default()
            },
        ),
    ] {
        let mut ui = pair(ParticleEmitter::default(), bad);
        let initial = ui.app.state.world().world_data();
        open(&mut ui, name);
        click(&mut ui, "Use #1");
        assert!(ui.app.status.as_deref().unwrap().contains("#"));
        assert!(!ui.app.state.can_undo() && ui.app.state.world().world_data() == initial);
        click(&mut ui, "Reset Field");
        assert_eq!(emitter(&ui.app.state, 1), &ParticleEmitter::default());
        click(&mut ui, "Undo");
        assert!(ui.app.state.world().world_data() == initial);
    }
}

#[test]
fn inspector_mixed_particle_rate_reopens_and_matches_first_play_step() {
    let tmp = super::static_project();
    let mut w = World::new();
    for (name, rate) in [("Fire", 60.), ("Smoke", 24.), ("Other", 120.)] {
        w.spawn((
            super::super::name(name),
            Transform::default(),
            GlobalTransform::default(),
            ParticleEmitter {
                rate,
                ..Default::default()
            },
        ));
    }
    xgc_store::save_world(&tmp.0.join("showcase.json"), &w.world_data()).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    group(&mut ui, 0, 1);
    let run = |state: &mut EditorState| {
        let data = state.world().world_data();
        state.play(Default::default()).unwrap();
        state.pause();
        state.step().unwrap().unwrap();
        let quads = state.particle_quads().to_vec();
        state.stop();
        assert!(state.world().world_data() == data);
        quads
    };
    let before = run(&mut ui.app.state);
    assert_eq!(before.len(), 3);
    open(&mut ui, "Rate per second");
    click(&mut ui, "Use #0");
    let after = run(&mut ui.app.state);
    assert_eq!(after.len(), 4);
    assert_eq!(after.iter().filter(|q| q.emitter == id(1)).count(), 1);
    click(&mut ui, "Undo");
    assert_eq!(run(&mut ui.app.state), before);
    click(&mut ui, "Redo");
    click(&mut ui, "Save");
    let mut reopened = EditorState::open(&tmp.0).unwrap();
    assert_eq!(run(&mut reopened), after);
    assert_eq!(emitter(&reopened, 2).rate, 120.);
}

#[test]
#[ignore = "实际 GPU 与只读 XGame，需要 XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn inspector_mixed_particle_at_three_widths() {
    use super::super::{
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    use xgc_sim::{ParticleSystem, FIXED_DT};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let simulate = |state: &EditorState| {
        let mut particles = ParticleSystem::new();
        for _ in 0..120 {
            particles.update(FIXED_DT, state.world());
        }
        [33, 34].map(|n| {
            particles
                .quads()
                .iter()
                .filter(|q| q.emitter == id(n))
                .copied()
                .collect::<Vec<_>>()
        })
    };
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("emit-{name}-{w}.png"));
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let original = app.state.world().world_data();
        let before = simulate(&app.state);
        let smoke = emitter(&app.state, 34).clone();
        let fire = emitter(&app.state, 33).clone();
        let mut frame = frames_at(w, h, Instant::now);
        frame(&mut app, vec![], None);
        press(w, &mut frame, &mut app, "Search objects", None);
        frame(
            &mut app,
            vec![egui::Event::Text("t:particle.emitter".into())],
            None,
        );
        press(w, &mut frame, &mut app, "#33", None);
        let pos = text(&frame(&mut app, vec![], None).0, "#34");
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        for down in [true, false] {
            let mut e = pointer(pos, down);
            if let egui::Event::PointerButton { modifiers, .. } = &mut e {
                *modifiers = egui::Modifiers {
                    ctrl: true,
                    command: true,
                    ..Default::default()
                };
            }
            frame(&mut app, vec![e], None);
        }
        assert_eq!(app.state.group(), [id(33), id(34)]);
        press(w, &mut frame, &mut app, "Search common properties", None);
        frame(
            &mut app,
            vec![egui::Event::Text("rate per second".into())],
            None,
        );
        frame(&mut app, super::super::focus::tap(egui::Key::Escape), None);
        assert_eq!(app.object_query, "t:particle.emitter");
        assert_eq!(app.state.group(), [id(33), id(34)]);
        press(w, &mut frame, &mut app, "Rate per second", None);
        let screen = frame(&mut app, vec![], Some(&shot("mixed"))).0;
        text(&screen, "Mixed");
        text(&screen, "Use #34");
        assert!(!app.state.can_undo());
        press(w, &mut frame, &mut app, "Use #34", None);
        let screen = frame(&mut app, vec![], Some(&shot("same"))).0;
        assert!(visible_text(&screen, "Use #33").is_none());
        assert_eq!(
            emitter(&app.state, 33),
            &ParticleEmitter {
                rate: 24.,
                ..fire.clone()
            }
        );
        assert_eq!(emitter(&app.state, 34), &smoke);
        let after = simulate(&app.state);
        eprintln!(
            "{w} frame 120, fire/smoke {}/{} -> {}/{}",
            before[0].len(),
            before[1].len(),
            after[0].len(),
            after[1].len()
        );
        assert!(after[0].len() < before[0].len());
        assert_eq!(after[1], before[1]);
        press(w, &mut frame, &mut app, "Reset Field", None);
        frame(&mut app, vec![], Some(&shot("reset")));
        assert_eq!(emitter(&app.state, 33), &fire);
        assert_eq!(
            emitter(&app.state, 34),
            &ParticleEmitter { rate: 60., ..smoke }
        );
        press(w, &mut frame, &mut app, "Undo", None);
        assert_eq!(simulate(&app.state), after);
        // 取同一机位和寿命时刻，逐粒子比较单独重播与整场模拟，再撤销并让预览自行重算。
        press(w, &mut frame, &mut app, "Torch", None);
        assert_eq!(app.state.selected(), Some(id(33)));
        press(w, &mut frame, &mut app, "Search properties", None);
        frame(
            &mut app,
            vec![egui::Event::Text("rate per second".into())],
            None,
        );
        press(w, &mut frame, &mut app, "Tick", None);
        app.particle_preview.as_mut().unwrap().seek(120, false);
        for (name, expected) in [("preview", &after[0]), ("undo", &before[0])] {
            if name == "undo" {
                press(w, &mut frame, &mut app, "Undo", None);
            }
            for _ in 0..10 {
                frame(&mut app, vec![], None);
            }
            if name == "preview" {
                press(w, &mut frame, &mut app, "Frame", None);
            }
            let screen = frame(&mut app, vec![], Some(&shot(name))).0;
            text(&screen, "2.00 s");
            text(&screen, &format!("{} live", expected.len()));
            assert_eq!(
                app.particle_preview.as_ref().unwrap().quads(),
                expected.as_slice()
            );
            assert!(app.state.particle_quads().is_empty());
        }
        assert_eq!(simulate(&app.state), before);
        assert!(app.state.world().world_data() == original && !app.state.is_dirty());
    }
}
