use super::*;

#[test]
fn controls_have_stable_targets_at_three_widths_and_minimum_size() {
    for size in [[720, 420], [1280, 720], [1440, 900], [1920, 1080]] {
        let mut tree = Tree::new();
        let state = EditorState::demo();
        let mut bar = Bar::mount(&mut tree, &state, None).unwrap();
        bar.footer(&mut tree).unwrap();
        let mut measure = |s: &str, px: f64| [s.len() as f64 * px * 0.55, px];
        tree.layout(size, 1., Default::default(), &mut measure)
            .unwrap();
        bar.sync(&mut tree, &state, false, false).unwrap();
        tree.layout(size, 1., Default::default(), &mut measure)
            .unwrap();
        for name in ["Play", "Pause", "Step", "Undo", "Redo", "Save"] {
            let &(id, _) = bar
                .buttons
                .iter()
                .find(|(id, _)| tree.accessible_name(*id) == Some(name))
                .unwrap_or_else(|| panic!("missing {name} at {size:?}"));
            assert!(
                tree.geometry(id).unwrap().visible.size()[0] >= 26,
                "{name} at {size:?}"
            );
        }
    }
}

use std::time::Duration;
use xgc_ui::input::{DesktopClipboard, MouseButton, Stroke};
use xgc_world::{PhysicsBody, Transform, Velocity, World};

struct Toolbar {
    state: EditorState,
    tree: Tree,
    bar: Bar,
    playback: Playback<'static>,
}

impl Toolbar {
    fn new(state: EditorState) -> Self {
        let mut tree = Tree::new();
        let mut bar = Bar::mount(&mut tree, &state, None).unwrap();
        bar.footer(&mut tree).unwrap();
        let mut toolbar = Self {
            state,
            tree,
            bar,
            playback: Default::default(),
        };
        toolbar.layout();
        toolbar
    }

    fn layout(&mut self) {
        self.bar
            .sync(&mut self.tree, &self.state, self.playback.muted, false)
            .unwrap();
        self.tree
            .layout([1280, 720], 1., Default::default(), &mut |s, h| {
                [s.len() as f64 * h * 0.55, h]
            })
            .unwrap();
    }

    fn target(&self, name: &str) -> Id {
        self.bar
            .buttons
            .iter()
            .find(|(id, _)| self.tree.accessible_name(*id) == Some(name))
            .unwrap_or_else(|| panic!("{name}"))
            .0
    }

    fn click(&mut self, name: &str) {
        let rect = self.tree.geometry(self.target(name)).unwrap().visible;
        let at = std::array::from_fn(|i| ((rect.min[i] + rect.max[i]) / 2) as f32);
        self.tree.press(MouseButton::Left, at);
        self.tree.release(MouseButton::Left, at, 0.0, None);
        self.tree.finish_input_batch(None);
        self.consume();
    }

    fn consume(&mut self) {
        let Some(Command::Playback(control)) = self.bar.take() else {
            panic!("expected one playback command")
        };
        assert!(self.bar.take().is_none());
        self.playback
            .command(&mut self.state, control, [960, 540])
            .unwrap();
        self.layout();
    }

    fn chord(&mut self, mods: ModifiersState) {
        let mut clip = DesktopClipboard::default();
        for (pressed, repeat) in [(true, false), (true, true), (false, false)] {
            self.tree.key(
                Stroke {
                    key: Key::Character("P".into()),
                    pressed,
                    repeat,
                    text: None,
                    modifiers: ModifiersState::CONTROL | mods,
                },
                &mut clip,
            );
            if pressed && !repeat {
                self.consume()
            } else {
                assert!(self.bar.take().is_none())
            }
        }
    }

    fn update(&mut self, now: Instant) -> Option<Instant> {
        let next = self
            .playback
            .update(&mut self.state, [960, 540], now, &mut self.bar.feedback);
        assert!(self.bar.feedback.is_none());
        self.layout();
        next
    }
}

#[test]
fn toolbar_controls_drive_the_play_clock() {
    let mut world = World::new();
    let key = world.spawn((
        Transform::default(),
        Velocity {
            linear: [60., 0., 0.],
        },
    ));
    let entity = world.entity(key).unwrap();
    let mut app = Toolbar::new(EditorState::new(world));
    let position = |ui: &Toolbar| ui.state.entity_position(entity).unwrap()[0];
    let dt = Duration::from_secs_f32(1.0 / 60.);
    let base = Instant::now();
    assert_eq!(app.update(base), None);
    app.click("Play");
    assert!(app.state.is_playing());
    assert_eq!(app.update(base), Some(base + dt));
    assert_eq!(position(&app), 0.);
    app.update(base + dt);
    app.update(base + dt);
    assert_eq!(position(&app), 1.);
    app.click("Pause");
    assert!(app.state.is_paused());
    assert!(app.state.play.as_ref().unwrap().last_frame.is_none());
    let later = base + Duration::from_secs(10);
    app.update(later);
    assert_eq!(position(&app), 1.);
    app.click("Step");
    assert_eq!(position(&app), 2.);
    app.click("Resume");
    assert!(!app.state.is_paused());
    app.update(later);
    assert_eq!(position(&app), 2.);
    app.update(later + dt);
    assert_eq!(position(&app), 3.);
    app.click("Stop");
    assert!(!app.state.is_playing());
    assert_eq!(position(&app), 0.);
    assert_eq!(app.update(later + dt * 2), None);
}

#[test]
fn shortcuts_step_contacts_and_restore_selection_once() {
    let mut world = World::new();
    let key = world.spawn((
        Transform::default(),
        PhysicsBody {
            kind: "static".into(),
            is_sensor: true,
            ..Default::default()
        },
    ));
    let body = world.spawn((Transform::default(), PhysicsBody::default()));
    let zone = world.entity(key).unwrap();
    let player = world.entity(body).unwrap();
    let mut state = EditorState::new(world);
    state.select(Some(zone));
    let before = state.world().world_data();
    let mut app = Toolbar::new(state);
    app.chord(ModifiersState::empty());
    for name in ["Undo", "Redo", "Save", "Step"] {
        assert!(!app.tree.get::<Button>(app.target(name)).unwrap().enabled);
    }
    app.click("Mute");
    assert!(app.playback.muted);
    app.chord(ModifiersState::SHIFT);
    assert!(app.state.is_paused());
    app.chord(ModifiersState::ALT);
    let contact = (1, format!("Enter #{zone} + #{player}"));
    assert_eq!(app.state.play_log.recent.as_ref(), Some(&contact));
    app.chord(ModifiersState::ALT);
    assert_eq!(app.state.play_log.step, 2);
    assert_eq!(app.state.play_log.recent, Some(contact));
    assert!(app.state.world().collision_events().is_empty());
    app.click("Unmute");
    assert!(!app.playback.muted);
    app.chord(ModifiersState::SHIFT);
    app.chord(ModifiersState::empty());
    assert!(!app.state.is_playing());
    assert_eq!(app.state.selected(), Some(zone));
    assert_eq!(app.state.world().world_data(), before);
    assert!(!app.state.can_undo());
}
