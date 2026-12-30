use std::path::PathBuf;

use xgc_base::EntityKey;
use xgc_host::ScriptedRunner;
use xgc_sim::{InputMap, InputState, KeyCode};
use xgc_world::{Script, Transform, Velocity, World};

struct InputScript {
    root: PathBuf,
    runner: ScriptedRunner,
    entity: EntityKey,
}

impl InputScript {
    fn new(name: &str, source: &str) -> Self {
        let root =
            std::env::temp_dir().join(format!("xgc_host_input_{name}_{}", std::process::id()));
        std::fs::create_dir_all(&root).unwrap();
        std::fs::write(root.join("input.lua"), source).unwrap();
        let mut world = World::new();
        let entity = world.spawn((
            Transform::default(),
            Velocity::default(),
            Script {
                paths: vec!["input.lua".into()],
            },
        ));
        let (runner, _) =
            ScriptedRunner::with_assets(world, xgc_host::asset_paths(Some(&root), &[]));
        Self {
            root,
            runner,
            entity,
        }
    }

    fn velocity(&self) -> [f32; 3] {
        self.runner
            .world()
            .get::<Velocity>(self.entity)
            .unwrap()
            .linear
    }
}

impl Drop for InputScript {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.root);
    }
}

#[test]
fn input_context_reuses_space_for_pause_and_resume_only_after_release() {
    let map = InputMap::parse_ron(
        r#"InputMap(
        actions:{"Jump":[Key(Space)],"Resume":[Key(Space)]},
        axes:{"Move":(positive:[Key(KeyD)])},
        contexts:{"Jump":Gameplay,"Resume":PausedMenu,"Move":Gameplay}
    )"#,
    )
    .unwrap();
    let mut game = InputScript::new(
        "contexts",
        r#"
    function update(ctx)
        assert(not action_pressed(ctx,"Resume") and not action_down(ctx,"Resume"),"menu active during gameplay")
        if action_pressed(ctx,"Jump") then
            assert(axis(ctx,"Move")==1)
            set_game_paused(ctx,true)
        else
            assert(not action_down(ctx,"Jump") and axis(ctx,"Move")==0 and not action_released(ctx,"Jump"))
        end
    end
    function paused_update(ctx)
        assert(not action_pressed(ctx,"Jump") and not action_down(ctx,"Jump") and axis(ctx,"Move")==0)
        if action_pressed(ctx,"Resume") then
            assert(action_down(ctx,"Resume"))
            set_game_paused(ctx,false)
        else
            assert(not action_down(ctx,"Resume") and not action_released(ctx,"Resume"))
        end
    end"#,
    );
    let held = InputState {
        keys: [KeyCode::Space, KeyCode::KeyD].into(),
        ..Default::default()
    };
    for pressed in [true, true, false, true, true, false] {
        let empty = InputState::default();
        game.runner
            .apply_input(&map, if pressed { &held } else { &empty });
        game.runner.step().unwrap();
    }
    #[cfg(feature = "window-input")]
    {
        let mut input = xgc_host::window::WindowInput::default();
        for state in [true, true, false, true, true, false] {
            input.key(KeyCode::Space, state);
            input.key(KeyCode::KeyD, state);
            game.runner.step_window(Some(&map), &mut input).unwrap();
        }
    }
}

#[test]
#[cfg(feature = "window-input")]
fn input_context_player_conflicts_require_overlapping_modes() {
    use xgc_host::window::{InputDevice, SettingsMenu};
    let mut game = InputScript::new("context_conflicts", "");
    let mut map = Some(
        InputMap::parse_ron(
            r#"(
        actions:{"Jump":[Key(Space),Pad(South)],"Resume":[Key(Space),Pad(South)]},
        axes:{"Move":(positive:[Key(Space)])},
        contexts:{"Jump":Gameplay,"Resume":PausedMenu,"Move":Gameplay}
    )"#,
        )
        .unwrap(),
    );
    let mut menu = SettingsMenu::new(&game.runner, &mut map);
    menu.open(&mut game.runner);
    let keys = menu.bindings(InputDevice::Keyboard);
    assert!(keys[0].shared && keys[3].shared);
    assert!(!keys[1].shared);
    assert!(menu
        .bindings(InputDevice::Controller)
        .iter()
        .all(|row| !row.shared));
}

#[test]
fn input_context_new_chord_uses_held_modifier_without_triggering_its_own_action() {
    use KeyCode::*;
    let map = InputMap::parse_ron(
        r#"(
        actions:{"Check":[Combo((key:KeyD,control:true))],"Hold":[Key(ControlLeft)]},
        contexts:{"Check":PausedMenu,"Hold":PausedMenu}
    )"#,
    )
    .unwrap();
    let mut game = InputScript::new(
        "held_modifier",
        r#"
    function update(ctx)
        set_game_paused(ctx,true)
    end
    function paused_update(ctx)
        assert(not action_down(ctx,"Hold") and not action_pressed(ctx,"Hold"))
        assert(action_pressed(ctx,"Check") and action_down(ctx,"Check"),"fresh chord must be held")
    end"#,
    );
    for keys in [vec![ControlLeft], vec![ControlLeft, KeyD]] {
        game.runner.apply_input(
            &map,
            &InputState {
                keys: keys.into_iter().collect(),
                ..Default::default()
            },
        );
        game.runner.step().unwrap();
    }
}

#[test]
fn input_context_rejects_missing_and_ambiguous_targets() {
    for text in [
        r#"(contexts:{"Ghost":Gameplay})"#,
        r#"(actions:{"Move":[]},axes:{"Move":()},contexts:{"Move":PausedMenu})"#,
    ] {
        assert!(InputMap::parse_ron(text).unwrap_err().contains("唯一"));
    }
}

#[test]
fn chord_release_is_only_sent_to_the_pressed_combination() {
    use KeyCode::*;
    let map = InputMap::parse_ron(
        r#"InputMap(actions: {
        "Ctrl": [Combo((key:KeyD,control:true))],
        "Shift": [Combo((key:KeyD,shift:true))],
    })"#,
    )
    .unwrap();
    let mut game = InputScript::new(
        "chords",
        r#"
        function update(ctx)
            set_velocity(ctx,self_id(ctx),action_released(ctx,"Ctrl") and 1 or 0,
                action_released(ctx,"Shift") and 1 or 0, action_pressed(ctx,"Ctrl") and 1 or 0)
        end"#,
    );
    let mut step = |keys: &[KeyCode]| {
        game.runner.apply_input(
            &map,
            &InputState {
                keys: keys.iter().copied().collect(),
                ..Default::default()
            },
        );
        game.runner.step().unwrap();
        game.velocity()
    };
    assert_eq!(step(&[KeyD]), [0.; 3]);
    assert_eq!(
        step(&[]),
        [0.; 3],
        "只按 D 不应向 Ctrl+D 和 Shift+D 发送释放"
    );
    assert_eq!(step(&[ControlRight, KeyD]), [0., 0., 1.]);
    assert_eq!(step(&[ShiftLeft, KeyD]), [0.; 3]);
    assert_eq!(step(&[ShiftLeft]), [1., 0., 0.]);
    assert_eq!(step(&[ShiftLeft, KeyD]), [0.; 3]);
    assert_eq!(step(&[]), [0., 1., 0.]);

    #[cfg(feature = "window-input")]
    {
        let mut input = xgc_host::window::WindowInput::default();
        for key in [ControlLeft, KeyD] {
            input.key(key, true);
        }
        input.key(ControlLeft, false);
        input.key(ShiftLeft, true);
        input.key(KeyD, false);
        game.runner.step_window(Some(&map), &mut input).unwrap();
        assert_eq!(game.velocity(), [1., 0., 1.]);
        input.key(KeyD, true);
        input.lose_focus();
        game.runner.step_window(Some(&map), &mut input).unwrap();
        assert_eq!(game.velocity(), [0., 1., 0.]);
    }
    #[cfg(feature = "editor-window")]
    {
        use egui::{Context, Event, Key, Modifiers, RawInput};
        let mut input = xgc_host::window::WindowInput::default();
        let ctx = Context::default();
        let key = |pressed, modifiers| Event::Key {
            key: Key::D,
            physical_key: Some(Key::D),
            pressed,
            repeat: false,
            modifiers,
        };
        for (events, expected) in [
            (vec![key(true, Modifiers::CTRL)], [0., 0., 1.]),
            (vec![key(false, Modifiers::NONE)], [1., 0., 0.]),
            (
                vec![key(true, Modifiers::NONE), key(false, Modifiers::SHIFT)],
                [0.; 3],
            ),
            (
                vec![key(true, Modifiers::SHIFT), key(false, Modifiers::CTRL)],
                [0., 1., 0.],
            ),
        ] {
            let _ = ctx.run(
                RawInput {
                    events,
                    ..Default::default()
                },
                |ctx| input.sample(ctx, None),
            );
            game.runner.step_window(Some(&map), &mut input).unwrap();
            assert_eq!(game.velocity(), expected);
        }
    }
}

#[test]
fn action_press_is_visible_for_one_step_while_axis_stays_held() {
    let mut fixture = InputScript::new(
        "headless",
        r#"
        function update(ctx)
            assert(not action_down(ctx, 'Unknown'))
            assert(not action_pressed(ctx, 'Unknown'))
            assert(not action_released(ctx, 'Unknown'))
            local x = axis(ctx, 'MoveX')
            local pressed = action_pressed(ctx, 'Jump')
            local down = action_down(ctx, 'Jump')
            local released = action_released(ctx, 'Jump')
            set_velocity(ctx, self_id(ctx), x, pressed and 9 or 0, down and 1 or released and 2 or 0)
        end
        "#,
    );
    let map = InputMap::parse_ron(
        r#"InputMap(actions: {"Jump": [Key(Space)]}, axes: {"MoveX": (positive: [Key(KeyD)], negative: [Key(KeyA)])})"#,
    )
    .unwrap();
    let mut state = InputState::default();
    state.keys.extend([KeyCode::KeyD, KeyCode::Space]);
    fixture.runner.apply_input(&map, &state);
    fixture.runner.step().unwrap();
    assert_eq!(fixture.velocity(), [1.0, 9.0, 1.0]);

    fixture.runner.apply_input(&map, &state);
    fixture.runner.step().unwrap();
    assert_eq!(fixture.velocity(), [1.0, 0.0, 1.0]);
    fixture.runner.step().unwrap();
    assert_eq!(fixture.velocity(), [1.0, 0.0, 1.0]);

    state.keys.clear();
    fixture.runner.apply_input(&map, &state);
    fixture.runner.step().unwrap();
    assert_eq!(fixture.velocity(), [0.0, 0.0, 2.0]);
    fixture.runner.step().unwrap();
    assert_eq!(fixture.velocity(), [0.0; 3]);
}

#[cfg(feature = "editor-window")]
#[test]
fn short_window_press_survives_multiple_repaints_and_runs_once() {
    use egui::{Context, Event, Key, Modifiers, RawInput};
    use xgc_host::window::WindowInput;

    let mut fixture = InputScript::new(
        "window",
        r#"
        local presses, releases = 0, 0
        function update(ctx)
            if action_pressed(ctx, 'Jump') then presses = presses + 1 end
            if action_released(ctx, 'Jump') then releases = releases + 1 end
            set_velocity(ctx, self_id(ctx), presses, releases, action_down(ctx, 'Jump') and 1 or 0)
        end
        "#,
    );
    let map = InputMap::parse_ron(r#"InputMap(actions: {"Jump": [Key(Space)]})"#).unwrap();
    let context = Context::default();
    let mut input = WindowInput::default();
    let sample = |input: &mut WindowInput, events| {
        let _ = context.run(
            RawInput {
                events,
                ..RawInput::default()
            },
            |ctx| input.sample(ctx, None),
        );
    };
    let key = |pressed, repeat| Event::Key {
        key: Key::Space,
        physical_key: Some(Key::Space),
        pressed,
        repeat,
        modifiers: Modifiers::NONE,
    };
    for pressed in [true, false] {
        sample(&mut input, vec![key(pressed, false)]);
    }
    for _ in 0..3 {
        fixture.runner.step_window(Some(&map), &mut input).unwrap();
        assert_eq!(fixture.velocity(), [1.0, 1.0, 0.0]);
    }

    sample(&mut input, vec![key(true, false)]);
    fixture.runner.step_window(Some(&map), &mut input).unwrap();
    assert_eq!(fixture.velocity(), [2.0, 1.0, 1.0]);
    sample(&mut input, vec![key(true, true)]);
    fixture.runner.step_window(Some(&map), &mut input).unwrap();
    assert_eq!(fixture.velocity(), [2.0, 1.0, 1.0]);

    sample(&mut input, vec![key(false, false), key(true, false)]);
    sample(&mut input, vec![Event::WindowFocused(false)]);
    fixture.runner.step_window(Some(&map), &mut input).unwrap();
    assert_eq!(fixture.velocity(), [2.0, 1.0, 0.0]);
    sample(
        &mut input,
        vec![Event::WindowFocused(true), key(false, false)],
    );
    fixture.runner.step_window(Some(&map), &mut input).unwrap();
    assert_eq!(fixture.velocity(), [2.0, 1.0, 0.0]);
}

#[test]
fn headless_input_snapshot_reaches_entity_key_and_mouse_api() {
    let mut fixture = InputScript::new(
        "entity_keys",
        r#"
        function update(ctx)
            local w = key_down(ctx, 'W') and 1 or 0
            local space = key_pressed(ctx, 'Space') and 1 or 0
            local left = mouse_down(ctx, 'left') and 1 or 0
            local right = mouse_pressed(ctx, 'RMB') and 2 or 0
            set_velocity(ctx, self_id(ctx), w, space, left + right)
        end
        "#,
    );
    let map = InputMap::default();
    let mut state = InputState::default();
    state.keys.insert(KeyCode::KeyW);
    state.mouse.insert(xgc_sim::MouseButton::Left);
    fixture.runner.apply_input(&map, &state);
    fixture.runner.step().unwrap();
    assert_eq!(fixture.velocity(), [1.0, 0.0, 1.0]);

    state.keys.insert(KeyCode::Space);
    state.mouse.insert(xgc_sim::MouseButton::Right);
    fixture.runner.apply_input(&map, &state);
    fixture.runner.step().unwrap();
    assert_eq!(fixture.velocity(), [1.0, 1.0, 3.0]);

    fixture.runner.apply_input(&map, &state);
    fixture.runner.step().unwrap();
    assert_eq!(fixture.velocity(), [1.0, 0.0, 1.0]);

    state.keys.clear();
    state.mouse.clear();
    fixture.runner.apply_input(&map, &state);
    fixture.runner.step().unwrap();
    assert_eq!(fixture.velocity(), [0.0, 0.0, 0.0]);
}

#[cfg(feature = "editor-window")]
#[test]
fn window_pointer_delta_and_wheel_reach_entity_mouse_api() {
    use egui::{Context, Event, Modifiers, MouseWheelUnit, Pos2, RawInput, Rect, Vec2};
    use xgc_host::window::{fit_viewport, WindowInput};
    use xgc_sim::DEFAULT_UI_VIEWPORT;

    let mut fixture = InputScript::new(
        "window_mouse",
        r#"
        function update(ctx)
            local pos = mouse_pos(ctx)
            local delta = mouse_delta(ctx)
            local wheel = scroll(ctx)
            set_velocity(ctx, self_id(ctx), pos.x + pos.y, delta.x + delta.y, wheel.y)
        end
        "#,
    );
    let context = Context::default();
    let mut input = WindowInput::default();
    let area = Rect::from_min_size(Pos2::new(10.0, 20.0), Vec2::new(640.0, 420.0));
    let viewport = fit_viewport(area, DEFAULT_UI_VIEWPORT).unwrap();
    let sample = |input: &mut WindowInput, events| {
        let _ = context.run(
            RawInput {
                events,
                ..RawInput::default()
            },
            |ctx| input.sample(ctx, Some(viewport)),
        );
    };
    sample(
        &mut input,
        vec![Event::PointerMoved(viewport.min + Vec2::new(100.0, 50.0))],
    );
    fixture.runner.step_window(None, &mut input).unwrap();
    assert_eq!(fixture.velocity(), [300.0, 0.0, 0.0]);

    sample(
        &mut input,
        vec![
            Event::PointerMoved(viewport.min + Vec2::new(110.0, 55.0)),
            Event::MouseWheel {
                unit: MouseWheelUnit::Point,
                delta: Vec2::new(0.0, 2.0),
                modifiers: Modifiers::NONE,
            },
        ],
    );
    fixture.runner.step_window(None, &mut input).unwrap();
    assert_eq!(fixture.velocity(), [330.0, 30.0, 2.0]);

    fixture.runner.step_window(None, &mut input).unwrap();
    assert_eq!(fixture.velocity(), [330.0, 0.0, 0.0]);
}
