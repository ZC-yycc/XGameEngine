//! 搜索作用于展示，父级导航、清空、复制都不得改写世界。
use super::{
    egui, key, name, seed, text, unsaved::click, visible_text, EntityId, HierarchyUi, Parent, World,
};

fn tree() -> HierarchyUi<'static> {
    let mut world = World::new();
    let key = world.spawn((name("Root"),));
    let root = world.entity(key).unwrap();
    let key = world.spawn((name("Middle"), Parent { entity: root }));
    let middle = world.entity(key).unwrap();
    world.spawn((name("Leaf"), Parent { entity: middle }));
    world.spawn((name("Leaf"), Parent { entity: root }));
    world.spawn((name("Other"),));
    HierarchyUi::new(world, 1280)
}

pub(super) fn left(out: &egui::FullOutput, label: &str) -> Option<egui::Pos2> {
    out.shapes.iter().find_map(|item| {
        let egui::Shape::Text(t) = &item.shape else {
            return None;
        };
        let center = t.pos + t.galley.size() * 0.5;
        (center.x < 225.
            && center.y > 150.
            && t.galley.text() == label
            && item.clip_rect.contains(center))
        .then_some(center)
    })
}

#[test]
fn indentation_selects_the_nested_branch_but_its_arrow_only_folds() {
    let mut ui = tree();
    ui.frame(vec![]);
    let y = left(&ui.frame(vec![]), "Middle").unwrap().y;
    ui.click(egui::pos2(10., y));
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(1)));
    ui.app.state.select(Some(EntityId::from_raw(4)));
    ui.frame(vec![]);
    ui.click(egui::pos2(28., y));
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(4)));
    assert!(left(&ui.frame(vec![]), "#2").is_none());
}

#[test]
fn long_ids_and_names_fit_one_row_and_copy_without_rounding() {
    let mut world = World::new();
    world.reserve_entity_ids(9_007_199_254_740_993);
    let label = "Long name ".repeat(40);
    let key = world.spawn((name(&label),));
    let id = world.entity(key).unwrap();
    let mut ui = HierarchyUi::new(world, 1280);
    ui.frame(vec![]);
    let view = ui.frame(vec![]);
    let bounds = |s: &str| {
        view.shapes
            .iter()
            .find_map(|item| {
                let egui::Shape::Text(t) = &item.shape else {
                    return None;
                };
                (t.pos.x < 225. && t.galley.text() == s).then(|| {
                    assert!(t.galley.elided);
                    egui::Rect::from_min_size(t.pos, t.galley.size())
                })
            })
            .unwrap()
    };
    let a = bounds(&label);
    let b = bounds(&format!("#{id}"));
    assert!(a.right() < b.left() && b.right() < 222.);
    assert_eq!(a.center().y, b.center().y);
    let at = b.center();
    ui.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        ui.frame(vec![egui::Event::PointerButton {
            pos: at,
            pressed,
            button: egui::PointerButton::Secondary,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    let out = click(&mut ui, "Copy ID");
    assert_eq!(out.platform_output.copied_text, "9007199254740993");
}

#[test]
fn search_background_and_row_type_size_survive_typing() {
    let mut ui = tree();
    let width = |out: &egui::FullOutput| {
        out.shapes
            .iter()
            .find_map(|item| {
                if let egui::Shape::Rect(r) = &item.shape {
                    if r.fill == crate::app::theme::FIELD
                        && r.rect.left() < 18.
                        && r.rect.contains(egui::pos2(50., 134.))
                    {
                        return Some(r.rect.width());
                    }
                }
                None
            })
            .unwrap()
    };
    let first = ui.frame(vec![]);
    ui.app.object_query = "Leaf".into();
    let filtered = ui.frame(vec![]);
    assert_eq!(width(&first), width(&filtered));
    let size = |label: &str| {
        filtered
            .shapes
            .iter()
            .find_map(|item| {
                let egui::Shape::Text(t) = &item.shape else {
                    return None;
                };
                (t.pos.x < 225. && t.pos.y > 150. && t.galley.text() == label)
                    .then(|| t.galley.size().y)
            })
            .unwrap()
    };
    assert_eq!(size("Leaf"), size("#2"));
}

#[test]
fn matches_keep_ancestors_and_exact_ids_separate_namesakes() {
    let mut ui = tree();
    let before = ui.app.state.world().state_hash();
    ui.app.object_query = "lEaF".into();
    let view = ui.frame(vec![]);
    text(&view, "2 / 5");
    for s in ["Root", "Middle", "#2", "#3"] {
        assert!(left(&view, s).is_some(), "{s}");
    }
    assert!(left(&view, "Other").is_none());
    assert!(left(&view, "Leaf").unwrap().x < left(&view, "#2").unwrap().x);
    ui.app.object_query = "#2".into();
    let view = ui.frame(vec![]);
    text(&view, "1 / 5");
    assert!(left(&view, "#3").is_none());
    ui.click(left(&view, "#2").unwrap());
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(2)));
    assert_eq!(ui.app.state.world().state_hash(), before);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn component_filter_matches_only_attached_components_and_updates_after_undo() {
    let mut ui = tree();
    ui.app.object_query = "t:core.parent leaf".into();
    let view = ui.frame(vec![]);
    text(&view, "2 / 5");
    assert!(left(&view, "Root").is_some());
    ui.app.object_query = "t:render.mesh".into();
    text(&ui.frame(vec![]), "0 / 5");
    ui.app
        .state
        .add_component(EntityId::from_raw(4), "render.mesh")
        .unwrap();
    let view = ui.frame(vec![]);
    text(&view, "1 / 5");
    assert!(left(&view, "Other").is_some());
    assert!(ui.app.state.undo().unwrap());
    text(&ui.frame(vec![]), "0 / 5");
}

#[test]
fn clear_restores_selection_fold_and_scroll_even_after_preview() {
    let (world, first, last) = seed();
    let mut ui = HierarchyUi::new(world, 1280);
    ui.app.state.select(Some(first));
    ui.frame(vec![]);
    let first_row = left(&ui.frame(vec![]), "first child").unwrap();
    ui.click(egui::pos2(16., first_row.y - 24.));
    assert!(left(&ui.frame(vec![]), "first child").is_none());
    click(&mut ui, "Search objects");
    ui.frame(vec![egui::Event::Text("first child".into())]);
    assert!(left(&ui.frame(vec![]), "first child").is_some());
    click(&mut ui, "×");
    assert!(left(&ui.frame(vec![]), "first child").is_none());
    let _ = ui.scroll_to("last child", -10000.);
    for _ in 0..12 {
        ui.frame(vec![]);
    }
    let at = left(&ui.frame(vec![]), "last child").unwrap();
    ui.app.object_query = "last child".into();
    let result = ui.frame(vec![]);
    ui.click(left(&result, "last child").unwrap());
    assert_eq!(ui.app.state.selected(), Some(last));
    click(&mut ui, "×");
    assert_eq!(ui.app.state.selected(), Some(first));
    assert_eq!(left(&ui.frame(vec![]), "last child"), Some(at));
    assert!(!ui.app.state.can_undo());
}

#[test]
fn parent_and_back_follow_the_live_chain_and_restore_field_search() {
    let mut ui = tree();
    let leaf = EntityId::from_raw(2);
    ui.app.state.select(Some(leaf));
    ui.app.field_query = "core.parent".into();
    let before = ui.app.state.world().state_hash();
    click(&mut ui, "Middle #1");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(1)));
    click(&mut ui, "Parent");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(0)));
    click(&mut ui, "Back");
    click(&mut ui, "Back");
    assert_eq!(ui.app.state.selected(), Some(leaf));
    assert_eq!(ui.app.field_query, "core.parent");
    assert!(visible_text(&ui.frame(vec![]), "Back").is_none());
    assert_eq!(ui.app.state.world().state_hash(), before);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn keyboard_search_never_commits_a_context_row_or_a_partial_id() {
    let (world, _, last) = seed();
    let mut ui = HierarchyUi::new(world, 1280);
    click(&mut ui, "Search objects");
    ui.frame(vec![egui::Event::Text(format!("#{}", last.raw()))]);
    ui.frame(vec![key(egui::Key::Enter)]);
    assert_eq!(ui.app.state.selected(), Some(last));
    assert!(ui.app.object_query.is_empty());
    assert!(left(&ui.frame(vec![]), "last child").is_some());
    ui.app.object_query = "#1".into();
    text(&ui.frame(vec![]), "1 / 202");
    ui.app.object_query = "#".into();
    text(&ui.frame(vec![]), "0 / 202");
    assert!(!ui.app.state.can_undo());
}

#[test]
fn filtering_out_the_selection_never_deletes_an_invisible_entity() {
    let mut ui = tree();
    ui.app.state.select(Some(EntityId::from_raw(4)));
    ui.frame(vec![]);
    let before = ui.app.state.world().state_hash();
    ui.app.object_query = "leaf".into();
    ui.frame(vec![]);
    ui.frame(vec![key(egui::Key::Delete)]);
    assert_eq!(ui.app.state.world().state_hash(), before);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn arrows_skip_context_escape_restores_and_viewport_selection_wins() {
    let mut ui = tree();
    let original = EntityId::from_raw(4);
    ui.app.state.select(Some(original));
    click(&mut ui, "Search objects");
    ui.frame(vec![egui::Event::Text("leaf".into())]);
    assert_eq!(ui.app.state.selected(), None);
    for (arrow, expected) in [
        (egui::Key::ArrowDown, 2),
        (egui::Key::ArrowDown, 3),
        (egui::Key::ArrowUp, 2),
    ] {
        ui.frame(vec![key(arrow)]);
        assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(expected)));
    }
    ui.frame(vec![key(egui::Key::Escape)]);
    assert_eq!(ui.app.state.selected(), Some(original));
    assert!(ui.app.object_query.is_empty());
    ui.app.object_query = "Leaf".into();
    ui.frame(vec![]);
    ui.app.state.select(Some(EntityId::from_raw(0)));
    ui.app.object_query.clear();
    ui.frame(vec![]);
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(0)));
    assert!(!ui.app.state.can_undo());
}

#[test]
fn returning_to_a_removed_child_or_another_play_session_is_rejected() {
    let mut ui = tree();
    let leaf = EntityId::from_raw(2);
    ui.app.state.select(Some(leaf));
    click(&mut ui, "Parent");
    text(&ui.frame(vec![]), "Back");
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.select(Some(EntityId::from_raw(1)));
    assert!(visible_text(&ui.frame(vec![]), "Back").is_none());
    ui.app.state.stop();
    ui.app.state.select(Some(leaf));
    click(&mut ui, "Parent");
    let world = ui.app.state.world_mut().unwrap();
    let key = world.key(leaf).unwrap();
    assert!(world.despawn(key));
    world.spawn((
        name("replacement"),
        Parent {
            entity: EntityId::from_raw(1),
        },
    ));
    assert!(visible_text(&ui.frame(vec![]), "Back").is_none());
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(1)));
}

#[test]
fn renaming_without_bumping_revision_updates_hits_and_parent_paths() {
    let mut ui = tree();
    ui.app.object_query = "leaf".into();
    text(&ui.frame(vec![]), "2 / 5");
    let w = ui.app.state.world_mut().unwrap();
    let revision = w.revision();
    let key = w.key(EntityId::from_raw(2)).unwrap();
    w.get_mut::<xgc_world::Name>(key).unwrap().value = "Twig".into();
    assert_eq!(w.revision(), revision);
    let view = ui.frame(vec![]);
    text(&view, "1 / 5");
    assert!(left(&view, "Middle").is_none());
}

#[test]
fn hiding_id_keeps_copy_and_component_menu_independent_of_selection() {
    let mut ui = tree();
    ui.app.state.select(Some(EntityId::from_raw(4)));
    click(&mut ui, "Filter");
    click(&mut ui, "Show IDs");
    ui.frame(vec![key(egui::Key::Escape)]);
    let view = ui.frame(vec![]);
    assert!(left(&view, "#2").is_none());
    let at = left(&view, "Leaf").unwrap();
    ui.frame(vec![egui::Event::PointerMoved(at)]);
    for pressed in [true, false] {
        ui.frame(vec![egui::Event::PointerButton {
            pos: at,
            pressed,
            button: egui::PointerButton::Secondary,
            modifiers: egui::Modifiers::NONE,
        }]);
    }
    let out = click(&mut ui, "Copy ID");
    assert_eq!(out.platform_output.copied_text, "2");
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(4)));
    click(&mut ui, "Filter");
    click(&mut ui, "core.parent");
    text(&ui.frame(vec![]), "3 / 5");
    click(&mut ui, "Filter");
    click(&mut ui, "core.parent");
    assert!(ui.app.object_query.is_empty());
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(4)));
    assert!(!ui.app.state.can_undo());
}

#[test]
#[ignore = "只读打开 XGC_COMPONENT_PROJECT 的三档工作区，需串行使用 GPU"]
fn hierarchy_navigation_at_three_widths() {
    use super::{gpu, EditorApp, EditorState};
    let root = std::path::PathBuf::from(std::env::var_os("XGC_COMPONENT_PROJECT").unwrap());
    let out = std::env::temp_dir().join("xgc-hierarchy-navigation");
    std::fs::create_dir_all(&out).unwrap();
    for width in [1280, 1440, 1920] {
        let mut state = EditorState::load(&root, false).unwrap();
        let before = state.world().world_data();
        state.select(Some(EntityId::from_raw(12)));
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = gpu::frames(width);
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        gpu::press(width, &mut frame, &mut app, "Search objects", None);
        frame(
            &mut app,
            vec![egui::Event::Text("platform.top".into())],
            None,
        );
        frame(&mut app, vec![], None);
        let (initial, canvas) = frame(&mut app, vec![], None);
        text(&initial, "1 / 24");
        for _ in 0..8 {
            let (output, rect) = frame(&mut app, vec![], None);
            assert_eq!(rect, canvas);
            for label in ["Hierarchy", "#13", "#14", "#15", "1 / 24"] {
                assert_eq!(text(&initial, label), text(&output, label));
            }
        }
        gpu::press(width, &mut frame, &mut app, "#15", Some(&shot("matches")));
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(15)));
        app.field_query = "core.parent".into();
        gpu::press(
            width,
            &mut frame,
            &mut app,
            "Platform.Mid #14",
            Some(&shot("link")),
        );
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(14)));
        gpu::press(width, &mut frame, &mut app, "Parent", Some(&shot("parent")));
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(13)));
        gpu::press(width, &mut frame, &mut app, "Back", None);
        gpu::press(width, &mut frame, &mut app, "Back", None);
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(15)));
        assert_eq!(app.field_query, "core.parent");
        app.field_query.clear();
        gpu::press(width, &mut frame, &mut app, "×", None);
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(12)));
        gpu::press(width, &mut frame, &mut app, "Filter", None);
        frame(&mut app, vec![], None);
        let (menu, _) = frame(&mut app, vec![], Some(&shot("filter")));
        text(&menu, "Show IDs");
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}

#[test]
#[ignore = "固定五万行输入的调试构建布局取样，单线程运行，不作为发布预算"]
fn hierarchy_search_layout_sample() {
    let mut world = World::new();
    for index in 0..50_000 {
        world.spawn((name(&format!("district-{index:05}")),));
    }
    let mut ui = HierarchyUi::new(world, 1280);
    for query in ["", "district-049", "t:core.name"] {
        ui.app.object_query = query.into();
        for _ in 0..3 {
            ui.frame(vec![]);
        }
        let mut samples = [0_u128; 15];
        for t in &mut samples {
            let start = std::time::Instant::now();
            ui.frame(vec![]);
            *t = start.elapsed().as_micros();
        }
        samples.sort_unstable();
        println!("query={query:?} median_us={}", samples[7]);
    }
}
