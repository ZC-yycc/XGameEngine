use super::*;
use serde_json::json;
use std::{fs, path::PathBuf};
use xgc_editor::workspace::{Bounds, Display, LayoutFile, Place, Preset, Side};
struct Dir(PathBuf);
impl Dir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "xgc-layout-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&path).unwrap();
        Self(path)
    }
    fn file(&self) -> LayoutFile {
        LayoutFile::in_directory(&self.0)
    }
}
impl Drop for Dir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn displays() -> [Display; 2] {
    [
        Display {
            name: "Desk".into(),
            origin: [0, 0],
            size: [1920, 1080],
            scale: 1.,
            primary: true,
        },
        Display {
            name: "Left".into(),
            origin: [-2560, -180],
            size: [2560, 1440],
            scale: 1.5,
            primary: false,
        },
    ]
}

fn left() -> Placement {
    Placement {
        display: "Left".into(),
        offset: [180., 210.],
        size: [630., 460.],
    }
}
#[test]
fn relative_placement_round_trips_negative_origins_dpi_changes_and_removal() {
    let mut monitors = displays();
    let outer = Bounds {
        origin: [-2290, 135],
        size: [945, 690],
    };
    let p = Placement::capture(Display::at(&monitors, outer.origin).unwrap(), outer).unwrap();
    assert_eq!(p, left());
    assert_eq!(p.resolve(&monitors, true).unwrap(), outer);
    monitors[1].scale = 1.25;
    monitors[1].origin = [1920, 0];
    let resized = p.resolve(&monitors, true).unwrap();
    assert_eq!(
        resized,
        Bounds {
            origin: [2145, 263],
            size: [788, 575]
        }
    );
    monitors[0].size = [550, 420];
    let fallback = p.resolve(&monitors[..1], true).unwrap();
    assert_eq!(fallback.origin, [0, 0]);
    assert_eq!(fallback.size, [526, 324]);
    assert!(p.resolve(&[], true).is_err());
    assert_eq!(p, left());
}

#[test]
fn borderless_reopen_preserves_the_full_client_area_and_fits_a_smaller_desktop() {
    let mut monitors = displays();
    let full = Bounds {
        origin: monitors[0].origin,
        size: monitors[0].size,
    };
    let p = Placement::capture(&monitors[0], full).unwrap();
    assert_eq!(p.resolve(&monitors, false).unwrap(), full);
    assert_eq!(p.resolve(&monitors, true).unwrap().size, [1896, 984]);

    // 副屏撤下，主屏更小时无边框主窗也必须能找回。
    let p = left();
    monitors[0].size = [550, 420];
    let b = p.resolve(&monitors[..1], false).unwrap();
    assert_eq!(b.origin, [0, 0]);
    assert_eq!(b.size, monitors[0].size);
}

#[test]
fn restart_restores_hidden_split_order_extra_instances_and_focus_without_local_drafts() {
    let dir = Dir::new();
    let file = dir.file();
    let mut w = workspace();
    let scene = w.primary(Kind::Scene);
    let game = w.primary(Kind::Game);
    let inspector = w.primary(Kind::Inspector);
    let second = w.register(Kind::Inspector, State::default());
    let inactive = w.register(Kind::Inspector, State::default());
    let extra = w.register(Kind::Inspector, State::default());
    let win = w.detach(second, left()).unwrap();
    w.place(extra, Place::After(second)).unwrap();
    w.place(game, Place::Split(extra, Side::Below)).unwrap();
    w.resize(second, game, 0.6333).unwrap();
    w.place(inspector, Place::Before(scene)).unwrap();
    w.hide(inspector).unwrap();
    w.show(second).unwrap();
    w.toggle_zoom(game).unwrap();
    w.state_mut(second).query = "Unpublished draft".into();
    w.state_mut(inactive).query = "Another tool".into();
    file.save(&w).unwrap();
    let bytes = fs::read_to_string(file.path()).unwrap();
    assert!(!bytes.contains("Unpublished") && !bytes.contains("Another tool"));
    let (mut other, warning) = file.start(|_, _| State::default());
    assert!(warning.is_none(), "{warning:?}");
    assert_eq!(other.root(MAIN), w.root(MAIN));
    assert_eq!(other.root(win), w.root(win));
    assert_eq!(other.placement(win), Some(&left()));
    assert!(other.hidden(inspector));
    assert_eq!(other.owner(extra), Some(win));
    assert_eq!(other.owner(inactive), None);
    assert!(other.state(second).query.is_empty());
    assert_eq!(other.zoomed(win), Some(game));
    assert_eq!(other.zoomed(MAIN), None);
    other.restore(win);
    assert_eq!(
        other.view(win, [850., 720.]).unwrap().visible(),
        [second, game]
    );
    file.save(&other).unwrap();
    assert_ne!(bytes, fs::read_to_string(file.path()).unwrap());
    w.preset(Preset::Debug);
    w.tick(|_, s| s.polls += 1);
    assert_eq!(w.state(second).polls, 1);
    assert_eq!(w.state(inactive).polls, 0);
    file.load(&mut w, |_, _| panic!("existing instance recreated"))
        .unwrap();
    assert_eq!(w.state(second).query, "Unpublished draft");
    assert_eq!(w.state(inactive).query, "Another tool");
    assert_eq!(w.root(win), other.root(win));
    w.recall(win).unwrap();
    assert_eq!(w.owner(second), Some(MAIN));
    assert_eq!(w.windows().count(), 1);
    let nested = w.root(MAIN).cloned();
    for size in [[380., 270.], [1280., 720.], [1920., 1080.]] {
        assert!(w.view(MAIN, size).is_some());
    }
    assert_eq!(w.root(MAIN), nested.as_ref());
}

#[test]
fn invalid_layout_is_rejected_before_mutation_and_only_an_explicit_save_replaces_it() {
    let dir = Dir::new();
    let file = dir.file();
    let mut w = workspace();
    let second = w.register(Kind::Inspector, State::default());
    w.detach(second, left()).unwrap();
    file.save(&w).unwrap();
    let good: serde_json::Value = serde_json::from_slice(&fs::read(file.path()).unwrap()).unwrap();
    w.preset(Preset::Debug);
    let scene = w.primary(Kind::Scene);
    let order = w.primary(Kind::Scenes);
    w.show(order).unwrap();
    w.state_mut(order).query = "Pending".into();
    w.toggle_zoom(scene).unwrap();
    let before = w.root(MAIN).cloned();
    for (pointer, value) in [
        ("/format", json!("unsupported")),
        ("/windows/0/root/Split/ratio", json!(1.5)),
        ("/windows/1/placement/size/0", json!(0)),
        ("/windows/1/id", json!(0)),
        ("/windows/1/root/Tabs/ids", json!([])),
        ("/windows/1/root/Tabs/active", json!(scene)),
        ("/windows/1/root/Tabs/ids", json!([second, scene])),
        ("/instances", json!([])),
        ("/hidden", json!([second, second])),
        ("/windows/0/focus", json!(second)),
        ("/windows/1/zoom", json!(scene)),
    ] {
        let mut doc = good.clone();
        *doc.pointer_mut(pointer).unwrap() = value;
        let bytes = serde_json::to_vec(&doc).unwrap();
        fs::write(file.path(), &bytes).unwrap();
        assert!(file.load(&mut w, |_, _| panic!()).is_err(), "{pointer}");
        assert_eq!(w.root(MAIN), before.as_ref());
        assert_eq!(w.zoomed(MAIN), Some(scene));
        assert_eq!(w.state(order).query, "Pending");
        let (fresh, warning) = file.start(|_, _| State::default());
        assert!(warning.unwrap().contains("default"));
        assert_eq!(fresh.root(MAIN), workspace().root(MAIN));
        assert_eq!(fs::read(file.path()).unwrap(), bytes);
    }
    for bytes in [b"{".to_vec(), vec![b' '; 262145]] {
        fs::write(file.path(), &bytes).unwrap();
        assert!(file.load(&mut w, |_, _| panic!()).is_err());
        assert_eq!(w.root(MAIN), before.as_ref());
    }
    file.save(&w).unwrap();
    let (other, warning) = file.start(|_, _| State::default());
    assert!(warning.is_none());
    assert_eq!(other.root(MAIN), w.root(MAIN));
}

#[test]
fn a_failed_save_can_be_retried_and_does_not_disturb_other_preferences() {
    let dir = Dir::new();
    let file = dir.file();
    let tools = dir.0.join("tools.json");
    fs::write(&tools, b"independent").unwrap();
    let mut w = workspace();
    assert!(file.start(|_, _| State::default()).1.is_none());
    assert!(!file.path().exists());
    assert!(file.load(&mut w, |_, _| State::default()).is_err());
    fs::create_dir(file.path()).unwrap();
    let before = w.root(MAIN).cloned();
    assert!(file.save(&w).is_err());
    assert!(file.load(&mut w, |_, _| State::default()).is_err());
    assert_eq!(before.as_ref(), w.root(MAIN));
    fs::remove_dir(file.path()).unwrap();
    file.save(&w).unwrap();
    let bytes = fs::read(file.path()).unwrap();
    let target = w.primary(Kind::Hierarchy);
    for _ in 0..40 {
        let id = w.register(Kind::Inspector, State::default());
        w.place(id, Place::Split(target, Side::Above)).unwrap();
    }
    assert!(file.save(&w).is_err());
    assert_eq!(fs::read(file.path()).unwrap(), bytes);
    file.load(&mut w, |_, _| State::default()).unwrap();
    assert_eq!(w.root(MAIN), before.as_ref());
    assert_eq!(fs::read(tools).unwrap(), b"independent");
}

#[test]
fn preferences_save_reset_debug_and_load_keep_three_active_groups_and_pending_order() {
    use xgc_editor::workspace::{LayoutAction, LayoutControls};
    use xgc_ui::input::MouseButton::Left;
    for size in [[1280, 720], [1440, 900], [1920, 1080]] {
        let dir = Dir::new();
        let file = dir.file();
        let mut w = workspace();
        let scene = w.primary(Kind::Scene);
        let game = w.primary(Kind::Game);
        w.close(scene, |_| true).unwrap();
        let order = w.primary(Kind::Scenes);
        w.state_mut(order).query = "Pending reorder".into();
        let targets = [order, w.primary(Kind::Preferences), w.primary(Kind::Build)];
        for (panel, anchor) in
            targets
                .into_iter()
                .zip([Kind::Hierarchy, Kind::Inspector, Kind::Assets])
        {
            w.place(panel, Place::After(w.primary(anchor))).unwrap();
        }
        let saved = w.root(MAIN).cloned();
        let mut t = WidgetTree::new();
        let root = t.root();
        let mut dock = Dock::mount(&mut t, root, MAIN).unwrap();
        let mut measure = |s: &str, p: f64| [s.len() as f64 * 7., p];
        t.layout(size, 1., Theme::default(), &mut measure).unwrap();
        dock.sync(&mut t, &mut w, &mut measure, |_, _| true)
            .unwrap();
        let panel = dock.body(targets[1]).unwrap();
        let actions = LayoutControls::mount(&mut t, panel, None).unwrap();
        for action in [
            LayoutAction::Save,
            LayoutAction::Debug,
            LayoutAction::Authoring,
            LayoutAction::Load,
        ] {
            w.show(targets[1]).unwrap();
            dock.sync(&mut t, &mut w, &mut measure, |_, _| true)
                .unwrap();
            assert_eq!(dock.body(targets[1]), Some(panel));
            let id = actions.button(action);
            let r = t.geometry(id).unwrap().visible;
            let p = std::array::from_fn(|i| (r.min[i] + r.max[i]) / 2);
            assert_eq!(t.hit_test(p).unwrap().widget, id);
            let at = p.map(|n| n as f32);
            assert!(t.press(Left, at));
            assert!(t.release(Left, at, 1., None));
            t.finish_input_batch(None);
            assert_eq!(actions.take(), Some(action));
            assert_eq!(actions.take(), None);
            action.apply(&file, &mut w, |_, _| panic!()).unwrap();
            if action == LayoutAction::Debug {
                let visible = w.view(MAIN, size.map(f64::from)).unwrap().visible();
                assert!(visible.contains(&scene) && visible.contains(&game));
            }
            assert_eq!(w.state(order).query, "Pending reorder");
            dock.sync(&mut t, &mut w, &mut measure, |_, _| true)
                .unwrap();
        }
        assert_eq!(w.root(MAIN), saved.as_ref());
        let (mut restored, error) = file.start(|_, _| State::default());
        assert_eq!(error, None);
        assert_eq!(restored.root(MAIN), saved.as_ref());
        assert!(!restored.open(scene) && restored.open(game));
        let visible = restored.view(MAIN, size.map(f64::from)).unwrap().visible();
        assert!(targets.iter().all(|p| visible.contains(p)));
        restored.show(scene).unwrap();
        assert!(restored.open(game) && restored.open(scene));
    }
}

#[test]
fn invalid_layout_feedback_keeps_the_same_buttons_for_an_explicit_retry() {
    use xgc_editor::workspace::{LayoutAction, LayoutControls};
    use xgc_ui::visual::Face;
    let dir = Dir::new();
    let file = dir.file();
    let source = workspace();
    file.save(&source).unwrap();
    let mut value: serde_json::Value =
        serde_json::from_slice(&fs::read(file.path()).unwrap()).unwrap();
    value["format"] = json!("unsupported");
    let invalid = serde_json::to_vec(&value).unwrap();
    fs::write(file.path(), &invalid).unwrap();
    let (mut w, warning) = file.start(|_, _| State::default());
    let mut t = WidgetTree::new();
    let top = t.root();
    let mut controls = LayoutControls::mount(&mut t, top, warning.as_deref()).unwrap();
    let save = controls.button(LayoutAction::Save);
    let status = controls.status();
    assert_eq!(controls.look(status).face, Face::Error);
    assert!(t.accessible_name(status).unwrap().contains("default"));
    let order = w.primary(Kind::Scenes);
    w.show(order).unwrap();
    w.state_mut(order).query = "Draft".into();
    let before = w.root(MAIN).cloned();
    let load = LayoutAction::Load.apply(&file, &mut w, |_, _| panic!());
    assert!(load.is_err());
    controls
        .feedback(&mut t, load.as_deref().map_err(String::as_str))
        .unwrap();
    assert_eq!(controls.look(status).face, Face::Error);
    assert!(t.accessible_name(status).unwrap().contains("Save"));
    assert_eq!(w.root(MAIN), before.as_ref());
    assert_eq!(fs::read(file.path()).unwrap(), invalid);
    let saved = LayoutAction::Save
        .apply(&file, &mut w, |_, _| panic!())
        .unwrap();
    controls.feedback(&mut t, Ok(saved)).unwrap();
    assert_eq!(controls.look(status).face, Face::Muted);
    assert_eq!(t.accessible_name(status), Some(saved));
    assert_eq!(controls.button(LayoutAction::Save), save);
    assert_eq!(w.state(order).query, "Draft");
    assert!(file.start(|_, _| ()).1.is_none());
}
