//! 所有手势从当前物理命中区域进入，不直接调用移动命令。
use super::{workspace, Local};
use xgc_editor::workspace::{Dock, Kind, PanelId, Place, Side, Workspace, MAIN};
use xgc_ui::{
    input::{DesktopClipboard, Key, MouseButton::Left, NamedKey, Stroke},
    layout::Theme,
    TextBox, WidgetId as Id, WidgetTree,
};

struct Fixture {
    w: Workspace<Local>,
    t: WidgetTree,
    dock: Dock,
    scale: f64,
}
fn measure(s: &str, px: f64) -> [f64; 2] {
    [s.chars().count() as f64 * px * 0.6, 18.]
}

impl Fixture {
    fn new(width: u32, scale: f64) -> Self {
        let mut t = WidgetTree::new();
        let root = t.root();
        let dock = Dock::mount(&mut t, root, MAIN).unwrap();
        let mut x = Self {
            w: workspace(),
            t,
            dock,
            scale,
        };
        x.resize(width);
        x
    }
    fn resize(&mut self, width: u32) {
        self.t
            .layout(
                [width, width * 3 / 5],
                self.scale,
                Theme::default(),
                &mut measure,
            )
            .unwrap();
        self.sync();
    }
    fn sync(&mut self) {
        self.dock
            .sync(&mut self.t, &mut self.w, &mut measure, |_, data| {
                data.query.is_empty()
            })
            .unwrap();
    }
    fn center(&self, id: Id) -> [f32; 2] {
        let b = self.t.geometry(id).unwrap().visible;
        assert!(!b.size().contains(&0));
        let point = std::array::from_fn(|i| (b.min[i] + b.max[i]) / 2);
        assert_eq!(self.t.hit_test(point).unwrap().widget, id);
        point.map(|p| p as f32)
    }
    fn tab(&self, id: PanelId) -> [f32; 2] {
        self.center(self.dock.tab(id).unwrap())
    }
    fn press(&mut self, p: [f32; 2]) {
        assert!(self.t.press(Left, p));
    }
    fn end(&mut self, p: [f32; 2], seconds: f64) {
        assert!(self.t.release(Left, p, seconds, None));
        assert!(self.t.finish_input_batch(None));
        self.sync();
    }
    fn click(&mut self, id: PanelId, seconds: f64) {
        let p = self.tab(id);
        self.press(p);
        self.end(p, seconds);
    }
    fn escape(&mut self) {
        self.t.key(
            Stroke {
                key: Key::Named(NamedKey::Escape),
                modifiers: Default::default(),
                text: None,
                pressed: true,
                repeat: false,
            },
            &mut DesktopClipboard::default(),
        );
        self.t.finish_input_batch(None);
        self.sync();
    }
    fn body(&self, id: PanelId) -> Id {
        self.dock.body(id).unwrap()
    }
}
#[test]
fn tabs_move_only_on_the_actual_release_and_cancel_even_if_focus_returns_in_the_batch() {
    for (width, scale) in [(1280, 1.), (1440, 1.25), (1920, 1.5)] {
        let mut f = Fixture::new(width, scale);
        let tree = f.w.primary(Kind::Hierarchy);
        let inspector = f.w.primary(Kind::Inspector);
        let log = f.w.primary(Kind::Log);
        let start = f.tab(tree);
        let mut point = f.tab(inspector);
        point[0] += 4.;
        let old = f.w.root(MAIN).cloned();
        let original = f.body(tree);
        f.press(start);
        f.t.pointer_moved(point);
        f.sync();
        assert_eq!(f.dock.hint(&f.t).unwrap().place, Place::After(inspector));
        f.escape();
        assert_eq!(f.w.root(MAIN), old.as_ref());
        assert!(f.dock.hint(&f.t).is_none());
        f.press(start);
        f.t.release(Left, point, 1., None);
        f.t.window_focus(false);
        f.t.window_focus(true);
        f.t.finish_input_batch(None);
        f.sync();
        assert_eq!(f.w.root(MAIN), old.as_ref());
        f.press(start);
        let wrong = f.tab(log);
        assert!(f.t.release(Left, point, 2., None));
        f.t.pointer_moved(wrong);
        assert!(f.t.finish_input_batch(None));
        f.sync();
        assert!(f
            .w
            .root(MAIN)
            .unwrap()
            .tabs()
            .windows(2)
            .any(|g| g == [inspector, tree]));
        assert_eq!(f.body(tree), original);
        assert!(!f.t.finish_input_batch(None));
    }
}

#[test]
fn inactive_tabs_do_not_receive_focus_and_restore_the_same_text_selection() {
    let mut f = Fixture::new(1440, 1.25);
    let assets = f.w.primary(Kind::Assets);
    let log = f.w.primary(Kind::Log);
    let body = f.body(assets);
    let field = f.t.mount(body, TextBox::new("Find asset", "")).unwrap();
    f.sync();
    f.t.begin_edit(field, "Draft level".into()).unwrap();
    f.t.select_text(1, 5).unwrap();
    f.click(log, 1.);
    assert!(f.t.focus(Some(field)).is_err());
    assert!(f.t.draft().is_none());
    f.click(assets, 2.);
    assert_eq!(f.body(assets), body);
    assert_eq!(f.t.focused(), Some(field));
    let draft = f.t.draft().unwrap();
    assert_eq!(draft.text(), "Draft level");
    assert_eq!(draft.selection(), 1..5);
    assert!(f.t.get::<TextBox>(field).unwrap().value.is_empty());
}

#[test]
fn empty_edges_and_group_splits_use_the_same_hint_and_commit_rectangles() {
    for (pos, side) in [
        ([0., 350.], Side::Left),
        ([1279., 350.], Side::Right),
        ([550., 0.], Side::Above),
        ([550., 767.], Side::Below),
    ] {
        let mut f = Fixture::new(1280, 1.);
        let contents = f.w.primary(Kind::Assets);
        let origin = f.tab(contents);
        let body = f.body(contents);
        f.press(origin);
        f.t.pointer_moved(pos);
        let hint = f.dock.hint(&f.t).unwrap();
        assert_eq!(hint.place, Place::Edge(MAIN, side));
        assert!(hint.area.contains(pos.map(|n| n as u32)));
        f.end(pos, 1.);
        assert_eq!(f.body(contents), body);
        let rect = f.t.geometry(body).unwrap().visible;
        assert!(hint
            .area
            .contains(std::array::from_fn(|i| (rect.min[i] + rect.max[i]) / 2)));
    }
    for side in [Side::Below, Side::Right, Side::Left, Side::Above] {
        let mut f = Fixture::new(1440, 1.);
        let scene = f.w.primary(Kind::Scene);
        let log = f.w.primary(Kind::Log);
        let area = f.t.geometry(f.body(scene)).unwrap().visible;
        let [x, y] = area.min;
        let [u, v] = area.max;
        let p = match side {
            Side::Left => [x + 4, (y + v) / 2],
            Side::Right => [u - 4, (y + v) / 2],
            Side::Above => [(x + u) / 2, y + 4],
            Side::Below => [(x + u) / 2, v - 4],
        }
        .map(|v| v as f32);
        f.press(f.tab(log));
        f.t.pointer_moved(p);
        assert_eq!(f.dock.hint(&f.t).unwrap().place, Place::Split(scene, side));
        f.end(p, 1.);
        assert!(f.w.root(MAIN).unwrap().visible().contains(&log));
    }
}

#[test]
fn only_repeated_releases_on_the_same_title_zoom_and_narrow_layout_round_trips() {
    let mut f = Fixture::new(1280, 1.);
    let game = f.w.primary(Kind::Game);
    let scene = f.w.primary(Kind::Scene);
    f.click(game, 1.);
    f.click(scene, 1.1);
    assert_eq!(f.w.zoomed(MAIN), None);
    f.click(scene, 2.);
    f.click(scene, 2.1);
    assert_eq!(f.w.zoomed(MAIN), Some(scene));
    let original = f.w.root(MAIN).cloned();
    f.w.restore(MAIN);
    f.sync();
    let wide = f.t.geometry(f.body(scene)).unwrap().visible;
    f.resize(400);
    f.resize(1280);
    assert_eq!(f.w.root(MAIN), original.as_ref());
    assert_eq!(f.t.geometry(f.body(scene)).unwrap().visible, wide);
}

#[test]
fn an_overflowing_strip_keeps_the_active_title_readable_and_offers_tab_search() {
    let mut f = Fixture::new(1280, 1.);
    let first = f.w.primary(Kind::Hierarchy);
    for kind in [
        Kind::Preferences,
        Kind::Scenes,
        Kind::Loading,
        Kind::Assets,
        Kind::Build,
        Kind::Log,
        Kind::Changes,
    ] {
        f.w.place(f.w.primary(kind), Place::After(first)).unwrap();
    }
    f.sync();
    let current = f.w.primary(Kind::Changes);
    let tab = f.dock.tab(current).unwrap();
    let area = f.t.geometry(tab).unwrap().visible;
    assert!(
        area.size()[0] >= 86,
        "Active title should be readable: {area:?}"
    );
    let bar = f.t.parent(tab).unwrap().unwrap();
    assert!(f
        .t
        .children(bar)
        .unwrap()
        .iter()
        .any(|&id| f.t.accessible_name(id) == Some("Find tabs")));
}

impl Fixture {
    fn button(&self, id: PanelId, name: &str) -> Id {
        let tab = self.dock.tab(id).unwrap();
        let bar = self.t.parent(tab).unwrap().unwrap();
        self.t
            .children(bar)
            .unwrap()
            .iter()
            .copied()
            .find(|&w| self.t.accessible_name(w) == Some(name))
            .unwrap()
    }
    fn action(&mut self, id: PanelId, name: &str) {
        let p = self.center(self.button(id, name));
        self.press(p);
        self.end(p, 1.);
    }
    fn send(
        &mut self,
        key: Key,
        text: Option<&str>,
        modifiers: xgc_ui::input::ModifiersState,
    ) -> bool {
        let stroke = Stroke {
            key,
            text: text.map(|s| s.to_string()),
            modifiers,
            pressed: true,
            repeat: false,
        };
        let handled = self.t.key(stroke.clone(), &mut DesktopClipboard::default())
            || self.dock.shortcut(&self.t, &stroke);
        self.sync();
        handled
    }
    fn type_text(&mut self, text: &str) {
        for c in text.chars() {
            let s = c.to_string();
            assert!(self.send(
                Key::Character(s.as_str().into()),
                Some(&s),
                Default::default()
            ));
        }
    }
}

#[test]
fn search_each_group_cancel_retry_and_enter_only_when_unique() {
    for kind in [Kind::Hierarchy, Kind::Inspector, Kind::Assets] {
        let mut f = Fixture::new(1440, 1.25);
        let anchor = f.w.primary(kind);
        let project = f.w.primary(Kind::Project);
        let projects = f.w.primary(Kind::Projects);
        f.w.place(project, Place::After(anchor)).unwrap();
        f.w.place(projects, Place::Before(anchor)).unwrap();
        f.w.show(anchor).unwrap();
        f.sync();
        let tree = f.w.root(MAIN).cloned();
        f.action(anchor, "Find tabs");
        f.type_text("missing");
        assert_eq!(f.dock.results(), Some(&[][..]));
        f.escape();
        assert!(f.dock.results().is_none());
        assert_eq!(f.w.root(MAIN), tree.as_ref());
        f.action(anchor, "Find tabs");
        f.type_text("project");
        assert!(f.send(Key::Named(NamedKey::Enter), None, Default::default()));
        assert_eq!(f.dock.results().unwrap().len(), 2);
        assert_eq!(f.w.root(MAIN), tree.as_ref());
        assert!(f.send(Key::Named(NamedKey::Delete), None, Default::default()));
        f.type_text(" set");
        assert_eq!(f.dock.results().unwrap(), [project]);
        assert!(f.send(Key::Named(NamedKey::Enter), None, Default::default()));
        assert!(f.dock.results().is_none());
        assert!(f.w.root(MAIN).unwrap().visible().contains(&project));
    }
}

#[test]
fn window_directory_reopens_the_game_and_keyboard_only_changes_the_hovered_group() {
    use xgc_ui::input::ModifiersState as Mods;
    let mut f = Fixture::new(1280, 1.);
    let game = f.w.primary(Kind::Game);
    let scene = f.w.primary(Kind::Scene);
    let assets = f.w.primary(Kind::Assets);
    f.click(game, 1.);
    f.action(game, "Close");
    assert!(!f.w.open(game));
    assert!(f.w.open(scene));
    f.dock.toggle_windows(&mut f.t, &f.w).unwrap();
    f.sync();
    f.type_text("game");
    assert_eq!(f.dock.results().unwrap(), [game]);
    f.send(Key::Named(NamedKey::Enter), None, Mods::empty());
    assert!(f.w.open(game));
    let body = f.body(game);
    f.t.pointer_moved(f.center(body));
    assert!(f.send(Key::Named(NamedKey::PageDown), None, Mods::CONTROL));
    assert!(f.w.root(MAIN).unwrap().visible().contains(&scene));
    assert!(f.w.root(MAIN).unwrap().visible().contains(&assets));
    let target = f.body(assets);
    f.t.pointer_moved(f.center(target));
    assert!(!f.send(
        Key::Named(NamedKey::Space),
        None,
        Mods::CONTROL | Mods::SHIFT
    ));
    assert!(f.send(Key::Named(NamedKey::Space), None, Mods::SHIFT));
    assert_eq!(f.w.zoomed(MAIN), Some(assets));
    assert!(f.send(Key::Named(NamedKey::Escape), None, Mods::empty()));
    assert_eq!(f.w.zoomed(MAIN), None);
}

#[test]
fn dragging_over_the_arrow_keeps_the_source_until_cancel_or_drop() {
    let mut f = Fixture::new(1280, 1.);
    let source = f.w.primary(Kind::Hierarchy);
    let mut last = source;
    for kind in [Kind::Preferences, Kind::Scenes, Kind::Loading, Kind::Build] {
        let id = f.w.primary(kind);
        f.w.place(id, Place::After(last)).unwrap();
        last = id;
    }
    f.w.show(source).unwrap();
    f.sync();
    let old = f.w.root(MAIN).cloned();
    for cancel in [true, false] {
        let arrow = f.center(f.button(source, "Next tab"));
        f.press(f.tab(source));
        f.t.pointer_moved(arrow);
        for time in [0., 0.1, 0.4, 0.8, 1.2, 1.6] {
            assert!(f.dock.scroll_drag(&mut f.t, time).unwrap());
            f.sync();
            assert_eq!(f.w.root(MAIN), old.as_ref());
        }
        let mut p = f.tab(last);
        p[0] += 3.;
        f.t.pointer_moved(p);
        assert_eq!(f.dock.hint(&f.t).unwrap().place, Place::After(last));
        if cancel {
            f.escape();
            assert_eq!(f.w.root(MAIN), old.as_ref());
        } else {
            f.end(p, 2.);
            assert!(f
                .w
                .root(MAIN)
                .unwrap()
                .tabs()
                .windows(2)
                .any(|ids| ids == [last, source]));
        }
    }
}

#[test]
fn divider_cancel_then_resize_preserves_the_original_body_and_one_activation() {
    use std::{cell::Cell, rc::Rc};
    use xgc_ui::{
        input::{Action, Phase, Reply},
        Button,
    };
    let mut f = Fixture::new(1440, 1.25);
    let game = f.w.primary(Kind::Game);
    let scene = f.w.primary(Kind::Scene);
    let body = f.body(scene);
    let btn = f.t.mount(body, Button::new("Play")).unwrap();
    let count = Rc::new(Cell::new(0));
    let seen = count.clone();
    f.t.on_input(btn, move |e| {
        if e.phase == Phase::Target && matches!(e.action, Action::Activate { .. }) {
            seen.set(seen.get() + 1);
            return Reply::Handled;
        }
        Reply::Pass
    })
    .unwrap();
    f.w.place(game, Place::Split(scene, Side::Below)).unwrap();
    f.sync();
    let original = f.w.root(MAIN).cloned();
    let group = f.t.parent(body).unwrap().unwrap();
    let split = f.t.parent(group).unwrap().unwrap();
    let area = f.t.geometry(split).unwrap().divider.unwrap();
    let point = std::array::from_fn(|i| ((area.min[i] + area.max[i]) / 2) as f32);
    let to = [point[0], point[1] + 32.];
    f.press(point);
    f.t.pointer_moved(to);
    f.escape();
    assert_eq!(original.as_ref(), f.w.root(MAIN));
    f.press(point);
    f.end(to, 1.);
    assert_ne!(original.as_ref(), f.w.root(MAIN));
    assert_eq!(f.body(scene), body);
    assert!(f.t.geometry(body).unwrap().visible.max[1] > area.min[1]);
    let p = f.center(btn);
    f.press(p);
    f.end(p, 2.);
    f.sync();
    assert_eq!(count.get(), 1);
}

#[test]
fn window_directory_can_toggle_and_scroll_to_the_last_result_at_short_heights() {
    for height in [600, 679, 680] {
        let mut f = Fixture::new(1280, 1.25);
        f.t.layout([1280, height], 1.25, Theme::default(), &mut measure)
            .unwrap();
        f.sync();
        for open in [true, false, true] {
            f.dock.toggle_windows(&mut f.t, &f.w).unwrap();
            f.sync();
            assert_eq!(f.t.popup().is_some(), open);
        }
        let root = f.t.popup().unwrap();
        let list = *f.t.children(root).unwrap().last().unwrap();
        let item = |t: &WidgetTree, name: &str| {
            t.children(list)
                .unwrap()
                .iter()
                .copied()
                .find(|&id| t.accessible_name(id) == Some(name))
                .unwrap()
        };
        let first = f.center(item(&f.t, "Scene"));
        assert!(f.t.wheel(first, [0., -2000.]));
        f.sync();
        let last = f.center(item(&f.t, "Build Profiles"));
        f.press(last);
        f.end(last, 1.);
        assert_eq!(f.t.popup(), None);
        assert!(f
            .w
            .root(MAIN)
            .unwrap()
            .visible()
            .contains(&f.w.primary(Kind::Build)));
    }
}

#[test]
fn text_input_keeps_shortcuts_and_an_unfinished_draft_when_the_menu_opens() {
    use xgc_ui::input::ModifiersState as Mods;
    let mut f = Fixture::new(1280, 1.);
    let scene = f.w.primary(Kind::Scene);
    let field =
        f.t.mount(f.body(scene), TextBox::new("Filter", ""))
            .unwrap();
    f.sync();
    f.t.pointer_moved(f.center(field));
    f.t.begin_edit(field, "Pending".into()).unwrap();
    f.t.select_text(1, 5).unwrap();
    let old = f.w.root(MAIN).cloned();
    f.send(Key::Named(NamedKey::PageDown), None, Mods::CONTROL);
    assert_eq!(old.as_ref(), f.w.root(MAIN));
    f.dock.toggle_windows(&mut f.t, &f.w).unwrap();
    f.sync();
    f.type_text("scene");
    f.escape();
    assert_eq!(f.t.focused(), Some(field));
    assert_eq!(f.t.draft().unwrap().text(), "Pending");
    assert_eq!(f.t.draft().unwrap().selection(), 1..5);
}

#[path = "panels.rs"]
mod panels;
