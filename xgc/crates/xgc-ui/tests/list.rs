//! 使用树的实际布局、命中和输入入口，绝不按槽位或可见下标推断行身份。
use xgc_reflect::{FieldPath, Value};
use xgc_ui::{
    input::{
        Binding, DesktopClipboard, Ime, Key, ModifiersState, MouseButton::Left, NamedKey, Role,
        Stroke,
    },
    layout::{LayoutStats, Part, Theme},
    Button, Container, VirtualList, WidgetTree,
};

type Rows = VirtualList<u32, Button>;

fn mono(s: &str, px: f64) -> [f64; 2] {
    [s.chars().count() as f64 * px * 0.55, px]
}
fn item(id: u32) -> Button {
    Button::new(format!("Object {id}"))
}
fn layout(t: &mut WidgetTree, scale: f64) {
    t.layout([360, 260], scale, Theme::default(), &mut mono)
        .unwrap();
}
fn sync(t: &mut WidgetTree, l: &mut Rows) -> LayoutStats {
    l.sync(t, &mut mono, item).unwrap()
}
fn list(n: u32) -> (WidgetTree, Rows) {
    let mut t = WidgetTree::new();
    let root = t.root();
    let mut l = Rows::mount(&mut t, root, 130.).unwrap();
    l.set_keys((0..n).collect()).unwrap();
    layout(&mut t, 1.);
    sync(&mut t, &mut l);
    t.take_updates();
    (t, l)
}

fn key(t: &mut WidgetTree, k: NamedKey) {
    assert!(t.key(
        Stroke {
            key: Key::Named(k),
            modifiers: ModifiersState::empty(),
            text: None,
            pressed: true,
            repeat: false,
        },
        &mut DesktopClipboard::default()
    ));
}

#[test]
fn window_tracks_partial_rows_dpi_and_reflected_overscan() {
    let (mut t, mut l) = list(50_000);
    let view = l.view();
    assert_eq!(l.rows().len(), 6);
    let still = l.row(4).unwrap();
    let gone = l.row(0).unwrap();
    assert_eq!(sync(&mut t, &mut l), LayoutStats::default());
    assert!(t.take_updates().is_empty());
    let path = FieldPath::parse("list.overscan").unwrap();
    assert_eq!(t.read(view, &path).unwrap(), Value::I64(1));
    assert!(t.write(view, &path, Value::I64(17)).is_err());
    t.write(view, &path, Value::I64(0)).unwrap();
    layout(&mut t, 1.5);
    assert!(t.wheel([40., 30.], [0., -99.]));
    let delta = sync(&mut t, &mut l);
    assert_eq!(t.geometry(view).unwrap().offset[1], 66.);
    assert_eq!(l.rows().len(), 6);
    assert_eq!(l.row(4), Some(still));
    assert!(t.schema(gone).is_err());
    assert_eq!(delta.text_runs, 2);
    for y in 0..195 {
        let k = (y + 99) / 39;
        assert_eq!(t.hit_test([20, y]).unwrap().widget, l.row(k).unwrap());
    }
    assert_eq!(t.geometry(view).unwrap().content.max[0], 342);
    assert_eq!(t.hit_test([345, 25]).unwrap().widget, view);
    let mut spec = t.layout_spec(view).unwrap();
    spec.height = xgc_ui::layout::Length::Fixed(0.);
    t.set_layout(view, spec).unwrap();
    sync(&mut t, &mut l);
    assert!(l.rows().is_empty());
}

#[test]
fn selection_tracks_keys_across_filter_reorder_removal_and_stale_release() {
    let (mut t, mut l) = list(50_000);
    let row = l.row(2).unwrap();
    let p = [180., 60.];
    assert!(t.press(Left, p));
    t.release(Left, p, 0., None);
    t.finish_input_batch(None);
    sync(&mut t, &mut l);
    assert_eq!(l.selected(), Some(2));
    assert_eq!(t.focused(), Some(row));
    l.set_keys(vec![88, 2, 600]).unwrap();
    sync(&mut t, &mut l);
    assert_eq!(l.row(2), Some(row));
    assert_eq!(t.hit_test([18, 30]).unwrap().widget, row);
    assert!(l.set_keys(vec![66, 66]).is_err());
    assert_eq!(l.keys(), [88, 2, 600]);
    t.press(Left, p);
    t.release(Left, p, 1., None);
    l.set_keys(vec![999, 998, 997]).unwrap();
    sync(&mut t, &mut l);
    t.finish_input_batch(None);
    sync(&mut t, &mut l);
    assert_eq!(l.selected(), Some(2));
    assert_eq!(t.focused(), None);
    assert!(t.schema(row).is_err());
    assert_eq!(t.captured(), None);
    assert_eq!(t.hit_test([18, 60]).unwrap().widget, l.row(997).unwrap());
    l.set_keys(vec![]).unwrap();
    sync(&mut t, &mut l);
    assert!(l.rows().is_empty());
    assert_eq!(t.geometry(l.view()).unwrap().max_scroll, [0.; 2]);
    l.set_keys(vec![2]).unwrap();
    sync(&mut t, &mut l);
    assert_ne!(l.row(2), Some(row));
    assert_eq!(t.focused(), None);
    l.select(&mut t, None).unwrap();
    assert!(l.select(&mut t, Some(3)).is_err());
}

#[test]
fn nested_edit_survives_scrolling_both_ways_and_filter_cancels_without_retargeting() {
    let mut t = WidgetTree::new();
    let root = t.root();
    let mut l = VirtualList::<u32, Container>::mount(&mut t, root, 130.).unwrap();
    l.set_keys((0..50_000).collect()).unwrap();
    let view = l.view();
    layout(&mut t, 1.);
    let make = |_| Container::default();
    t.scroll_to(view, [0., 0.]).unwrap();
    l.sync(&mut t, &mut mono, make).unwrap();
    t.scroll_to(view, [0., 2600.]).unwrap();
    l.sync(&mut t, &mut mono, make).unwrap();
    let keep = l.row(102).unwrap();
    let field = t.mount(keep, Button::new("Name")).unwrap();
    t.bind(
        field,
        Binding {
            role: Role::Text,
            ..Default::default()
        },
    )
    .unwrap();
    t.begin_edit(field, "Original".into()).unwrap();
    assert!(t.ime(Ime::Enabled));
    t.ime(Ime::Preedit("树".into(), None));
    for start in [0, 40_000, 200, 100] {
        t.scroll_to(view, [0., start as f64 * 26.]).unwrap();
        l.sync(&mut t, &mut mono, make).unwrap();
        assert!(l.rows().len() <= 8);
        assert_eq!(l.row(102), Some(keep));
        assert_eq!(t.focused(), Some(field));
        assert_eq!(t.draft().unwrap().preedit().unwrap().0, "树");
        assert_eq!(t.hit_test([20, 4]).unwrap().widget, l.row(start).unwrap());
    }
    t.ime(Ime::Commit("树".into()));
    assert_eq!(t.draft().unwrap().text(), "树");
    l.set_keys(vec![199, 200, 201]).unwrap();
    l.sync(&mut t, &mut mono, make).unwrap();
    assert!(t.schema(field).is_err());
    assert!(t.draft().is_none() && t.focused().is_none());
    assert!(!t.ime(Ime::Commit("late".into())));
    assert_eq!(t.geometry(view).unwrap().offset[1], 0.);
    assert_eq!(t.hit_test([20, 60]).unwrap().widget, l.row(201).unwrap());
}

#[test]
fn keys_page_beyond_live_rows_and_thumb_uses_release_coordinates() {
    let (mut t, mut l) = list(50_000);
    t.focus(l.row(0)).unwrap();
    for (command, expected) in [
        (NamedKey::End, 49999),
        (NamedKey::ArrowUp, 49998),
        (NamedKey::PageUp, 49993),
        (NamedKey::Home, 0),
        (NamedKey::PageDown, 5),
    ] {
        key(&mut t, command);
        sync(&mut t, &mut l);
        assert_eq!(l.selected(), Some(expected));
        let id = l.row(expected).unwrap();
        assert_eq!(t.focused(), Some(id));
        assert_eq!(t.geometry(id).unwrap().visible.size()[1], 26);
    }
    let p = [354., 4.];
    assert!(matches!(t.hit_test([354, 4]).unwrap().part, Part::Thumb(_)));
    t.press(Left, p);
    t.pointer_moved([354., 55.]);
    sync(&mut t, &mut l);
    assert!((20000..30000).contains(&l.rows()[0].0));
    t.release(Left, [354., 131.], 1., None);
    t.pointer_moved([354., 0.]);
    t.finish_input_batch(None);
    sync(&mut t, &mut l);
    assert_eq!(t.hit_test([10, 129]).unwrap().widget, l.row(49999).unwrap());
    assert_eq!(l.selected(), Some(5));
    assert_eq!(t.focused(), None);
    t.pointer_moved(p);
    sync(&mut t, &mut l);
    assert_eq!(l.rows().last().unwrap().0, 49999);
}

#[test]
fn invalid_new_rows_cannot_partially_recycle_a_live_set() {
    use xgc_ui::NumberBox;
    let mut t = WidgetTree::new();
    let root = t.root();
    let mut l = VirtualList::<u32, NumberBox>::mount(&mut t, root, 130.).unwrap();
    layout(&mut t, 1.);
    l.set_keys(vec![1, 2]).unwrap();
    l.sync(&mut t, &mut mono, |_| NumberBox::default()).unwrap();
    let initial = l.rows().to_vec();
    l.set_keys(vec![7, 8]).unwrap();
    assert!(l
        .sync(&mut t, &mut mono, |k| NumberBox {
            step: if k == 8 { 0. } else { 1. },
            ..Default::default()
        })
        .is_err());
    assert_eq!(l.rows(), initial);
    assert!(initial.iter().all(|(_, id)| t.schema(*id).is_ok()));
    l.sync(&mut t, &mut mono, |_| NumberBox::default()).unwrap();
    assert!(initial.iter().all(|(_, id)| t.schema(*id).is_err()));
}

#[test]
fn keyboard_skips_disabled_entries_instead_of_failing_focus() {
    let (mut t, mut l) = list(20);
    let blocked = l.row(1).unwrap();
    t.invoke(blocked, "set_enabled", &[Value::Bool(false)])
        .unwrap();
    t.focus(l.row(0)).unwrap();
    key(&mut t, NamedKey::ArrowDown);
    sync(&mut t, &mut l);
    assert_eq!(l.selected(), Some(2));
    assert_eq!(t.focused(), l.row(2));
    key(&mut t, NamedKey::ArrowUp);
    sync(&mut t, &mut l);
    assert_eq!(l.selected(), Some(0));
}

#[test]
fn thumb_overshoot_and_return_keep_the_original_grab_point() {
    let (mut t, mut l) = list(50_000);
    let view = l.view();
    t.press(Left, [354., 5.]);
    t.pointer_moved([354., -17.]);
    sync(&mut t, &mut l);
    assert_eq!(t.geometry(view).unwrap().offset[1], 0.);
    t.release(Left, [354., 5.], 1., None);
    t.finish_input_batch(None);
    sync(&mut t, &mut l);
    assert_eq!(t.geometry(view).unwrap().offset[1], 0.);
}

#[test]
fn thumb_cannot_apply_a_late_move_after_recycling_the_projection() {
    let (mut t, mut l) = list(50_000);
    t.press(Left, [354., 5.]);
    sync(&mut t, &mut l);
    l.set_keys((0..500).rev().collect()).unwrap();
    sync(&mut t, &mut l);
    assert_eq!(t.captured(), None);
    t.pointer_moved([354., 90.]);
    t.release(Left, [354., 90.], 1., None);
    t.finish_input_batch(None);
    sync(&mut t, &mut l);
    assert_eq!(t.geometry(l.view()).unwrap().offset[1], 0.);
}

#[test]
fn equal_length_replacement_and_theme_changes_invalidate_the_same_indices() {
    let (mut t, mut l) = list(200);
    let old = l.row(0).unwrap();
    l.set_keys((500..700).collect()).unwrap();
    sync(&mut t, &mut l);
    assert!(t.schema(old).is_err());
    assert_eq!(t.hit_test([12, 27]).unwrap().widget, l.row(501).unwrap());
    let same = l.row(500).unwrap();
    t.layout(
        [360, 260],
        1.,
        Theme {
            control_height: 28.,
            ..Theme::default()
        },
        &mut mono,
    )
    .unwrap();
    sync(&mut t, &mut l);
    assert_eq!(t.hit_test([12, 27]).unwrap().widget, same);
    assert_eq!(
        t.geometry(l.view()).unwrap().max_scroll[1],
        200. * 28. - 130.
    );
    assert_eq!(
        l.sync(&mut t, &mut mono, |_| panic!("unexpected factory call"))
            .unwrap(),
        LayoutStats::default()
    );
}

#[test]
fn inline_commands_and_an_unrelated_pointer_capture_stay_local() {
    let mut t = WidgetTree::new();
    let root = t.root();
    let mut l = VirtualList::<u32, Container>::mount(&mut t, root, 130.).unwrap();
    l.set_keys(vec![48, 52]).unwrap();
    let other = t.mount(root, Button::new("Apply")).unwrap();
    layout(&mut t, 1.);
    let make = |_| Container::default();
    l.sync(&mut t, &mut mono, make).unwrap();
    let row = l.row(48).unwrap();
    let inline = t.mount(row, Button::new("Copy")).unwrap();
    l.sync(&mut t, &mut mono, make).unwrap();
    assert_eq!(t.hit_test([12, 10]).unwrap().widget, inline);
    t.press(Left, [12., 10.]);
    t.release(Left, [12., 10.], 1., None);
    t.finish_input_batch(None);
    l.sync(&mut t, &mut mono, make).unwrap();
    assert_eq!(t.focused(), Some(inline));
    assert_eq!(l.selected(), None);
    t.press(Left, [20., 140.]);
    l.set_keys(vec![52]).unwrap();
    l.sync(&mut t, &mut mono, make).unwrap();
    assert_eq!(t.captured().unwrap().widget, other);
    assert_eq!(t.focused(), Some(other));
}
