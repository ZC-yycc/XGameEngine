//! 布局只用物理像素做命中。固定度量使逻辑尺寸、取整和失效次数可以精确断言。
use xgc_reflect::{FieldPath, Value};
use xgc_ui::layout::{
    Axis, Damage, Flow, Hit, LayoutSpec, LayoutStats, Length, Part, Pixels, Theme, Update,
};
use xgc_ui::{Button, Container, NumberBox, WidgetId, WidgetTree};

fn mono(s: &str, px: f64) -> [f64; 2] {
    [s.chars().count() as f64 * px / 2., px]
}
fn run(tree: &mut WidgetTree, size: [u32; 2], scale: f64) -> LayoutStats {
    tree.layout(size, scale, Theme::default(), &mut mono)
        .unwrap()
}
fn body(widget: WidgetId) -> Option<Hit> {
    Some(Hit {
        widget,
        part: Part::Body,
    })
}
fn flow(flow: Flow) -> LayoutSpec {
    LayoutSpec {
        flow,
        ..Default::default()
    }
}
fn path(name: &str) -> FieldPath {
    FieldPath::parse(name).unwrap()
}

#[test]
fn reflected_changes_invalidate_only_the_required_work() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let branch = tree.mount(root, Container::default()).unwrap();
    let button = tree.mount(branch, Button::new("Save")).unwrap();
    let other = tree.mount(root, Container::default()).unwrap();
    let number = tree.mount(other, NumberBox::default()).unwrap();
    tree.mount(other, Button::new("Revert")).unwrap();
    let size = [640, 360];
    assert_eq!(
        run(&mut tree, size, 1.25),
        LayoutStats {
            measured: 6,
            arranged: 6,
            text_runs: 2
        }
    );
    tree.take_updates();
    assert_eq!(tree.update_hover(Some([1, 1])), body(button));
    assert_eq!(
        tree.take_updates(),
        [Update {
            widget: button,
            damage: Damage::PAINT
        }]
    );
    assert_eq!(tree.update_hover(Some([11, 8])), body(button));
    assert!(tree.take_updates().is_empty());
    let hover = run(&mut tree, size, 1.25);
    assert_eq!(hover, LayoutStats::default());

    tree.invoke(button, "set_enabled", &[Value::Bool(false)])
        .unwrap();
    assert_eq!(tree.hovered(), body(branch));
    assert_eq!(
        tree.take_updates(),
        [
            Update {
                widget: button,
                damage: Damage::HIT
            },
            Update {
                widget: branch,
                damage: Damage::PAINT
            }
        ]
    );
    tree.write(button, &path("button.enabled"), Value::Bool(true))
        .unwrap();
    assert_eq!(tree.hovered(), body(button));
    assert_eq!(tree.take_updates()[0].damage, Damage::HIT);
    tree.invoke(number, "increment", &[]).unwrap();
    assert_eq!(
        tree.take_updates(),
        [Update {
            widget: number,
            damage: Damage {
                text: true,
                ..Damage::PAINT
            }
        }]
    );
    assert_eq!(run(&mut tree, size, 1.25), LayoutStats::default());

    tree.write(
        button,
        &path("button.label"),
        Value::String("Save as".into()),
    )
    .unwrap();
    assert_eq!(
        tree.take_updates(),
        [Update {
            widget: button,
            damage: Damage::TEXT
        }]
    );
    assert!(tree.geometry(button).is_none() && tree.hit_test([1, 1]).is_none());
    let rename = run(&mut tree, size, 1.25);
    assert_eq!(
        rename,
        LayoutStats {
            measured: 3,
            arranged: 3,
            text_runs: 1
        }
    );
    assert_eq!(tree.desired_size(button), Some([65., 26.]));
    let resize = run(&mut tree, [321, 360], 1.25);
    assert_eq!(
        resize,
        LayoutStats {
            measured: 0,
            arranged: 6,
            text_runs: 0
        }
    );
    println!("nodes=6 hover={hover:?} rename={rename:?} resize={resize:?}");
    assert!(tree.update_hover(None).is_none());
    let theme = Theme {
        font_revision: 1,
        ..Default::default()
    };
    assert_eq!(
        tree.layout(size, 1.25, theme, &mut mono).unwrap().text_runs,
        2
    );
    assert_eq!(
        tree.layout(size, 1.5, theme, &mut mono).unwrap().text_runs,
        2
    );
}

#[test]
fn row_shares_surplus_and_clips_fixed_children_in_a_narrow_column() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let row = tree
        .mount(
            root,
            Container {
                padding: 2.,
                gap: 4.,
            },
        )
        .unwrap();
    tree.set_layout(row, flow(Flow::Row)).unwrap();
    let a = tree.mount(row, Button::new("A")).unwrap();
    let b = tree.mount(row, Button::new("B")).unwrap();
    let c = tree.mount(row, NumberBox::default()).unwrap();
    for (id, width) in [
        (a, Length::Fill(1.)),
        (b, Length::Fill(3.)),
        (c, Length::Fixed(30.)),
    ] {
        tree.set_layout(
            id,
            LayoutSpec {
                width,
                ..Default::default()
            },
        )
        .unwrap();
    }
    run(&mut tree, [128, 100], 1.);
    assert_eq!(tree.desired_size(row), Some([88., 30.]));
    assert_eq!(tree.geometry(a).unwrap().bounds.size(), [33., 26.]);
    assert_eq!(tree.geometry(b).unwrap().bounds.size(), [53., 26.]);
    assert_eq!(tree.hit_test([35, 10]), body(row));
    assert_eq!(tree.hit_test([39, 10]), body(b));
    tree.write(row, &path("container.gap"), Value::F64(1.))
        .unwrap();
    assert_eq!(run(&mut tree, [23, 90], 1.).text_runs, 0);
    assert_eq!(tree.geometry(a).unwrap().visible.size()[0], 0);
    assert_eq!(
        tree.geometry(c).unwrap().visible,
        Pixels {
            min: [4, 2],
            max: [21, 28]
        }
    );
    assert_eq!(tree.hit_test([20, 5]), body(c));
    assert_eq!(tree.hit_test([21, 5]), body(row));
}

#[test]
fn stacking_follows_order_and_recycled_slots_forget_hover_and_geometry() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    tree.set_layout(root, flow(Flow::Stack)).unwrap();
    let a = tree.mount(root, Button::new("Back")).unwrap();
    let b = tree.mount(root, Button::new("Front")).unwrap();
    run(&mut tree, [48, 32], 1.);
    assert_eq!(tree.update_hover(Some([0, 0])), body(b));
    tree.move_to(a, root, 1).unwrap();
    run(&mut tree, [48, 32], 1.);
    assert_eq!(tree.hovered(), body(a));
    tree.destroy(a).unwrap();
    let c = tree.mount(root, NumberBox::default()).unwrap();
    assert!(tree.hovered().is_none());
    run(&mut tree, [48, 32], 1.);
    assert_eq!(tree.hovered(), body(c));
    assert!(tree.geometry(a).is_none());
    assert!(tree.take_updates().iter().all(|u| u.widget != a));
    run(&mut tree, [0, 0], 1.);
    assert!(tree.hovered().is_none());
}

#[test]
fn split_has_one_shared_edge_for_each_neighbor_at_every_width() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let left = tree
        .mount(root, Button::new("A very long selection ".repeat(60)))
        .unwrap();
    let right = tree.mount(root, NumberBox::default()).unwrap();
    for axis in [Axis::Horizontal, Axis::Vertical] {
        let i = axis as usize;
        tree.set_layout(root, flow(Flow::Split { axis, ratio: 0.37 }))
            .unwrap();
        for scale in [1., 1.25, 1.5, 1.75] {
            for length in (0..45).chain([319, 1280, 1440, 1920]) {
                let mut size = [120, 120];
                size[i] = length;
                run(&mut tree, size, scale);
                let d = tree.geometry(root).unwrap().divider.unwrap();
                let start = ((length as f64 - 6. * scale).max(0.) * 0.37).round() as u32;
                let end = (((length as f64 - 6. * scale).max(0.) * 0.37 + 6. * scale).round()
                    as u32)
                    .min(length);
                assert_eq!((d.min[i], d.max[i]), (start, end));
                assert_eq!(tree.geometry(left).unwrap().visible.max[i], start);
                assert_eq!(tree.geometry(right).unwrap().visible.min[i], end);
                for x in 0..=length {
                    let mut p = [0, 0];
                    p[i] = x;
                    let hit = if x < start {
                        body(left)
                    } else if x < end {
                        Some(Hit {
                            widget: root,
                            part: Part::Divider,
                        })
                    } else if x < length {
                        body(right)
                    } else {
                        None
                    };
                    assert_eq!(tree.hit_test(p), hit);
                }
            }
        }
        let before = tree.geometry(root).unwrap().divider.unwrap().min[i];
        assert!(tree.drag_divider(root, 17.).unwrap());
        assert_eq!(
            run(
                &mut tree,
                if i == 0 { [1920, 120] } else { [120, 1920] },
                1.75
            )
            .measured,
            0
        );
        assert_eq!(
            tree.geometry(root).unwrap().divider.unwrap().min[i],
            before + 17
        );
        tree.drag_divider(root, -4000.).unwrap();
        run(&mut tree, [200, 200], 1.5);
        assert_eq!(tree.geometry(left).unwrap().visible.size()[i], 0);
    }
}

#[test]
fn split_rejects_a_third_child_without_detaching_or_queuing() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let panel = tree.mount(root, Container::default()).unwrap();
    let sibling = tree.mount(root, Button::default()).unwrap();
    tree.mount(root, NumberBox::default()).unwrap();
    let split = flow(Flow::Split {
        axis: Axis::Horizontal,
        ratio: 0.5,
    });
    tree.set_layout(panel, split).unwrap();
    tree.mount(panel, Button::default()).unwrap();
    tree.mount(panel, NumberBox::default()).unwrap();
    tree.take_updates();
    assert!(tree.set_layout(root, split).is_err());
    assert!(tree.mount(panel, Button::default()).is_err());
    assert!(tree.move_to(sibling, panel, 0).is_err());
    assert_eq!(tree.parent(sibling).unwrap(), Some(root));
    assert_eq!(tree.children(panel).unwrap().len(), 2);
    assert_eq!(tree.layout_spec(root).unwrap(), LayoutSpec::default());
    assert!(tree.take_updates().is_empty());
}

#[test]
fn nested_scroll_clips_both_axes_and_retargets_a_stationary_pointer() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    tree.set_layout(
        root,
        LayoutSpec {
            scroll: [true, true],
            ..Default::default()
        },
    )
    .unwrap();
    let panel = tree
        .mount(
            root,
            Container {
                gap: 0.,
                padding: 4.,
            },
        )
        .unwrap();
    tree.set_layout(
        panel,
        LayoutSpec {
            width: Length::Fixed(150.),
            height: Length::Fixed(130.),
            scroll: [false, true],
            ..Default::default()
        },
    )
    .unwrap();
    let ids: Vec<_> = (0..10)
        .map(|n| tree.mount(panel, Button::new(format!("Line {n}"))).unwrap())
        .collect();
    let size = [140, 115];
    run(&mut tree, size, 1.25);
    let g = *tree.geometry(root).unwrap();
    assert_eq!(
        g.content,
        Pixels {
            min: [0, 0],
            max: [125, 100]
        }
    );
    assert_eq!(g.max_scroll, [50., 50.]);
    assert_eq!(tree.update_hover(Some([10, 10])), body(ids[0]));
    for axis in [Axis::Horizontal, Axis::Vertical] {
        let bar = g.bars[axis as usize].unwrap();
        let mut end = bar.track.min;
        end[axis as usize] = bar.track.max[axis as usize] - 1;
        assert_eq!(
            tree.hit_test(bar.thumb.min),
            Some(Hit {
                widget: root,
                part: Part::Thumb(axis)
            })
        );
        assert_eq!(
            tree.hit_test(end),
            Some(Hit {
                widget: root,
                part: Part::Track(axis)
            })
        );
    }
    assert!(tree.scroll_to(root, [200., 200.]).unwrap());
    assert!(tree.scroll_to(panel, [0., 26.]).unwrap());
    assert_eq!(run(&mut tree, size, 1.25).text_runs, 0);
    assert_eq!(tree.geometry(root).unwrap().offset, [50., 50.]);
    assert_eq!(tree.hovered(), body(ids[3]));
    assert_eq!(tree.geometry(ids[0]).unwrap().visible.size()[1], 0);
    assert_eq!(tree.geometry(ids[3]).unwrap().visible.min, [0, 8]);
    assert_eq!(tree.geometry(ids[3]).unwrap().visible.max[0], 105);
    assert_eq!(tree.hit_test([104, 10]), body(ids[3]));
    assert_eq!(tree.hit_test([105, 10]).unwrap().widget, panel);
    assert!(!tree.scroll_to(root, [99., 99.]).unwrap());
    run(&mut tree, [500, 500], 1.25);
    assert_eq!(tree.geometry(root).unwrap().offset, [0.; 2]);
    assert_eq!(tree.geometry(root).unwrap().bars, [None, None]);
    assert_eq!(tree.geometry(root).unwrap().content.max, [485, 485]);
}

#[test]
fn invalid_metrics_are_rejected_and_failed_measurement_can_retry() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let id = tree.mount(root, Button::new("New")).unwrap();
    for width in [Length::Fixed(-1.), Length::Fill(0.), Length::Fill(f64::NAN)] {
        assert!(tree
            .set_layout(
                id,
                LayoutSpec {
                    width,
                    ..Default::default()
                }
            )
            .is_err());
    }
    assert!(tree.set_layout(id, flow(Flow::Row)).is_err());
    assert!(tree.scroll_to(id, [0.; 2]).is_err());
    assert!(tree
        .layout([12, 24], 0., Theme::default(), &mut mono)
        .is_err());
    for bad in [[-1., 1.], [1., f64::NAN], [1., f64::INFINITY]] {
        assert!(
            tree.layout([12, 24], 1., Theme::default(), &mut |_, _| bad)
                .is_err(),
            "{bad:?}"
        );
        assert!(tree.geometry(id).is_none());
    }
    assert_eq!(run(&mut tree, [12, 24], 1.).measured, 2);
}

#[test]
fn deep_layout_uses_work_lists_and_skips_clean_frames() {
    let mut tree = WidgetTree::new();
    let mut parent = tree.root();
    for _ in 0..4096 {
        parent = tree.mount(parent, Container::default()).unwrap();
    }
    let leaf = tree.mount(parent, Button::new("End")).unwrap();
    assert_eq!(run(&mut tree, [80, 80], 1.).arranged, 4098);
    assert_eq!(tree.update_hover(Some([10, 10])), body(leaf));
    assert_eq!(run(&mut tree, [80, 80], 1.), LayoutStats::default());
}

#[test]
fn thumb_travel_uses_physical_pixels_and_the_minimum_grip() {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    tree.set_layout(
        root,
        LayoutSpec {
            scroll: [false, true],
            ..Default::default()
        },
    )
    .unwrap();
    let child = tree.mount(root, NumberBox::default()).unwrap();
    tree.set_layout(
        child,
        LayoutSpec {
            height: Length::Fixed(1000.),
            ..Default::default()
        },
    )
    .unwrap();
    run(&mut tree, [250, 125], 1.25);
    assert_eq!(
        tree.geometry(root).unwrap().bars[1].unwrap().thumb.size()[1],
        25
    );
    assert!(tree.drag_thumb(root, Axis::Vertical, 50.).unwrap());
    assert_eq!(run(&mut tree, [250, 125], 1.25).measured, 0);
    let g = tree.geometry(root).unwrap();
    assert_eq!(g.offset, [0., 450.]);
    assert_eq!(g.bars[1].unwrap().thumb.min[1], 50);
    assert!(tree.drag_thumb(root, Axis::Vertical, 200.).unwrap());
    run(&mut tree, [250, 125], 1.25);
    assert_eq!(tree.geometry(root).unwrap().offset, [0., 900.]);
    assert!(!tree.drag_thumb(root, Axis::Vertical, 10.).unwrap());
    assert!(tree.drag_thumb(root, Axis::Vertical, f64::NAN).is_err());
}
