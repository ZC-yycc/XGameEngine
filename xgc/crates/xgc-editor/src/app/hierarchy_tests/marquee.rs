//! 视口实际手势覆盖隐藏、禁选、反向框和取消。点击依据绘制结果，框选按实际可见区域。
use super::{
    egui::{self, Event::PointerMoved},
    gpu::{frames_at, pointer},
    text, EditorApp, EditorState, EntityId,
};
use std::{path::PathBuf, time::Instant};

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT"]
fn marquee_scene_selection_respects_flags_cancel_and_modifiers() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| dir.join(format!("{tag}-{width}.png"));
        let mut frame = frames_at(width, height, Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        app.content_open = Some(false);
        app.state.select(None);
        frame(&mut app, vec![], None);
        let (screen, rect) = frame(&mut app, vec![], None);
        let id = EntityId::from_raw;
        for (row, dx) in [("#13", 51.), ("#16", 29.)] {
            let p = egui::pos2(rect.left() - dx, text(&screen, row).y);
            frame(&mut app, vec![PointerMoved(p)], None);
            for down in [true, false] {
                frame(&mut app, vec![pointer(p, down)], None);
            }
        }
        assert!(app.tree.hidden().contains(&id(14)));
        assert!(!app.tree.pickable(id(16)));
        let start = rect.left_top() + egui::vec2(18., 18.);
        let end = rect.right_bottom() - egui::vec2(18., 18.);
        let event = |pos, pressed, mods| {
            let mut e = pointer(pos, pressed);
            if let egui::Event::PointerButton { modifiers, .. } = &mut e {
                *modifiers = mods;
            }
            e
        };
        macro_rules! drag {
            ($from:expr,$to:expr,$mods:expr,$cancel:expr,$tag:expr) => {{
                let (a, b) = ($from, $to);
                frame(&mut app, vec![PointerMoved(a)], None);
                frame(&mut app, vec![event(a, true, $mods)], None);
                frame(&mut app, vec![PointerMoved(b)], None);
                frame(&mut app, vec![], Some(&shot($tag)));
                if $cancel {
                    frame(&mut app, vec![super::key(egui::Key::Escape)], None);
                }
                frame(&mut app, vec![event(b, false, $mods)], None);
                frame(&mut app, vec![], None);
            }};
        }
        drag!(start, end, egui::Modifiers::NONE, false, "area");
        let first = app.state.selection();
        assert!(
            (22..=25).all(|n| first.contains(&id(n))),
            "框内漏选 {first:?}"
        );
        assert!(
            (12..=16).all(|n| !first.contains(&id(n))),
            "误选地面、隐藏分支或禁选物体 {first:?}"
        );
        if width == 1280 {
            assert!(!first.contains(&id(17)), "球体在右边界只露出一部分");
        }
        frame(&mut app, vec![], Some(&shot("selected")));
        drag!(
            start,
            start + egui::vec2(45., 45.),
            egui::Modifiers::NONE,
            true,
            "cancel"
        );
        assert_eq!(app.state.selection(), first);
        drag!(end, start, egui::Modifiers::COMMAND, false, "toggle");
        assert!(app.state.selection().is_empty());
        app.state.select(Some(id(12)));
        drag!(end, start, egui::Modifiers::SHIFT, false, "add");
        assert_eq!(app.state.selection().len(), first.len() + 1);
        assert!(app.state.selection().contains(&id(12)));
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}

#[test]
#[ignore = "需要 GPU 和只读 XGame"]
fn marquee_uses_the_release_point_before_later_hover() {
    check_marquee(true, false);
}

#[test]
#[ignore = "需要 GPU 和只读 XGame"]
fn marquee_survives_pointer_exit_on_press_and_returns_to_the_scene() {
    check_marquee(false, true);
}

fn check_marquee(tail: bool, leave: bool) {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let mut frame = frames_at(1280, 720, Instant::now);
    let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
    app.content_open = Some(false);
    app.state.select(None);
    frame(&mut app, vec![], None);
    let (_, rect) = frame(&mut app, vec![], None);
    let start = rect.left_top() + egui::vec2(18., 18.);
    let end = rect.right_bottom() - egui::vec2(18., 18.);
    let mut runs = vec![];
    for special in [false, true] {
        app.state.select(None);
        frame(&mut app, vec![PointerMoved(start)], None);
        let mut press = vec![pointer(start, true)];
        if special && leave {
            press.push(egui::Event::PointerGone);
        }
        frame(&mut app, press, None);
        frame(&mut app, vec![PointerMoved(start.lerp(end, 0.45))], None);
        frame(&mut app, vec![PointerMoved(end)], None);
        let mut release = vec![pointer(end, false)];
        if special && tail {
            release.push(PointerMoved(start + egui::vec2(20., 20.)));
        }
        frame(&mut app, release, None);
        frame(&mut app, vec![], None);
        runs.push(app.state.selection());
    }
    assert!((22..=24).all(|n| runs[0].contains(&EntityId::from_raw(n))));
    assert_eq!(runs[1], runs[0]);
}
