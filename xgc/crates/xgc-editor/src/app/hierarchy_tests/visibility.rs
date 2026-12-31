//! 显隐和拾取列必须避开行选择，测试只用可见行和真实分隔线定位。
use super::{egui, text, unsaved::click, EditorState, EntityId, HierarchyUi};
use crate::app::first_frame_tests::static_project;

fn point(out: &egui::FullOutput, ctx: &egui::Context, label: &str, picking: bool) -> egui::Pos2 {
    let p = egui::containers::panel::PanelState::load(ctx, egui::Id::new("xgc-hierarchy")).unwrap();
    egui::pos2(
        p.rect.right() - if picking { 29. } else { 51. },
        text(out, label).y,
    )
}
fn toggle(ui: &mut HierarchyUi<'_>, label: &str, picking: bool) {
    ui.frame(vec![]);
    let out = ui.frame(vec![]);
    let pos = point(&out, &ui.ctx, label, picking);
    ui.frame(vec![egui::Event::PointerMoved(pos)]);
    ui.click(pos);
    ui.frame(vec![]);
}

#[test]
fn scene_flags_controls_do_not_steal_selection_or_change_the_scene() {
    let tmp = static_project();
    for picking in [false, true] {
        let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
        let id = EntityId::from_raw(22);
        ui.app.state.select(Some(id));
        let before = ui.app.state.world().world_data();
        toggle(&mut ui, "#13", picking);
        assert_eq!(
            ui.app.state.selected(),
            Some(id),
            "显隐或拾取按钮误选了一行"
        );
        click(&mut ui, "#13");
        assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(13)));
        assert_eq!(ui.app.state.world().world_data(), before);
        assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    }
}
#[test]
fn scene_flags_can_restore_hidden_and_locked_branches_separately() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1440);
    toggle(&mut ui, "#13", false);
    toggle(&mut ui, "#22", true);
    click(&mut ui, "Filter");
    click(&mut ui, "Show All in Scene");
    assert!(ui.app.tree.flags.hidden().is_empty());
    assert!(!ui.app.tree.flags.pickable(EntityId::from_raw(23)));
    click(&mut ui, "Filter");
    click(&mut ui, "Enable All Picking");
    assert!(ui.app.tree.flags.pickable(EntityId::from_raw(23)));
    assert!(!ui.app.state.is_dirty());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn scene_flags_compare_both_cameras_and_pick_through_at_three_widths() {
    use super::{
        game::pixels,
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use std::path::PathBuf;
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let scene_pixels = |app: &EditorApp<'_>| {
        let vp = app.viewport.as_ref().unwrap();
        vp.context
            .read_texture_rgba8(&vp.texture, vp.size[0], vp.size[1])
            .unwrap()
    };
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let world = app.state.world().world_data();
        let shot = |tag: &str| dir.join(format!("{tag}-{width}.png"));
        for label in ["Window", "Game"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], None);
        let (out, rect) = frame(&mut app, vec![], Some(&shot("both")));
        let baseline = scene_pixels(&app);
        let game = pixels(&app);
        let y = text(&out, "#16").y;
        let eye = egui::pos2(rect.min.x - 51., y);
        let pick = egui::pos2(rect.min.x - 29., y);
        let spinner = EntityId::from_raw(16);
        let camera = app.orbit.view(app.viewport.as_ref().unwrap().size);
        let hit = rect.min
            + egui::Vec2::from(
                crate::gizmo::project(camera.0, [0., 1., 0.], [rect.width(), rect.height()])
                    .unwrap(),
            );
        macro_rules! tap {
            ($point:expr) => {{
                let p = $point;
                frame(&mut app, vec![egui::Event::PointerMoved(p)], None);
                for down in [true, false] {
                    frame(&mut app, vec![pointer(p, down)], None);
                }
                frame(&mut app, vec![], None);
            }};
        }
        tap!(pick);
        frame(&mut app, vec![], Some(&shot("locked")));
        assert!(scene_pixels(&app) == baseline);
        tap!(hit);
        assert_eq!(
            app.state.selected(),
            Some(EntityId::from_raw(12)),
            "锁定后应命中后方地面"
        );
        app.state.select(None);
        tap!(pick);
        tap!(eye);
        frame(&mut app, vec![], Some(&shot("hidden")));
        let delta = scene_pixels(&app)
            .chunks_exact(4)
            .zip(baseline.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert!(delta > 40);
        assert!(pixels(&app) == game);
        eprintln!("{width} Scene 隐藏差异 {delta} 像素，Game 差异 0");
        tap!(hit);
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(12)));
        app.state.select(None);
        tap!(eye);
        frame(&mut app, vec![], Some(&shot("restored")));
        assert!(scene_pixels(&app) == baseline && pixels(&app) == game);
        tap!(hit);
        assert_eq!(app.state.selected(), Some(spinner));
        tap!(egui::pos2(eye.x, text(&out, "#13").y));
        tap!(egui::pos2(pick.x, text(&out, "#22").y));
        frame(&mut app, vec![], Some(&shot("branches")));
        assert_eq!(app.state.selected(), Some(spinner));
        assert_eq!(app.state.world().world_data(), world);
        assert!(!app.state.is_dirty());
    }
}

#[test]
fn scene_flags_parent_and_child_survive_filtering_and_stop_but_reset_on_reopen() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    let id = EntityId::from_raw;
    toggle(&mut ui, "#15", false);
    toggle(&mut ui, "#13", false);
    assert!((13..=15).all(|i| ui.app.tree.flags.hidden().contains(&id(i))));
    toggle(&mut ui, "#13", false);
    assert_eq!(ui.app.tree.flags.hidden().len(), 1);
    assert!(ui.app.tree.flags.hidden().contains(&id(15)));
    toggle(&mut ui, "#13", true);
    assert!((13..=15).all(|i| !ui.app.tree.flags.pickable(id(i))));
    assert!(ui.app.tree.flags.pickable(id(22)));
    click(&mut ui, "Search objects");
    ui.frame(vec![egui::Event::Text("#14".into())]);
    ui.frame(vec![]);
    assert!(!ui.app.tree.flags.pickable(id(14)));
    ui.app.cancel_object_search();
    click(&mut ui, "Play");
    ui.frame(vec![]);
    assert!(ui.app.state.is_playing());
    assert!(!ui.app.tree.flags.pickable(id(14)));
    toggle(&mut ui, "#13", true);
    assert!(ui.app.tree.flags.pickable(id(14)));
    click(&mut ui, "Stop");
    ui.frame(vec![]);
    assert!(!ui.app.tree.flags.pickable(id(14)));
    assert!(ui.app.tree.flags.hidden().contains(&id(15)));
    assert!(!ui.app.state.is_dirty());
    let mut reopened = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    reopened.frame(vec![]);
    assert!(reopened.app.tree.flags.hidden().is_empty());
    assert!(reopened.app.tree.flags.pickable(id(14)));
}

#[test]
fn scene_flags_runtime_switch_never_hides_the_same_number_in_another_scene() {
    let (tmp, mut ui) =
        super::play_diagnostics::editor("function update(ctx) load_scene(ctx,'empty.json') end");
    let mut target = xgc_world::World::new();
    target.reserve_entity_ids(1);
    let key = target.spawn((xgc_world::Transform::default(),));
    let id = target.entity(key).unwrap();
    assert_eq!(id, EntityId::from_raw(1));
    xgc_store::save_world(&tmp.0.join("empty.json"), &target.world_data()).unwrap();
    toggle(&mut ui, "#1", false);
    assert!(ui.app.tree.flags.hidden().contains(&id));
    super::projects::panels::arrange(&mut ui, "Hierarchy", "Close");
    click(&mut ui, "Play");
    click(&mut ui, "Pause");
    ui.app.tree.sync_flags(&ui.app.state);
    assert!(ui.app.tree.flags.hidden().contains(&id));
    let start = ui.app.state.play_scene_generation();
    for _ in 0..2 {
        click(&mut ui, "Step");
        ui.app.tree.sync_flags(&ui.app.state);
    }
    assert_ne!(start, ui.app.state.play_scene_generation());
    assert!(ui.app.state.world().key(id).is_some());
    assert!(ui.app.tree.flags.pickable(id));
    click(&mut ui, "Stop");
    super::projects::panels::arrange(&mut ui, "Hierarchy", "Home");
    assert!(ui.app.tree.flags.hidden().contains(&id));
}

#[test]
fn scene_flags_leave_the_demonstration_siblings_distinguishable() {
    let tmp = static_project();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    ui.frame(vec![]);
    let out = ui.frame(vec![]);
    for name in ["Platform.Mid", "Platform.Top"] {
        let shown=out.shapes.iter().any(|i|matches!(&i.shape,egui::Shape::Text(t) if t.galley.text()==name && !t.galley.elided));
        assert!(shown, "默认宽度下无法读全 {name}");
    }
}

#[test]
#[ignore = "需要 GPU，使用临时场景核对编辑预览与游戏机位"]
fn scene_flags_inspector_particle_preview_is_local_to_scene() {
    use super::{
        game::pixels,
        gpu::{frames, press},
        EditorApp,
    };
    use xgc_world::{Camera, GlobalTransform, ParticleEmitter, Transform, World};
    let mut world = World::new();
    let pose = [0., 0., 3.];
    world.spawn((
        Camera::default(),
        Transform {
            position: pose,
            ..Default::default()
        },
        GlobalTransform {
            position: pose,
            ..Default::default()
        },
    ));
    let key = world.spawn((
        Transform::default(),
        GlobalTransform::default(),
        ParticleEmitter {
            rate: 120.,
            speed: [0., 0.],
            ..Default::default()
        },
    ));
    let id = world.entity(key).unwrap();
    let mut app = EditorApp::new(EditorState::new(world), Default::default());
    app.state.select(Some(id));
    app.field_query = "particle".into();
    let mut frame = frames(1440);
    for label in ["Window", "Game"] {
        press(1440, &mut frame, &mut app, label, None);
    }
    frame(&mut app, vec![], None);
    let game = pixels(&app);
    let scene = |app: &EditorApp<'_>| {
        let vp = app.viewport.as_ref().unwrap();
        vp.context
            .read_texture_rgba8(&vp.texture, vp.size[0], vp.size[1])
            .unwrap()
    };
    let before = scene(&app);
    for label in ["Preview", "Freeze"] {
        press(1440, &mut frame, &mut app, label, None);
    }
    app.particle_preview.as_mut().unwrap().seek(30, false);
    for _ in 0..6 {
        frame(&mut app, vec![], None);
    }
    assert!(app
        .particle_preview
        .as_ref()
        .unwrap()
        .quads()
        .iter()
        .any(|q| q.emitter == id));
    assert!(before != scene(&app));
    assert!(game == pixels(&app), "编辑器独立预览改变了游戏相机");
}
