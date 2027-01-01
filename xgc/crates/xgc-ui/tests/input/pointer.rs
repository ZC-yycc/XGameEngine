use super::*;

#[test]
fn cross_window_release_uses_local_drop_point_once_even_after_later_hover() {
    let (mut t, open, _, source) = form();
    t.bind(
        open,
        Binding {
            draggable: true,
            ..binding(Role::Button)
        },
    )
    .unwrap();
    let (mut dest, to, _, out) = form();
    dest.bind(
        to,
        Binding {
            accepts_drop: true,
            ..binding(Role::Button)
        },
    )
    .unwrap();
    let point = [11., 9.];
    t.press(Left, point);
    t.pointer_moved([508., 10.]);
    assert_eq!(t.dragging(), Some(open));
    t.release(Left, [511., 9.], 1., Some((&dest, point)));
    t.pointer_moved([1., 1.]);
    dest.pointer_moved([3., 28.]);
    assert!(t.finish_input_batch(Some(&mut dest)));
    t.release(Left, [511., 9.], 1.1, Some((&dest, point)));
    assert!(t.captured().is_none() && dest.captured().is_none());
    assert_eq!(
        events(&out)
            .into_iter()
            .filter(|a| matches!(a, Action::Drop { .. }))
            .collect::<Vec<_>>(),
        [Action::Drop {
            source: open,
            point
        }]
    );
    assert_eq!(
        events(&source)
            .into_iter()
            .filter(|a| matches!(a, Action::DragEnd { .. } | Action::Activate { .. }))
            .collect::<Vec<_>>(),
        [Action::DragEnd { accepted: true }]
    );
    // 中间没有移动事件，仍以松手位置判断拖动，不能把之后的悬停当作释放。
    t.press(Left, point);
    t.release(Left, [511., 80.], 2., Some((&dest, [11., 80.])));
    t.finish_input_batch(Some(&mut dest));
    assert!(events(&source).contains(&Action::DragEnd { accepted: false }));
    assert_eq!(
        events(&out)
            .iter()
            .filter(|a| matches!(a, Action::Drop { .. }))
            .count(),
        1
    );
}

#[test]
fn escape_loss_secondary_menu_and_destroy_always_end_capture() {
    for cause in 0..7 {
        let (mut t, open, _, trace) = form();
        let (mut dst, accept, _, other) = form();
        dst.bind(
            accept,
            Binding {
                accepts_drop: true,
                ..binding(Role::Button)
            },
        )
        .unwrap();
        let mut clip = Clip::default();
        t.bind(
            open,
            Binding {
                draggable: true,
                ..binding(Role::Button)
            },
        )
        .unwrap();
        let point = [3., 5.];
        t.press(Left, point);
        if cause != 6 {
            t.pointer_moved([80., 23.]);
        }
        match cause {
            0 => {
                t.key(named(Escape), &mut clip);
            }
            1 | 6 => {
                t.window_focus(false);
                t.window_focus(true);
            }
            2 => {
                t.release(Right, point, 2., None);
            }
            3 => {
                t.destroy(open).unwrap();
            }
            4 => {
                t.press(Right, point);
            }
            _ => {
                t.pointer_moved([f32::NAN, 8.]);
            }
        }
        assert!(t.captured().is_none());
        assert_eq!(t.keyboard().shortcuts(), Shortcuts::Blocked);
        t.release(Left, point, 3., Some((&dst, point)));
        assert_eq!(
            events(&trace)
                .iter()
                .filter(|a| matches!(a, Action::Cancel))
                .count(),
            1
        );
        assert!(!events(&other)
            .iter()
            .any(|a| matches!(a, Action::Drop { .. })));
        t.finish_input_batch(None);
        assert_eq!(t.keyboard().shortcuts(), Shortcuts::Editor);
    }
}

#[test]
fn popup_limits_route_cycles_focus_dismisses_outside_and_restores_context() {
    let (mut t, open, _, log) = form();
    let mut clip = Clip::default();
    let root = t.root();
    let menu = t.mount(root, Container::default()).unwrap();
    let a = row(&mut t, menu, "First");
    let b = row(&mut t, menu, "Second");
    layout(&mut t);
    t.focus(Some(open)).unwrap();
    watch(&mut t, menu, &log);
    t.open_popup(menu).unwrap();
    assert_eq!(t.focused(), Some(a));
    assert!(t.open_popup(menu).is_err());
    t.key(named(Tab), &mut clip);
    assert_eq!(t.focused(), Some(b));
    t.key(named(Tab), &mut clip);
    assert_eq!(t.focused(), Some(a));
    t.key(named(Escape), &mut clip);
    assert_eq!(t.focused(), Some(open));
    t.open_popup(menu).unwrap();
    assert!(t.press(Left, [1., 1.]));
    assert!(t.popup().is_none());
    t.release(Left, [1., 1.], 1., None);
    assert!(!events(&log)
        .iter()
        .any(|a| matches!(a, Action::Activate { .. })));
    t.open_popup(menu).unwrap();
    t.press(Left, [5., 56.]);
    assert!(t.captured().is_some());
    assert!(t.close_popup());
    assert!(t.captured().is_none());
    assert_eq!(t.focused(), Some(open));
    t.open_popup(menu).unwrap();
    t.destroy(menu).unwrap();
    assert!(t.popup().is_none());
    assert_eq!(t.focused(), Some(open));
    assert_eq!(
        events(&log)
            .iter()
            .filter(|a| matches!(a, Action::Dismiss))
            .count(),
        4
    );
}

#[test]
fn double_click_is_local_and_shortcuts_wait_for_the_next_batch() {
    let (mut t, open, _, log) = form();
    let mut clip = Clip::default();
    let key = ctrl("s");
    t.shortcut(open, key.key.clone(), key.modifiers).unwrap();
    for (time, x) in [(1., 8.), (1.1, 9.), (1.2, 9.), (1.3, 27.)] {
        let p = [x, 8.];
        t.press(Left, p);
        t.key(key.clone(), &mut clip);
        t.release(Left, p, time, None);
        t.key(key.clone(), &mut clip);
        t.finish_input_batch(None);
    }
    t.set_game_focus(true);
    assert!(!t.key(key.clone(), &mut clip));
    t.window_focus(false);
    t.window_focus(true);
    t.key(key.clone(), &mut clip);
    t.finish_input_batch(None);
    t.key(key, &mut clip);
    assert_eq!(
        events(&log)
            .into_iter()
            .filter_map(|a| if let Action::Activate { double } = a {
                Some(double)
            } else {
                None
            })
            .collect::<Vec<_>>(),
        [false, true, false, false, false]
    );
}

#[test]
fn esc_or_loss_after_release_in_the_same_batch_must_veto_drop() {
    for esc in [true, false] {
        let (mut t, source, to, log) = form();
        t.bind(
            source,
            Binding {
                draggable: true,
                ..binding(Role::Button)
            },
        )
        .unwrap();
        t.bind(
            to,
            Binding {
                accepts_drop: true,
                ..binding(Role::Button)
            },
        )
        .unwrap();
        t.press(Left, [5., 3.]);
        t.pointer_moved([7., 32.]);
        t.release(Left, [8., 33.], 1., None);
        t.pointer_moved([7., 59.]);
        if esc {
            t.key(named(Escape), &mut Clip::default());
        } else {
            t.window_focus(false);
            t.window_focus(true);
        }
        t.finish_input_batch(None);
        assert!(
            !events(&log)
                .iter()
                .any(|a| matches!(a, Action::Drop { .. } | Action::DragEnd { accepted: true })),
            "late cancellation leaked {esc}: {:?}",
            events(&log)
        );
        assert!(t.captured().is_none());
    }
}

#[test]
fn dragging_a_title_preserves_the_open_text_draft() {
    let (mut t, title, field, _) = form();
    t.bind(
        title,
        Binding {
            draggable: true,
            ..binding(Role::Button)
        },
    )
    .unwrap();
    t.begin_edit(field, "unsaved".into()).unwrap();
    t.press(Left, [3., 3.]);
    t.pointer_moved([-9., -12.]);
    t.key(named(Escape), &mut Clip::default());
    t.finish_input_batch(None);
    assert_eq!(t.draft().map(|d| d.text()), Some("unsaved"));
    assert_eq!(t.focused(), Some(field));
}

#[test]
fn popup_cannot_leave_hover_on_a_background_action() {
    let (mut t, _, _, _) = form();
    let root = t.root();
    let menu = t.mount(root, Container::default()).unwrap();
    row(&mut t, menu, "First");
    layout(&mut t);
    t.pointer_moved([10., 6.]);
    t.open_popup(menu).unwrap();
    assert!(t.hovered().is_none());
    t.pointer_moved([8., 8.]);
    assert!(t.hovered().is_none());
}

#[test]
fn receiver_removed_after_pointer_up_cannot_retarget_the_drop() {
    for cause in 0..5 {
        let (mut t, source, _, log) = form();
        let (mut dest, receiver, _, drop) = form();
        t.bind(
            source,
            Binding {
                draggable: true,
                ..binding(Role::Button)
            },
        )
        .unwrap();
        let binding = Binding {
            accepts_drop: true,
            ..binding(Role::Button)
        };
        dest.bind(receiver, binding.clone()).unwrap();
        t.press(Left, [2., 4.]);
        t.release(Left, [502., 4.], 0.1, Some((&dest, [2., 4.])));
        assert!(t.captured().is_none());
        assert!(t.keyboard().pointer_busy);
        assert!(!events(&drop)
            .iter()
            .any(|a| matches!(a, Action::Drop { .. })));
        match cause {
            0 => {
                dest.destroy(receiver).unwrap();
                let parent = dest.root();
                let new = row(&mut dest, parent, "Different");
                dest.bind(new, binding).unwrap();
                watch(&mut dest, new, &drop);
                dest.move_to(new, parent, 0).unwrap();
                layout(&mut dest);
            }
            1 => {
                dest.invoke(receiver, "set_enabled", &[xgc_reflect::Value::Bool(false)])
                    .unwrap();
            }
            2 => {
                t.destroy(source).unwrap();
            }
            3 => {
                t.release(Left, [502., 4.], 0.2, Some((&dest, [2., 4.])));
            }
            _ => {}
        }
        t.finish_input_batch((cause != 4).then_some(&mut dest));
        assert!(!events(&drop)
            .iter()
            .any(|a| matches!(a, Action::Drop { .. })));
        assert!(!events(&log).contains(&Action::DragEnd { accepted: true }));
        assert!(!t.keyboard().pointer_busy);
    }
}

#[test]
fn divider_drag_double_click_and_release_use_physical_parts_in_three_sizes() {
    use xgc_ui::layout::{Axis, Flow, LayoutSpec};
    for (size, scale) in [([1280, 720], 1.), ([1440, 900], 1.25), ([1920, 1080], 1.5)] {
        for axis in [Axis::Horizontal, Axis::Vertical] {
            for ratio in [0.28, 0.72] {
                let mut t = WidgetTree::new();
                let root = t.root();
                t.set_layout(
                    root,
                    LayoutSpec {
                        flow: Flow::Split { axis, ratio },
                        ..Default::default()
                    },
                )
                .unwrap();
                let first = row(&mut t, root, "Name");
                t.bind(first, binding(Role::Text)).unwrap();
                row(&mut t, root, "Preview");
                t.layout(size, scale, Theme::default(), &mut |_, _| [30., 16.])
                    .unwrap();
                t.begin_edit(first, "keep".into()).unwrap();
                let bar = t.geometry(root).unwrap().divider.unwrap();
                let start = std::array::from_fn(|i| ((bar.min[i] + bar.max[i]) / 2) as f32);
                let mut end = start;
                end[axis as usize] += 51.;
                let log = trace(&mut t, root);
                t.press(Left, start);
                assert_eq!(t.captured().unwrap().part, Part::Divider);
                t.release(Left, end, 0., None);
                t.pointer_moved([0., 0.]);
                t.finish_input_batch(None);
                assert_eq!(
                    events(&log)
                        .iter()
                        .filter(|a| matches!(a,Action::Up{point,..} if *point==end))
                        .count(),
                    1
                );
                for time in [1., 1.2] {
                    t.press(Left, start);
                    t.release(Left, start, time, None);
                    t.finish_input_batch(None);
                }
                assert_eq!(
                    events(&log)
                        .into_iter()
                        .filter_map(|a| match a {
                            Action::Activate { double } => Some(double),
                            _ => None,
                        })
                        .collect::<Vec<_>>(),
                    [false, true]
                );
                t.press(Left, start);
                t.pointer_moved(end);
                t.key(named(Escape), &mut Clip::default());
                t.finish_input_batch(None);
                assert!(t.captured().is_none());
                assert_eq!(t.draft().unwrap().text(), "keep");
                assert_eq!(
                    events(&log)
                        .iter()
                        .filter(|a| matches!(a, Action::Cancel))
                        .count(),
                    1
                );
            }
        }
    }
}

#[test]
fn capture_can_stop_target_and_bubble_and_disabled_controls_cannot_be_focused() {
    let (mut t, button, _, log) = form();
    let root = t.root();
    t.on_input(root, |e| {
        if e.phase == Phase::Capture && matches!(e.action, Action::Down { .. }) {
            Reply::Handled
        } else {
            Reply::Pass
        }
    })
    .unwrap();
    t.press(Left, [2., 2.]);
    t.release(Left, [2., 2.], 1., None);
    t.finish_input_batch(None);
    assert!(events(&log).is_empty());
    assert!(t.captured().is_none());
    t.invoke(button, "set_enabled", &[xgc_reflect::Value::Bool(false)])
        .unwrap();
    assert!(t.focus(Some(button)).is_err());
    t.focus_next(false);
    assert_ne!(t.focused(), Some(button));
    let icon = row(&mut t, root, "");
    assert!(t
        .bind(
            icon,
            Binding {
                role: Role::Button,
                ..Default::default()
            }
        )
        .is_err());
    assert_eq!(t.accessible_name(icon), None);
}
