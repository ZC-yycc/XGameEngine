use super::*;
use crate::hud_ops::tests::setup;

struct Surface {
    ctx: egui::Context,
    canvas: Canvas,
    state: EditorState,
}

impl Surface {
    fn frame(&mut self, events: Vec<egui::Event>, focused: bool) -> Option<EntityId> {
        let mut picked = None;
        let area = rect([0., 0., 1280., 720.]);
        let mut tree = UiLayoutTree::default();
        tree.resolve(self.canvas.world(&self.state), [1280., 720.]);
        let input = egui::RawInput {
            screen_rect: Some(area),
            events,
            focused,
            modifiers: egui::Modifiers::SHIFT,
            ..Default::default()
        };
        let _ = self.ctx.run(input, |ctx| {
            egui::CentralPanel::default()
                .frame(egui::Frame::none())
                .show(ctx, |ui| {
                    let response = ui.allocate_rect(area, egui::Sense::click_and_drag());
                    let id = self.state.selected().unwrap();
                    picked = self
                        .canvas
                        .interact(&response, &mut self.state, &tree, id, area)
                        .unwrap();
                });
        });
        picked
    }
    fn split(&mut self) {
        use egui::Event::PointerMoved;
        let origin = pos2(40., 30.);
        self.frame(vec![], true);
        self.frame(vec![PointerMoved(origin), button(origin, true)], true);
        self.frame(vec![PointerMoved(pos2(640., 360.))], true);
        assert!(self.canvas.dragging());
    }
}
fn button(pos: Pos2, pressed: bool) -> egui::Event {
    egui::Event::PointerButton {
        pos,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::SHIFT,
    }
}

#[test]
fn split_keeps_current_rect_and_resizes_with_the_parent() {
    let (state, _, id, _) = setup();
    let before = state.world().world_data();
    let mut canvas = Canvas::new(&state).unwrap();
    canvas.anchors = true;
    let mut app = Surface {
        ctx: egui::Context::default(),
        canvas,
        state,
    };
    app.split();
    assert_eq!(app.state.world().world_data(), before);
    app.frame(vec![button(pos2(640., 360.), false)], true);
    let mut tree = UiLayoutTree::default();
    let e = element(app.state.world(), id).unwrap();
    assert_eq!((e.anchor_min, e.anchor_max), ([0., 0.], [0.5, 0.5]));
    tree.resolve(app.state.world(), [1280., 720.]);
    assert_eq!(tree.get(id).unwrap().rect, [20., 55., 200., 40.]);
    tree.resolve(app.state.world(), [1480., 920.]);
    assert_eq!(tree.get(id).unwrap().rect, [20., 55., 300., 140.]);
    assert!(app.state.undo().unwrap());
    assert_eq!(app.state.world().world_data(), before);
    assert!(!app.state.can_undo());
}

#[test]
fn interrupted_drag_does_not_write_to_a_new_selection_or_revision() {
    for case in 0..3 {
        let (state, root, id, _) = setup();
        let mut canvas = Canvas::new(&state).unwrap();
        canvas.anchors = true;
        let mut app = Surface {
            ctx: egui::Context::default(),
            canvas,
            state,
        };
        app.split();
        if case == 1 {
            app.state.select(Some(root));
        }
        if case == 2 {
            app.state
                .edit_field(
                    id,
                    UiElement::ID.0,
                    "text",
                    xgc_reflect::Value::String("A".into()),
                )
                .unwrap();
        }
        let before = app.state.world().world_data();
        app.frame(vec![button(pos2(640., 360.), false)], case != 0);
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.canvas.dragging());
    }
}

#[test]
fn edge_grips_leave_the_text_area_clear_at_preview_scale() {
    let target = rect([245., 215., 175., 17.]);
    for (point, _) in grips(target, target, &UiElement::default(), false) {
        let handle = Rect::from_center_size(point, Vec2::splat(5.));
        assert!(
            !target.intersect(handle).is_positive(),
            "手柄遮挡标题 {point:?}"
        );
    }
}

fn split_drag() -> Surface {
    let (state, _, _, _) = setup();
    let mut canvas = Canvas::new(&state).unwrap();
    canvas.anchors = true;
    let mut app = Surface {
        ctx: egui::Context::default(),
        canvas,
        state,
    };
    app.split();
    app
}

fn assert_cancelled(mut app: Surface, events: Vec<egui::Event>) {
    let before = app.state.world().world_data();
    let history = (app.state.can_undo(), app.state.can_redo());
    app.frame(events, true);
    assert!(!app.canvas.dragging());
    assert_eq!((app.state.can_undo(), app.state.can_redo()), history);
    assert_eq!(app.state.world().world_data(), before);
}

#[test]
fn hud_drag_never_crosses_a_reopened_world_with_the_same_ids() {
    let mut app = split_drag();
    let (next, _, _, _) = setup();
    assert_eq!(next.selected(), app.state.selected());
    assert_eq!(next.world().revision(), app.state.world().revision());
    app.state = next;
    assert_cancelled(app, vec![button(pos2(640., 360.), false)]);
}

#[test]
fn hud_drag_ends_even_if_the_original_selection_returns_before_release() {
    let mut app = split_drag();
    let selected = app.state.selected();
    app.state.select(None);
    app.state.select(selected);
    assert_cancelled(app, vec![button(pos2(640., 360.), false)]);
}

#[test]
fn hud_drag_cannot_replace_the_redo_branch_after_undo() {
    let mut app = split_drag();
    let id = app.state.selected().unwrap();
    app.state
        .edit_field(
            id,
            UiElement::ID.0,
            "text",
            xgc_reflect::Value::String("B".into()),
        )
        .unwrap();
    assert!(app.state.undo().unwrap());
    assert!(app.state.can_redo());
    assert_cancelled(app, vec![button(pos2(640., 360.), false)]);
}

#[test]
fn hud_drag_cancels_when_focus_returns_in_the_release_frame() {
    use egui::Event::WindowFocused;
    assert_cancelled(
        split_drag(),
        vec![
            WindowFocused(false),
            WindowFocused(true),
            button(pos2(640., 360.), false),
        ],
    );
}

#[test]
fn hud_drag_ignores_a_release_mixed_with_another_button() {
    let p = pos2(640., 360.);
    let mut extra = button(p, true);
    if let egui::Event::PointerButton { button, .. } = &mut extra {
        *button = egui::PointerButton::Secondary;
    }
    assert_cancelled(split_drag(), vec![extra, button(p, false)]);
}

#[test]
fn hud_drag_cancels_if_the_preview_resolution_changes() {
    let mut app = split_drag();
    app.canvas.size = [1920, 1080];
    assert_cancelled(app, vec![button(pos2(640., 360.), false)]);
}

#[test]
fn hud_drag_uses_the_release_before_the_last_hover() {
    let mut app = split_drag();
    app.frame(
        vec![
            button(pos2(640., 360.), false),
            egui::Event::PointerMoved(pos2(340., 195.)),
        ],
        true,
    );
    let e = element(app.state.world(), app.state.selected().unwrap()).unwrap();
    assert_eq!(e.anchor_max, [0.5, 0.5]);
    assert!(app.state.undo().unwrap());
    assert!(!app.state.can_undo());
}

#[test]
fn hud_click_keeps_the_release_target_when_the_pointer_moves_afterwards() {
    use egui::Event::PointerMoved;
    let (state, root, id, _) = setup();
    let mut app = Surface {
        ctx: egui::Context::default(),
        canvas: Canvas::new(&state).unwrap(),
        state,
    };
    let point = pos2(90., 41.);
    app.frame(vec![], true);
    app.frame(vec![PointerMoved(point), button(point, true)], true);
    let picked = app.frame(
        vec![button(point, false), PointerMoved(pos2(90., 70.))],
        true,
    );
    assert_eq!(picked, Some(root));
    assert_eq!(app.state.selected(), Some(id));
    assert!(!app.state.can_undo());
}
