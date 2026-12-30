//! 时间轴必须驱动真实序列。预览只采样，不能让脚本写入世界或存档。
use super::{egui, text, unsaved::click, HierarchyUi, World};
use xgc_world::{Camera, Cutscene, CutsceneTracks, GlobalTransform, ParticleEmitter, Transform};

fn setup() -> HierarchyUi<'static> {
    let mut world = World::new();
    world.spawn((Camera::default(), GlobalTransform::default()));
    world.spawn((
        Camera {
            active: false,
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    world.spawn((
        ParticleEmitter {
            emitting: false,
            ..Default::default()
        },
        GlobalTransform::default(),
    ));
    let actor = world.spawn((Transform::default(), GlobalTransform::default()));
    let id = world.entity(actor);
    let mut ui = HierarchyUi::new(world, 1280);
    ui.app.state.select(id);
    ui
}

fn tracks(ui: &HierarchyUi<'_>) -> CutsceneTracks {
    let world = ui.app.state.world();
    let k = world.key(ui.app.state.selected().unwrap()).unwrap();
    CutsceneTracks::parse(&world.get::<Cutscene>(k).unwrap().tracks).unwrap()
}

#[test]
fn timeline_cutscene_author_preview_restore() {
    let mut ui = setup();
    let before = ui.app.state.world().world_data();
    click(&mut ui, "Window");
    click(&mut ui, "Timeline");
    text(&ui.frame(vec![]), "Create Timeline");
    assert_eq!(ui.app.state.world().world_data(), before);
    click(&mut ui, "Create Timeline");
    let old = tracks(&ui);
    assert_eq!(old.cameras.len(), 1);
    click(&mut ui, "Next Frame");
    click(&mut ui, "Add Burst");
    click(&mut ui, "Add Event");
    click(&mut ui, "Fire on Skip");
    let new = tracks(&ui);
    assert_eq!(new.bursts[0].frame, 1);
    assert!(new.events[0].on_skip);
    let after = ui.app.state.world().world_data();
    click(&mut ui, "Replay");
    click(&mut ui, "Skip");
    assert!(!ui.app.state.is_playing());
    assert_eq!(ui.app.state.world().world_data(), after);
    for _ in 0..4 {
        assert!(ui.app.state.undo().unwrap());
    }
    assert!(!ui.app.state.can_undo());
    assert_eq!(ui.app.state.world().world_data(), before);
}
#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，只在内存中添加相机和时间轴"]
fn timeline_cutscene_preview_dock_at_three_widths() {
    use super::{
        gpu::{frames_at, pointer, press},
        EditorApp, EditorState, EntityId,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| dir.join(format!("{name}-{width}.png"));
        let mut frame = frames_at(width, height, Instant::now);
        let mut state = EditorState::load(&root, false).unwrap();
        let (home, mut lens, pose) = state.world().active_camera().unwrap();
        lens.active = false;
        lens.fov_y_deg = 31.;
        let world = state.world_mut().unwrap();
        let alt = world.spawn((lens, pose, super::name("Detail")));
        let alt = world.entity(alt).unwrap();
        let owner = EntityId::from_raw(34);
        state.select(Some(owner));
        let mut app = EditorApp::new(state, Default::default());
        press(width, &mut frame, &mut app, "Window", None);
        press(width, &mut frame, &mut app, "Timeline", Some(&shot("menu")));
        press(width, &mut frame, &mut app, "Create Timeline", None);
        press(width, &mut frame, &mut app, "Replay", None);
        press(width, &mut frame, &mut app, "Freeze", None);
        let (screen, area) = frame(&mut app, vec![], Some(&shot("first")));
        let first = text(&screen, "36");
        let second = text(&screen, "72");
        let (id, _) = app.windows.timeline_image(&app.state).unwrap();
        assert_eq!(id, home);
        frame(&mut app, vec![egui::Event::PointerMoved(first)], None);
        frame(&mut app, vec![pointer(first, true)], None);
        frame(&mut app, vec![egui::Event::PointerMoved(second)], None);
        frame(&mut app, vec![pointer(second, false)], None);
        press(
            width,
            &mut frame,
            &mut app,
            &format!("#{}  Main Camera", home.raw()),
            None,
        );
        press(
            width,
            &mut frame,
            &mut app,
            &format!("#{}  Detail", alt.raw()),
            None,
        );
        press(width, &mut frame, &mut app, "Add Cut", None);
        press(width, &mut frame, &mut app, "Add Burst", None);
        press(width, &mut frame, &mut app, "Add Event", None);
        press(width, &mut frame, &mut app, "Fire on Skip", None);
        let after = app.state.world().world_data();
        let world = app.state.world();
        let c = CutsceneTracks::parse(
            &world
                .get::<Cutscene>(world.key(owner).unwrap())
                .unwrap()
                .tracks,
        )
        .unwrap();
        assert_eq!(c.cameras.len(), 2);
        assert_eq!(c.cameras[1].camera, alt.raw());
        assert_eq!(c.events[0].frame, c.cameras[1].frame);
        assert!(c.events[0].on_skip);
        let mut system = xgc_sim::ParticleSystem::new();
        for step in 0..=c.cameras[1].frame {
            for k in c.bursts.iter().filter(|k| k.frame == step) {
                system.request_burst(EntityId::from_raw(k.emitter), k.count);
            }
            system.update(xgc_sim::FIXED_DT, world);
        }
        for _ in 0..8 {
            frame(&mut app, vec![], None);
        }
        let (_, area2) = frame(&mut app, vec![], Some(&shot("cut")));
        let (id, q) = app.windows.timeline_image(&app.state).unwrap();
        assert_eq!(id, alt);
        assert_eq!(q, system.quads());
        assert_eq!(area, area2);
        assert_eq!(
            app.viewport.as_ref().unwrap().size,
            app.game.size,
            "时间轴不应因停靠区尺寸而改变取景比例"
        );
        eprintln!("{width} area={area:?} data={c:?} quads={}", q.len());
        assert_eq!(app.state.world().active_camera().unwrap().0, home);
        press(width, &mut frame, &mut app, "Dock Right", None);
        press(width, &mut frame, &mut app, "Maximize", Some(&shot("side")));
        press(width, &mut frame, &mut app, "Restore", Some(&shot("max")));
        press(width, &mut frame, &mut app, "Replay", None);
        press(width, &mut frame, &mut app, "Skip", None);
        for _ in 0..16 {
            frame(&mut app, vec![], None);
        }
        press(
            width,
            &mut frame,
            &mut app,
            "End Preview",
            Some(&shot("skip")),
        );
        assert!(app.windows.timeline_image(&app.state).is_none());
        press(width, &mut frame, &mut app, "Close", None);
        assert_eq!(app.state.world().world_data(), after);
        assert!(!app.state.is_playing());
        let tmp = crate::scratch::Scratch::new();
        let path = tmp.0.join("clip.json");
        app.state.save_as(&path).unwrap();
        let reopened = EditorState::open(&path).unwrap();
        let world = reopened.world();
        assert_eq!(
            world
                .get::<Cutscene>(world.key(owner).unwrap())
                .unwrap()
                .tracks,
            c.encode()
        );
    }
}
#[test]
fn timeline_cutscene_manual_step_reports_current_frame_not_previous() {
    let mut ui = setup();
    click(&mut ui, "Window");
    click(&mut ui, "Timeline");
    click(&mut ui, "Create Timeline");
    click(&mut ui, "Next Frame");
    let output = click(&mut ui, "Next Frame");
    text(&output, "Scene preview   Frame 2   0 live");
}

fn release_event(leave: bool) {
    let mut ui = setup();
    click(&mut ui, "Window");
    click(&mut ui, "Timeline");
    click(&mut ui, "Create Timeline");
    let before = tracks(&ui);
    let screen = ui.frame(vec![]);
    let first = text(&screen, "36");
    let second = text(&screen, "72");
    ui.frame(vec![egui::Event::PointerMoved(first)]);
    let mut down = vec![super::gpu::pointer(first, true)];
    if leave {
        down.push(egui::Event::PointerGone);
    }
    ui.frame(down);
    ui.frame(vec![egui::Event::PointerMoved(first.lerp(second, 0.5))]);
    ui.frame(vec![
        egui::Event::PointerButton {
            pos: second,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: egui::Modifiers::NONE,
        },
        egui::Event::PointerMoved(first),
    ]);
    assert_eq!(tracks(&ui), before);
    click(&mut ui, "Add Event");
    assert_eq!(tracks(&ui).events[0].frame, 72);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(tracks(&ui), before);
}

#[test]
fn timeline_cutscene_release_selects_the_authored_event_frame_before_hover() {
    release_event(false);
}

#[test]
fn timeline_cutscene_release_after_exit_and_return() {
    release_event(true);
}
