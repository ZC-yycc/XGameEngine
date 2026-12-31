//! 在草稿快照上只执行布局、指针和焦点三个系统。试按不会驱动脚本和动画。
use super::*;
use egui::{Event, Key, PointerButton, Response, Stroke};
use xgc_host::window::WindowInput;
#[cfg(test)]
use xgc_sim::hit_test;
use xgc_sim::ui_hit_bounds;
use xgc_world::{Name, Script, UiInteraction, UiPointerEdge};

fn bounds(world: &World, id: EntityId) -> Option<Rect> {
    let key = world.key(id)?;
    let [min, max] = ui_hit_bounds(world.get(key)?, world.get(key)?)?;
    Some(Rect::from_min_max(min.into(), max.into()))
}

// 上层控件可能把一个矩形截成多块。仅用这些块绘制，边界上的点击仍交给模拟器。
fn subtract(r: Rect, cover: Rect, out: &mut Vec<Rect>) {
    let cut = r.intersect(cover);
    if !cut.is_positive() {
        out.push(r);
        return;
    }
    for piece in [
        Rect::from_min_max(r.min, pos2(r.right(), cut.top())),
        Rect::from_min_max(pos2(r.left(), cut.bottom()), r.max),
        Rect::from_min_max(pos2(r.left(), cut.top()), cut.left_bottom()),
        Rect::from_min_max(cut.right_top(), pos2(r.right(), cut.bottom())),
    ] {
        if piece.is_positive() {
            out.push(piece);
        }
    }
}

struct Areas {
    visible: Vec<Rect>,
    blocker: Option<EntityId>,
}

fn areas(world: &World, id: EntityId) -> Areas {
    let mut visible: Vec<_> = bounds(world, id)
        .filter(Rect::is_positive)
        .into_iter()
        .collect();
    let mut blocker = None;
    if !visible.is_empty() {
        // 从最上层开始扣除，使定位入口直接指向实际接收指针的对象。
        let mut covers: Vec<_> = world
            .entity_keys()
            .filter_map(|(other, _)| {
                if other <= id {
                    return None;
                }
                Some((other, bounds(world, other)?))
            })
            .collect();
        covers.sort_unstable_by_key(|(id, _)| std::cmp::Reverse(*id));
        let mut next = Vec::new();
        for (other, cover) in covers {
            if !visible.iter().any(|r| r.intersect(cover).is_positive()) {
                continue;
            }
            blocker.get_or_insert(other);
            for r in visible.drain(..) {
                subtract(r, cover, &mut next);
            }
            std::mem::swap(&mut visible, &mut next);
            if visible.is_empty() {
                break;
            }
        }
    }
    Areas { visible, blocker }
}

impl Probe {
    pub(super) fn input(
        &mut self,
        response: &Response,
        image: Rect,
        enabled: bool,
    ) -> Option<EntityId> {
        let ctx = &response.ctx;
        if !enabled
            || ctx.input(crate::app::clicks::interrupted)
            || ctx.memory(|m| m.any_popup_open())
        {
            self.cancel_press();
            return None;
        }
        let pointer = response.contains_pointer();
        if std::mem::take(&mut self.focus_canvas)
            || (pointer && ctx.input(|i| i.pointer.primary_pressed()))
        {
            response.request_focus();
            ctx.request_repaint();
        }
        let focused = response.has_focus();
        if focused {
            ctx.memory_mut(|m| {
                m.set_focus_lock_filter(
                    response.id,
                    egui::EventFilter {
                        tab: true,
                        horizontal_arrows: true,
                        vertical_arrows: true,
                        escape: false,
                    },
                )
            });
        }
        let to = handles::transform(image, self.size()).inverse();
        let map = |p: Pos2| {
            (response.rect.contains(p) && image.contains(p)).then(|| <[f32; 2]>::from(to * p))
        };
        let mut keys = WindowInput::default();
        let mut edges = Vec::new();
        ctx.input(|i| {
            for event in &i.events {
                match *event {
                    Event::Key {
                        key,
                        pressed: true,
                        repeat: false,
                        modifiers,
                        ..
                    } if focused
                        && !modifiers.command
                        && !modifiers.alt
                        && matches!(
                            key,
                            Key::Tab
                                | Key::ArrowLeft
                                | Key::ArrowRight
                                | Key::ArrowUp
                                | Key::ArrowDown
                                | Key::Enter
                                | Key::Space
                        ) =>
                    {
                        keys.replay_key(key, true)
                    }
                    Event::PointerButton {
                        pos,
                        button: PointerButton::Primary,
                        pressed,
                        ..
                    } => {
                        if pressed
                            && response.rect.contains(pos)
                            && (pointer
                                || response.is_pointer_button_down_on()
                                || response.clicked())
                        {
                            edges.push(UiPointerEdge::Press(map(pos)));
                        } else if !pressed
                            && (!edges.is_empty() || self.world.ui_pointer_capture().is_some())
                        {
                            edges.push(UiPointerEdge::Release(map(pos)));
                        }
                    }
                    _ => {}
                }
            }
        });
        let mut input = keys.take_ui_input();
        input.primary_down = ctx.input(|i| i.pointer.primary_down());
        input.pointer_edges = edges;
        input.position = response.hover_pos().and_then(map);
        if input.confirm || input.navigation.is_some() || !input.pointer_edges.is_empty() {
            ctx.request_repaint();
        }
        self.apply(input)
    }

    pub(super) fn draw(&self, p: &egui::Painter, id: EntityId, image: Rect) {
        let to = handles::transform(image, self.size());
        let Some(e) = self.interaction(id) else {
            return;
        };
        let color = if e.focused { GOLD } else { BLUE };
        for r in areas(&self.world, id).visible {
            let region = to.transform_rect(r);
            p.rect_filled(
                region,
                0.,
                color.gamma_multiply(if e.pressed { 0.32 } else { 0.12 }),
            );
            p.rect_stroke(region, 0., Stroke::new(1.5, color));
        }
    }

    pub(super) fn inspector(
        &mut self,
        ui: &mut Ui,
        id: EntityId,
        rows: &mut [crate::ComponentRow],
    ) -> (Option<EntityId>, Option<&'static str>) {
        let mut jump = None;
        let mut add = None;
        let Some(key) = self.world.key(id) else {
            return (None, None);
        };
        let Some(e) = element(&self.world, id) else {
            return (None, None);
        };
        let Some(layout) = self.world.get::<UiLayout>(key) else {
            return (None, None);
        };
        let bounds = areas(&self.world, id);
        let interaction = self.interaction(id);
        if let (Some(row), Some(s)) = (
            rows.iter_mut().find(|r| r.id == UiInteraction::ID.0),
            interaction,
        ) {
            for f in &mut row.fields {
                if let Some(v) = s.get_field(&f.schema.name) {
                    f.value = v;
                }
            }
        }
        ui.horizontal(|ui| {
            if interaction.is_none() {
                ui.colored_label(GOLD, "Missing interaction");
                if ui.button("Add Interaction").clicked() {
                    add = Some(UiInteraction::NAME);
                }
            } else if !e.interactable {
                ui.colored_label(GOLD, "Interaction disabled");
            } else if !layout.visible {
                ui.colored_label(GOLD, "Not visible");
            } else if let Some(blocker) = bounds.blocker {
                ui.colored_label(
                    GOLD,
                    if bounds.visible.is_empty() {
                        "Blocked"
                    } else {
                        "Partly blocked"
                    },
                );
                if ui.button(format!("Show #{blocker}")).clicked() {
                    jump = Some(blocker);
                }
            } else if let Some(r) = bounds.visible.first() {
                ui.label(format!("Hit area  {:.0} × {:.0} px", r.width(), r.height()))
                    .on_hover_text(format!("X {:.1}   Y {:.1}", r.left(), r.top()));
            } else {
                ui.colored_label(GOLD, "No hit area");
            }
        });
        if !self.world.has::<Script>(key) && ui.button("Add Script Component").clicked() {
            add = Some(Script::NAME);
        }
        if !self.order.is_empty() {
            let index = self.order.iter().position(|item| *item == id);
            ui.horizontal(|ui| {
                let label = match index {
                    Some(i) => format!("Tab order  {} / {}", i + 1, self.order.len()),
                    None => format!("Tab order  {}", self.order.len()),
                };
                ui.strong(label);
                if let Some(result) = &self.result {
                    ui.colored_label(MUTED, result);
                }
            });
            let mut chosen = None;
            egui::ScrollArea::vertical()
                .id_salt("hud-tab-order")
                .max_height(72.)
                .show(ui, |ui| {
                    for (i, &item) in self.order.iter().enumerate() {
                        let name = self
                            .world
                            .key(item)
                            .and_then(|k| self.world.get::<Name>(k))
                            .map_or("", |n| n.value.as_str());
                        let label = format!("{}    {name}   #{item}", i + 1);
                        let r = ui.add_sized(
                            vec2(ui.available_width(), 21.),
                            egui::Button::new(&label).selected(item == id).truncate(),
                        );
                        if r.clicked() {
                            chosen = Some(item);
                        }
                        r.on_hover_text(label);
                    }
                });
            if let Some(target) = chosen {
                self.focus(target);
                jump = chosen;
            }
        }
        ui.colored_label(MUTED, "Tab or arrows to focus. Enter or Space to test.")
            .on_hover_text("Tests input only. Use Play to run scripts.");
        (jump, add)
    }
}

#[test]
fn clipped_target_and_overlapping_blocker_match_game_hit_test() {
    use xgc_world::Parent;
    let mut world = World::new();
    let panel = world.spawn((
        UiElement {
            interactable: false,
            offset_min: [10., 10.],
            offset_max: [130., 120.],
            clip_children: true,
            ..Default::default()
        },
        UiLayout::default(),
    ));
    let parent = world.entity(panel).unwrap();
    let button = world.spawn((
        UiElement {
            kind: "button".into(),
            offset_max: [160., 100.],
            ..Default::default()
        },
        Parent { entity: parent },
        UiLayout::default(),
        UiInteraction::default(),
    ));
    let id = world.entity(button).unwrap();
    let cover = world.spawn((
        UiElement {
            offset_min: [50., 40.],
            offset_max: [80., 70.],
            ..Default::default()
        },
        UiLayout::default(),
    ));
    let blocker = world.entity(cover).unwrap();
    let test = Probe::new(&EditorState::new(world), [480, 320], false).unwrap();
    assert_eq!(test.order, [id]);
    let result = areas(&test.world, id);
    assert_eq!(result.blocker, Some(blocker));
    assert_eq!(result.visible.len(), 4);
    let area: f32 = result.visible.iter().map(Rect::area).sum();
    assert_eq!(area, 120. * 100. - 30. * 30.);
    for piece in result.visible {
        assert_eq!(
            hit_test(&test.world, piece.center().into()),
            test.world.key(id)
        );
    }
    assert_eq!(hit_test(&test.world, [50., 40.]), test.world.key(blocker));
    assert_eq!(hit_test(&test.world, [131., 50.]), None);
}

#[test]
fn keyboard_moves_between_buttons_in_the_snapshot_only() {
    let mut world = World::new();
    let [left, right] = [20., 200.].map(|x| {
        let key = world.spawn((
            UiElement {
                kind: "button".into(),
                offset_min: [x, 30.],
                offset_max: [x + 80., 60.],
                ..Default::default()
            },
            UiLayout::default(),
            UiInteraction::default(),
        ));
        world.entity(key).unwrap()
    });
    let state = EditorState::new(world);
    let before = state.world().world_data();
    let mut test = Probe::new(&state, [320, 240], true).unwrap();
    let ctx = egui::Context::default();
    let mut frame = |key: Option<Key>| {
        let mut selected = None;
        let events = key
            .into_iter()
            .map(|key| Event::Key {
                key,
                physical_key: None,
                pressed: true,
                repeat: false,
                modifiers: egui::Modifiers::NONE,
            })
            .collect();
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(320., 240.), egui::Sense::click_and_drag());
                    selected = test.input(&response, rect, true);
                });
            },
        );
        selected
    };
    frame(None);
    frame(None);
    for (key, id) in [
        (Key::Tab, left),
        (Key::ArrowRight, right),
        (Key::Enter, right),
        (Key::ArrowLeft, left),
    ] {
        assert_eq!(frame(Some(key)), Some(id), "{key:?}");
    }
    assert_eq!(before, state.world().world_data());
}

#[test]
fn hud_probe_rebuilds_when_the_world_reopens_at_the_same_revision() {
    fn create(text: &str) -> EditorState {
        let mut world = World::new();
        let key = world.spawn((
            UiElement {
                text: text.into(),
                ..Default::default()
            },
            UiLayout::default(),
        ));
        let id = world.entity(key).unwrap();
        let mut state = EditorState::new(world);
        state.select(Some(id));
        state
    }
    let mut app = EditorApp::new(create("First"), Default::default());
    let mut canvas = Canvas::new(&app.state).unwrap();
    canvas.probe = Some(Probe::new(&app.state, canvas.size, true).unwrap());
    app.hud = Some(canvas);
    let next = create("Second");
    assert_eq!(app.state.selected(), next.selected());
    assert_eq!(app.state.world().revision(), next.world().revision());
    app.state = next;
    app.sync_hud();
    let shown = app.hud.as_ref().unwrap().world(&app.state);
    assert_eq!(
        element(shown, app.state.selected().unwrap()).unwrap().text,
        "Second"
    );
}

#[test]
fn hud_probe_focus_loss_even_within_a_frame_cancels_a_press() {
    let mut world = World::new();
    let key = world.spawn((
        UiElement {
            kind: "button".into(),
            offset_max: [180., 120.],
            ..Default::default()
        },
        UiLayout::default(),
        UiInteraction::default(),
    ));
    let id = world.entity(key).unwrap();
    let mut test = Probe::new(&EditorState::new(world), [320, 240], true).unwrap();
    let ctx = egui::Context::default();
    let p = pos2(52., 54.);
    let event = |pressed| Event::PointerButton {
        pos: p,
        button: PointerButton::Primary,
        pressed,
        modifiers: egui::Modifiers::NONE,
    };
    let mut frame = |events| {
        let mut selected = None;
        let _ = ctx.run(
            egui::RawInput {
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| {
                    let (rect, response) =
                        ui.allocate_exact_size(vec2(320., 240.), egui::Sense::click_and_drag());
                    selected = test.input(&response, rect, true);
                });
            },
        );
        (selected, test.interaction(id).unwrap().pressed)
    };
    frame(vec![]);
    frame(vec![Event::PointerMoved(p)]);
    assert_eq!(frame(vec![event(true)]), (None, true));
    assert_eq!(
        frame(vec![
            Event::WindowFocused(false),
            Event::WindowFocused(true),
            event(false)
        ]),
        (None, false)
    );
    assert_eq!(frame(vec![event(true)]), (None, true));
    assert_eq!(frame(vec![event(false)]), (Some(id), false));
}

#[test]
fn hud_probe_does_not_rebind_a_stale_target_to_the_next_scene() {
    let (state, root, _, _) = crate::hud_ops::tests::setup();
    let mut app = EditorApp::new(state, Default::default());
    let mut canvas = Canvas::new(&app.state).unwrap();
    canvas.probe = Some(Probe::new(&app.state, canvas.size, true).unwrap());
    app.hud = Some(canvas);
    let (next, _, id, _) = crate::hud_ops::tests::setup();
    app.state = next;
    app.reveal_hud_target(root);
    assert_eq!(app.state.selected(), Some(id));
    app.sync_hud();
    app.reveal_hud_target(root);
    assert_eq!(app.state.selected(), Some(root));
    assert!(!app.state.can_undo());
}
