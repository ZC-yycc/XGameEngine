//! 剪辑预览只采样现有模型，不运行脚本，不改写导入数据或场景。
use super::{click, egui, fixture, text, visible_text, workspace, SPINNER};

#[test]
fn animation_sheet_preview_steps_and_recovers_after_selection_change() {
    let project = fixture();
    let mut ui = workspace(&project);
    for button in ["Built-in cube", "Fox.gltf", "Apply Model"] {
        click(&mut ui, button);
    }
    let scene = ui.app.state.world().world_data();
    for button in ["Window", "Animation", "Walk", "Next Frame"] {
        click(&mut ui, button);
    }
    text(&ui.frame(vec![]), "Frame 1");
    click(&mut ui, "Previous Frame");
    text(&ui.frame(vec![]), "Frame 0");
    click(&mut ui, "Play Clip");
    let start = ui.ctx.input(|i| i.time);
    let running = ui.input(egui::RawInput {
        time: Some(start + 0.2),
        ..Default::default()
    });
    text(&running, "Pause Clip");
    text(&running, "Frame 12");
    click(&mut ui, "Hide");
    click(&mut ui, "Window");
    click(&mut ui, "Animation");
    text(&ui.frame(vec![]), "Play Clip");
    ui.app.state.select(None);
    let empty = ui.frame(vec![]);
    text(&empty, "Select an object with an animated model.");
    assert!(visible_text(&empty, "Walk").is_none());
    ui.app.state.select(Some(SPINNER));
    text(&ui.frame(vec![]), "Walk");
    assert_eq!(scene, ui.app.state.world().world_data());
    assert!(!ui.app.state.is_playing());
    ui.app.state.undo().unwrap();
    assert_eq!(super::model(&ui.app.state), "builtin://cube");
    assert!(visible_text(&ui.frame(vec![]), "Walk").is_none());
}

#[test]
#[ignore = "真实 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn animation_sheet_fox_scrub_and_dock_at_three_sizes() {
    use super::{EditorApp, EditorState, EntityId};
    use crate::app::hierarchy_tests::gpu::{frames_at, pointer, press};
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut state = EditorState::load(&root, false).unwrap();
        state.select(Some(EntityId::from_raw(25)));
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |name: &str| out.join(format!("{name}-{w}.png"));
        press(w, &mut frame, &mut app, "Window", None);
        let (menu, _) = frame(&mut app, vec![], None);
        text(&menu, "Reset Layout");
        press(w, &mut frame, &mut app, "Animation", Some(&shot("menu")));
        press(w, &mut frame, &mut app, "Run", None);
        let (start, _) = frame(&mut app, vec![], Some(&shot("sheet")));
        let y = text(&start, "Filter tracks").y;
        let from = egui::pos2(w as f32 * 0.55, y);
        let to = egui::pos2(w as f32 * 0.84, y);
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(from), pointer(from, true)],
            None,
        );
        frame(
            &mut app,
            vec![egui::Event::PointerMoved(from.lerp(to, 0.5))],
            None,
        );
        frame(
            &mut app,
            vec![pointer(to, false), egui::Event::PointerMoved(from)],
            None,
        );
        let (scrub, _) = frame(&mut app, vec![], Some(&shot("scrub")));
        assert!(visible_text(&scrub, "Frame 0").is_none());
        let cursor = |view: &egui::FullOutput| {
            view.shapes.iter().find_map(|item| match &item.shape {
                egui::Shape::LineSegment{points, stroke}
                    if matches!(stroke.color, egui::epaint::ColorMode::Solid(c) if c==crate::app::theme::GOLD)
                    && points[0].x == points[1].x && (points[0].y - y).abs() < 16.
                    && points[0].x > w as f32 * 0.4 => Some(points[0].x),
                _ => None,
            }).expect("找不到标尺的预览时刻")
        };
        assert!(
            (cursor(&scrub) - to.x).abs() < 1.,
            "{w} 松手时刻不符 {}",
            cursor(&scrub)
        );
        text(&scrub, "Play Clip");
        for label in ["Curves", "Maximize"] {
            press(w, &mut frame, &mut app, label, None);
        }
        press(w, &mut frame, &mut app, "Restore", Some(&shot("curve")));
        press(w, &mut frame, &mut app, "Dock Right", None);
        frame(&mut app, vec![], None);
        let (side, _) = frame(&mut app, vec![], None);
        let cursors: Vec<_>=side.shapes.iter().filter_map(|item|match &item.shape{
            egui::Shape::LineSegment{points,stroke} if matches!(stroke.color,egui::epaint::ColorMode::Solid(c) if c==crate::app::theme::GOLD) && points[0].x==points[1].x && points[0].x>w as f32*0.5=>Some(points[0].x),
            _=>None,
        }).collect();
        assert_eq!(cursors.len(), 2, "{w} 标尺和曲线都应显示游标 {cursors:?}");
        assert!(
            (cursors[0] - cursors[1]).abs() < 1.0,
            "{w} 时间刻度和曲线错位 {cursors:?}"
        );
        press(w, &mut frame, &mut app, "Dopesheet", Some(&shot("side")));
        press(w, &mut frame, &mut app, "Filter tracks", None);
        frame(
            &mut app,
            vec![egui::Event::Text("missing-track-123".into())],
            None,
        );
        let (filter, _) = frame(&mut app, vec![], Some(&shot("filtered")));
        text(&filter, "No matching tracks");
        press(w, &mut frame, &mut app, "Close", None);
        press(w, &mut frame, &mut app, "Window", None);
        press(w, &mut frame, &mut app, "Animation", None);
        text(&frame(&mut app, vec![], None).0, "Survey");
        assert_eq!(before, app.state.world().world_data());
        assert!(!app.state.is_dirty() && !app.state.can_undo() && !app.state.is_playing());
    }
}

#[test]
fn animation_sheet_shortcut_opens_without_changing_selection() {
    let project = fixture();
    let mut ui = workspace(&project);
    ui.frame(vec![]);
    ui.input(egui::RawInput {
        modifiers: egui::Modifiers::COMMAND,
        events: vec![egui::Event::Key {
            key: egui::Key::Num6,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        }],
        ..Default::default()
    });
    text(&ui.frame(vec![]), "Animation");
    assert_eq!(ui.app.state.selected(), Some(SPINNER));
}

#[test]
fn animation_sheet_missing_buffer_clears_the_pose_and_reload_retries() {
    let project = fixture();
    let mut ui = workspace(&project);
    for label in [
        "Built-in cube",
        "Fox.gltf",
        "Apply Model",
        "Window",
        "Animation",
        "Walk",
        "Loop",
        "Play Clip",
    ] {
        click(&mut ui, label);
    }
    let now = ui.ctx.input(|i| i.time);
    let end = ui.input(egui::RawInput {
        time: Some(now + 1.),
        ..Default::default()
    });
    text(&end, "Play Clip");
    text(&end, "0.708 / 0.708 s");
    let buffer = project.0.join("Resources/Fox.bin");
    let data = std::fs::read(&buffer).unwrap();
    std::fs::write(&buffer, b"bad").unwrap();
    click(&mut ui, "Reload Model");
    let bad = ui.frame(vec![]);
    text(
        &bad,
        "Cannot read the model. Check its files and use Reload Model.",
    );
    assert!(visible_text(&bad, "Walk").is_none());
    std::fs::write(&buffer, data).unwrap();
    click(&mut ui, "Reload Model");
    text(&ui.frame(vec![]), "Walk");
    assert!(!ui.app.state.is_playing());
}

#[test]
fn animation_event_authoring_survives_hide_and_reopens_with_undo() {
    use xgc_world::{Animator, Component};
    let project = fixture();
    let mesh = project.0.join("Resources/Fox.bin");
    let data = std::fs::read(&mesh).unwrap();
    let mut ui = workspace(&project);
    for label in ["Built-in cube", "Fox.gltf", "Apply Model"] {
        click(&mut ui, label);
    }
    ui.app.state.add_component(SPINNER, Animator::NAME).unwrap();
    let events = |s: &super::EditorState| {
        let w = s.world();
        w.get::<Animator>(w.key(SPINNER).unwrap())
            .unwrap()
            .events
            .clone()
    };
    for label in [
        "Window",
        "Animation",
        "Walk",
        "Next Frame",
        "Add Event",
        "Event name",
    ] {
        click(&mut ui, label);
    }
    ui.frame(vec![egui::Event::Text("脚步".into())]);
    assert!(ui.app.windows.pending_change().is_some());
    click(&mut ui, "Hide");
    ui.app.state.select(None);
    click(&mut ui, "Event draft");
    click(&mut ui, "Apply Event");
    assert!(events(&ui.app.state).is_empty());
    click(&mut ui, "Return to Object");
    text(&ui.frame(vec![]), "脚步");
    click(&mut ui, "Apply Event");
    assert!(ui.app.windows.pending_change().is_none());
    let added = events(&ui.app.state);
    assert_eq!(added.len(), 1);
    assert_eq!(added[0].name, "脚步");
    assert!((added[0].time - 1. / 60.).abs() < 1e-6);
    ui.app.state.undo().unwrap();
    assert!(events(&ui.app.state).is_empty());
    ui.app.state.redo().unwrap();
    ui.app.state.save().unwrap();
    let reopened = super::EditorState::open(&project.0).unwrap();
    assert_eq!(events(&reopened), added);
    for label in ["Edit Event", "Delete Event"] {
        click(&mut ui, label);
    }
    assert!(events(&ui.app.state).is_empty());
    ui.app.state.undo().unwrap();
    assert_eq!(events(&ui.app.state), added);
    assert_eq!(std::fs::read(mesh).unwrap(), data);
}

fn event_project() -> (crate::scratch::Scratch, super::EntityId) {
    use xgc_world::{Animator, MeshRenderer, Script, Transform, World};
    let project = fixture();
    let root = &project.0;
    std::fs::create_dir_all(root.join("Scripts")).unwrap();
    std::fs::write(
        root.join("Scripts/step.lua"),
        r#"
    function on_anim_event(ctx,name)
        assert(name=="Footfall")
        set_pos(ctx,19,0,0)
    end"#,
    )
    .unwrap();
    std::fs::write(
        root.join("Scripts/step.lua.meta"),
        r#"(guid:"799b993d21004c2f993d21004c2f1234")"#,
    )
    .unwrap();
    let mut world = World::new();
    let key = world.spawn((
        Transform::default(),
        Animator::default(),
        MeshRenderer {
            model: super::FOX.into(),
        },
        Script {
            paths: vec!["guid://799b993d21004c2f993d21004c2f1234".into()],
        },
    ));
    let id = world.entity(key).unwrap();
    xgc_store::save_world(&root.join("showcase.json"), &world.world_data()).unwrap();
    (project, id)
}

#[test]
fn animation_event_bind_clip_and_dispatch_on_the_next_step() {
    use xgc_world::{Animator, Transform};
    let (project, id) = event_project();
    let mut state = super::EditorState::open(&project.0).unwrap();
    state.select(Some(id));
    let mut ui = super::HierarchyUi::with_state(state, 1280);
    let animator = |s: &super::EditorState| {
        s.world()
            .get::<Animator>(s.world().key(id).unwrap())
            .unwrap()
            .clone()
    };
    ui.app.field_query = "animation.animator".into();
    for label in ["Open Animation", "Walk", "Bind Clip"] {
        click(&mut ui, label);
    }
    let bound = animator(&ui.app.state);
    assert_eq!(bound.clip, "Walk");
    assert!((bound.duration - 0.7083333).abs() < 1e-5);
    ui.app.state.undo().unwrap();
    assert_eq!(animator(&ui.app.state), Animator::default());
    ui.app.state.redo().unwrap();
    for label in ["Next Frame", "Add Event", "Event name"] {
        click(&mut ui, label);
    }
    ui.frame(vec![egui::Event::Text("Footfall".into())]);
    click(&mut ui, "Apply Event");
    ui.app.state.save().unwrap();
    let mut state = super::EditorState::open(&project.0).unwrap();
    let x = |s: &super::EditorState| {
        s.world()
            .get::<Transform>(s.world().key(id).unwrap())
            .unwrap()
            .position[0]
    };
    let before = state.world().world_data();
    state.play(Default::default()).unwrap();
    state.pause();
    state.step().unwrap();
    assert_eq!(state.world().animation_events()[0].name, "Footfall");
    assert_eq!(x(&state), 0.);
    state.step().unwrap();
    assert!(state.world().animation_events().is_empty());
    assert_eq!(x(&state), 19.);
    state.stop();
    assert_eq!(state.world().world_data(), before);
}

#[test]
fn animation_event_binding_checks_files_again_before_writing() {
    let (project, id) = event_project();
    let mut state = super::EditorState::open(&project.0).unwrap();
    state.select(Some(id));
    let mut ui = super::HierarchyUi::with_state(state, 1280);
    for label in ["Window", "Animation", "Walk"] {
        click(&mut ui, label);
    }
    let file = project.0.join("Resources/Fox.bin");
    let bytes = std::fs::read(&file).unwrap();
    std::fs::write(&file, b"bad").unwrap();
    click(&mut ui, "Bind Clip");
    text(
        &ui.frame(vec![]),
        "Cannot verify clip. Check the files and use Reload Model.",
    );
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    std::fs::write(file, bytes).unwrap();
    for label in ["Reload Model", "Walk", "Bind Clip"] {
        click(&mut ui, label);
    }
    text(&ui.frame(vec![]), "Bound   Walk");
    click(&mut ui, "Bind Clip");
    ui.app.state.undo().unwrap();
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
}

#[test]
#[ignore = "真实 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn animation_event_dock_and_conflict_at_three_sizes() {
    use super::{EditorApp, EditorState};
    use crate::app::hierarchy_tests::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let id = super::EntityId::from_raw(25);
        let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
        let mut state = EditorState::load(&root, false).unwrap();
        state.select(Some(id));
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |name: &str| out.join(format!("{name}-{w}.png"));
        for label in [
            "Window",
            "Animation",
            "Walk",
            "Next Frame",
            "Add Event",
            "Event name",
        ] {
            press(w, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![egui::Event::Text("Footfall".into())], None);
        press(w, &mut frame, &mut app, "Apply Event", Some(&shot("event")));
        let (panel, _) = frame(&mut app, vec![], None);
        text(&panel, "State machine controls clip");
        assert!(visible_text(&panel, "Bind Clip").is_none());
        press(w, &mut frame, &mut app, "Edit Event", Some(&shot("bound")));
        press(w, &mut frame, &mut app, "Dock Right", None);
        app.state.undo().unwrap();
        let (conflict, _) = frame(&mut app, vec![], Some(&shot("conflict")));
        text(
            &conflict,
            "Events changed. Restore the original events or cancel this draft.",
        );
        press(w, &mut frame, &mut app, "Delete Event", None);
        assert!(app.windows.pending_change().is_some());
        app.state.redo().unwrap();
        press(w, &mut frame, &mut app, "Delete Event", None);
        assert!(app.windows.pending_change().is_some());
        press(
            w,
            &mut frame,
            &mut app,
            "Reconnect Draft",
            Some(&shot("reconnect")),
        );
        press(w, &mut frame, &mut app, "Cancel Event", Some(&shot("edit")));
        assert!(app.windows.pending_change().is_none());
        let world = app.state.world();
        let animator = world
            .get::<xgc_world::Animator>(world.key(id).unwrap())
            .unwrap();
        assert_eq!(animator.events[0].name, "Footfall");
    }
}

pub(super) fn fox_project() -> crate::scratch::Scratch {
    let project = fixture();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let mut scene = xgc_store::load_world(&root.join("scenes/showcase.json")).unwrap();
    scene.entities.retain(|o| o.id.raw() == 25);
    xgc_store::save_world(&project.0.join("showcase.json"), &scene).unwrap();
    std::fs::create_dir_all(project.0.join("Scripts")).unwrap();
    for name in [
        "Scripts/FoxLocomotion.lua",
        "Scripts/FoxLocomotion.lua.meta",
    ] {
        std::fs::copy(root.join(name), project.0.join(name)).unwrap();
    }
    project
}

#[test]
fn animator_clock_changes_clips_and_delivers_events_in_play() {
    use xgc_world::{AnimEvent, Animator, Component};
    let project = fox_project();
    let id = super::EntityId::from_raw(25);
    let mut state = super::EditorState::open(&project.0).unwrap();
    let mut meshes = xgc_render::MeshCache::with_assets(state.asset_paths());
    let clips = meshes
        .get(super::FOX)
        .unwrap()
        .unwrap()
        .animations
        .as_ref()
        .unwrap();
    let with_events = Animator {
        events: vec![AnimEvent::new("Footfall", 1. / 60.)],
        ..Default::default()
    };
    state
        .edit_field(
            id,
            Animator::ID.0,
            "events",
            with_events.get_field("events").unwrap(),
        )
        .unwrap();
    let before = state.world().world_data();
    state.play(Default::default()).unwrap();
    state.pause();
    let mut last = String::new();
    let mut ticks = vec![];
    for step in 1..=560 {
        state.step().unwrap();
        let world = state.world();
        let a = world.get::<Animator>(world.key(id).unwrap()).unwrap();
        let duration = clips.clip(&a.clip).unwrap().duration;
        let hits = world
            .animation_events()
            .iter()
            .filter(|e| e.entity == id && e.name == "Footfall")
            .count();
        if a.clip != last {
            eprintln!(
                "step={step} clip={} duration={} source={duration} hits={hits}",
                a.clip, a.duration
            );
            assert_eq!(hits, 1);
            last.clone_from(&a.clip);
        }
        assert_eq!(duration, a.duration);
        assert!((0.0..duration).contains(&a.time));
        assert!(hits <= 1);
        if hits > 0 {
            ticks.push((step, a.clip.clone()));
        }
    }
    eprintln!("footfall {ticks:?}");
    for clip in ["Survey", "Walk", "Run"] {
        assert!(
            ticks.iter().filter(|(_, c)| c == clip).count() >= 2,
            "{clip}"
        );
    }
    state.stop();
    assert_eq!(before, state.world().world_data());
}

#[test]
#[ignore = "真实 GPU 与 XGC_WINDOWS_OUTPUT"]
fn animator_clock_pause_at_transitions_at_three_sizes() {
    use super::{EditorApp, EditorState};
    use crate::app::hierarchy_tests::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let id = super::EntityId::from_raw(25);
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let project = fox_project();
        let mut state = EditorState::open(&project.0).unwrap();
        state.select(Some(id));
        let before = state.world().world_data();
        state.play(Default::default()).unwrap();
        state.pause();
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = frames_at(w, h, Instant::now);
        for button in ["Window", "Animation", "Walk"] {
            press(w, &mut frame, &mut app, button, None);
        }
        for clip in ["Survey", "Walk", "Run"] {
            for _ in 0..160 {
                app.state.step().unwrap();
                let world = app.state.world();
                if world
                    .get::<xgc_world::Animator>(world.key(id).unwrap())
                    .unwrap()
                    .clip
                    == clip
                {
                    break;
                }
            }
            let world = app.state.world();
            let a = world
                .get::<xgc_world::Animator>(world.key(id).unwrap())
                .unwrap();
            assert_eq!(a.clip, clip);
            assert!(a.duration > 0.);
            let current = format!("Game   {}   {:.3} / {:.3} s", clip, a.time, a.duration);
            let hash = world.state_hash();
            frame(&mut app, vec![], None);
            let (screen, _) = frame(&mut app, vec![], Some(&out.join(format!("{clip}-{w}.png"))));
            text(&screen, &current);
            text(&screen, "Frame 0");
            assert!(visible_text(&screen, "Add Event").is_none());
            assert_eq!(app.state.world().state_hash(), hash);
        }
        press(w, &mut frame, &mut app, "Stop", None);
        assert_eq!(before, app.state.world().world_data());
    }
}

#[test]
fn prefab_event_draft_blocks_inspector_list_edits_until_resumed() {
    let (project, id) = event_project();
    let mut state = super::EditorState::open(&project.0).unwrap();
    state.select(Some(id));
    let mut ui = super::HierarchyUi::with_state(state, 1280);
    ui.app.field_query = "events".into();
    for label in [
        "Open Animation",
        "Walk",
        "Next Frame",
        "Add Event",
        "Event name",
    ] {
        click(&mut ui, label);
    }
    ui.frame(vec![egui::Event::Text("Footfall".into())]);
    click(&mut ui, "Hide");
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Add item");
    assert!(
        ui.app.state.world().world_data() == before && !ui.app.state.can_undo(),
        "事件表被另一入口改写"
    );
    click(&mut ui, "Resume Event");
    text(&ui.frame(vec![]), "Footfall");
    click(&mut ui, "Apply Event");
    assert!(ui.app.windows.pending_change().is_none());
    let w = ui.app.state.world();
    assert_eq!(
        w.get::<xgc_world::Animator>(w.key(id).unwrap())
            .unwrap()
            .events[0]
            .name,
        "Footfall"
    );
}

#[test]
fn prefab_event_bulk_hidden_draft_locks_group_and_resumes_original() {
    use xgc_world::{AnimEvent, Animator};
    let (project, id) = event_project();
    let mut state = super::EditorState::open(&project.0).unwrap();
    let w = state.world_mut().unwrap();
    let key = w.key(id).unwrap();
    w.get_mut::<Animator>(key)
        .unwrap()
        .events
        .push(AnimEvent::new("Land", 0.375));
    let other = w.spawn((Animator {
        events: vec![AnimEvent::new("Land", 0.125)],
        ..Default::default()
    },));
    let other = w.entity(other).unwrap();
    state.select(Some(id));
    let mut ui = super::HierarchyUi::with_state(state, 1280);
    ui.app.field_query = "events".into();
    for name in [
        "Open Animation",
        "Walk",
        "Next Frame",
        "Add Event",
        "Event name",
    ] {
        click(&mut ui, name);
    }
    ui.frame(vec![egui::Event::Text("Footfall".into())]);
    click(&mut ui, "Hide");
    let before = ui.app.state.world().world_data();
    ui.app.state.select_many(vec![other, id]);
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("events Land".into())]);
    click(&mut ui, "Event time (s)");
    let view = ui.frame(vec![]);
    text(&view, "Event list locked by draft");
    assert!(visible_text(&view, "Reset Field").is_none());
    assert!(visible_text(&view, &format!("Use #{id}")).is_none());
    assert!(ui.app.state.world().world_data() == before);
    click(&mut ui, "Resume Event");
    if ui.app.state.selected() != Some(id) {
        click(&mut ui, "Return to Object");
    }
    text(&ui.frame(vec![]), "Footfall");
    click(&mut ui, "Apply Event");
    let w = ui.app.state.world();
    assert_eq!(
        w.get::<Animator>(w.key(id).unwrap()).unwrap().events[1].name,
        "Footfall"
    );
    assert_eq!(
        w.get::<Animator>(w.key(other).unwrap()).unwrap().events,
        vec![AnimEvent::new("Land", 0.125)]
    );
}
