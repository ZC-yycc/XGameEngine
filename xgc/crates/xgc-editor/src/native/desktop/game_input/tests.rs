use super::*;
use crate::game_view::{GameView, Pan};
use xgc_sim::InputMap;
use xgc_world::{Script, Transform, UiPointerEdge, Velocity, World};

fn image() -> Placement {
    // 200×100 客户区，正方形游戏，左右各有 50 像素黑边。
    let area = [10., 20., 200., 100.];
    GameView::default()
        .place(area, area, [400, 400], 1., Pan::default())
        .unwrap()
}

fn key(code: Key, down: bool) -> ViewInput {
    ViewInput::Key(code, Mods::empty(), down, false)
}

fn press(point: [f32; 2]) -> ViewInput {
    ViewInput::Button(Button::Left, true, Some(point))
}

#[test]
fn clicked_image_controls_lua_once_per_edge_until_focus_leaves() {
    let root = crate::scratch::Scratch::new();
    std::fs::write(
        root.0.join("probe.lua"),
        r#"
        local presses, releases = 0, 0
        function update(ctx)
            if action_pressed(ctx, 'Chord') then presses=presses+1 end
            if action_released(ctx, 'Chord') then releases=releases+1 end
            set_velocity(ctx, self_id(ctx), presses, releases, scroll(ctx).y)
        end
    "#,
    )
    .unwrap();
    let mut world = World::new();
    let entity = world.spawn((
        Transform::default(),
        Velocity::default(),
        Script {
            paths: vec!["probe.lua".into()],
        },
    ));
    let (mut runner, _) =
        xgc_host::ScriptedRunner::with_assets(world, xgc_host::asset_paths(Some(&root.0), &[]));
    let map = InputMap::parse_ron(r#"InputMap(actions: {"Chord":[Combo((key:KeyW,shift:true))]})"#)
        .unwrap();
    let mut tree = Tree::new();
    let mut input = GameInput::default();
    let image = image();
    let mut step = |input: &mut GameInput| {
        runner.step_window(Some(&map), &mut input.device).unwrap();
        runner.world().get::<Velocity>(entity).unwrap().linear
    };
    let mut route =
        |input: &mut GameInput, event| input.route(MAIN, &mut tree, Some(&image), event);
    assert_eq!(route(&mut input, press([15., 30.])), Route::Pass);
    assert_eq!(route(&mut input, key(Key::KeyW, true)), Route::Pass);
    assert_eq!(step(&mut input), [0.; 3]);
    let at = Some([100., 90.]);
    for event in [
        press([100., 90.]),
        ViewInput::Button(Button::Left, false, at),
        key(Key::ShiftLeft, true),
        key(Key::KeyW, true),
        ViewInput::Key(Key::KeyW, Mods::SHIFT, true, true),
        ViewInput::Wheel(MouseScrollDelta::LineDelta(0., 1.5), at),
    ] {
        assert_eq!(route(&mut input, event), Route::Consumed);
    }
    assert_eq!(step(&mut input), [1., 0., 12.]);
    assert_eq!(step(&mut input), [1., 0., 0.]);
    assert_eq!(route(&mut input, key(Key::KeyW, false)), Route::Consumed);
    assert_eq!(step(&mut input), [1., 1., 0.]);
    // 同一固定步内完成的短按也只送一次。
    route(&mut input, key(Key::KeyW, true));
    route(&mut input, key(Key::KeyW, false));
    assert_eq!(step(&mut input), [2., 2., 0.]);
    route(&mut input, key(Key::KeyW, true));
    assert_eq!(route(&mut input, press([0., 0.])), Route::Pass);
    assert_eq!(input.owner, None);
    assert!(input.device.gameplay().keys.is_empty());
    assert_eq!(step(&mut input)[0], 2.);
}

#[test]
fn primary_touch_hits_visible_pixels_and_cancel_never_clicks() {
    use TouchPhase::*;
    let mut tree = Tree::new();
    let mut input = GameInput::default();
    let image = image();
    let mut touch = |input: &mut GameInput, id, phase, p| {
        input.route(
            MAIN,
            &mut tree,
            Some(&image),
            ViewInput::Touch(id, phase, p),
        )
    };
    assert_eq!(touch(&mut input, 3, Started, [59., 20.]), Route::Pass);
    assert_eq!(touch(&mut input, 4, Started, [60., 20.]), Route::Consumed);
    touch(&mut input, 5, Started, [70., 40.]);
    touch(&mut input, 5, Ended, [80., 50.]);
    touch(&mut input, 4, Moved, [110., 70.]);
    let hud = input.device.take_ui_input();
    assert_eq!(hud.position, Some([200., 200.]));
    assert!(hud.primary_down);
    assert_eq!(
        hud.pointer_edges.last(),
        Some(&UiPointerEdge::Press(Some([0., 0.])))
    );
    touch(&mut input, 4, Cancelled, [110., 70.]);
    let hud = input.device.take_ui_input();
    assert_eq!(hud.pointer_edges, vec![UiPointerEdge::Release(None)]);
    assert!(!hud.primary_down);
    touch(&mut input, 6, Started, [110., 70.]);
    touch(&mut input, 6, Ended, [120., 80.]);
    assert_eq!(
        input.device.take_ui_input().pointer_edges,
        vec![
            UiPointerEdge::Press(Some([200., 200.])),
            UiPointerEdge::Release(Some([240., 240.]))
        ]
    );
}

#[test]
fn only_game_owner_accepts_keys_and_interruption_drops_held_input() {
    let mut workspace = Workspace::new(|_, _| ());
    let floating = workspace
        .detach(
            workspace.primary(Kind::Game),
            crate::workspace::Placement {
                display: "A".into(),
                offset: [0.; 2],
                size: [720., 420.],
            },
        )
        .unwrap();
    let mut a = Tree::new();
    let mut b = Tree::new();
    let mut game = GameInput::default();
    let image = image();
    assert!(game.focus(floating, &mut b));
    assert_eq!(
        game.route(MAIN, &mut a, None, key(Key::KeyW, true)),
        Route::Pass
    );
    assert!(game.device.gameplay().keys.is_empty());
    game.route(floating, &mut b, Some(&image), key(Key::KeyW, true));
    game.route(floating, &mut b, Some(&image), press([100., 90.]));
    assert_eq!(game.device.gameplay().keys.len(), 1);
    b.window_focus(false);
    game.reconcile(floating, &mut b, true);
    assert_eq!(game.owner, None);
    assert!(game.device.gameplay().keys.is_empty());
    assert!(game.device.gameplay().mouse.is_empty());
    assert_eq!(
        game.device.take_ui_input().pointer_edges,
        vec![UiPointerEdge::Release(None)]
    );
    b.window_focus(true);
    assert!(!game.focus(floating, &mut b));
    assert!(game.focus(MAIN, &mut a));
    game.route(MAIN, &mut a, Some(&image), key(Key::Space, true));
    game.reconcile(MAIN, &mut a, false);
    assert!(!a.keyboard().game);
    assert!(!game.device.take_ui_input().confirm);
}

#[test]
fn pause_and_step_discard_held_buttons_and_shortcuts() {
    let mut tree = Tree::new();
    let mut state = EditorState::demo();
    let mut playback = Playback::default();
    playback
        .command(&mut state, Control::PlayStop, [400, 400])
        .unwrap();
    let input = &mut playback.input;
    let image = image();
    assert!(input.focus(MAIN, &mut tree));
    let mut route = |event| input.route(MAIN, &mut tree, Some(&image), event);
    route(key(Key::KeyW, true));
    route(key(Key::ShiftLeft, true));
    assert_eq!(route(key(Key::Escape, true)), Route::Consumed);
    assert_eq!(route(key(Key::Escape, false)), Route::Pass);
    route(press([100., 90.]));
    route(key(Key::ControlLeft, true));
    route(key(Key::ShiftLeft, true));
    assert_eq!(
        route(key(Key::KeyP, true)),
        Route::Control(Control::PauseResume)
    );
    assert!(!input.device.gameplay().keys.contains(&KeyCode::KeyP));
    for action in [Control::PauseResume, Control::Step, Control::PauseResume] {
        playback.command(&mut state, action, [400, 400]).unwrap();
        playback.input.reconcile(MAIN, &mut tree, true);
        assert_eq!(playback.input.owner, None);
        assert!(playback.input.device.gameplay().keys.is_empty());
        assert!(!playback.input.device.take_ui_input().primary_down);
        assert!(!tree.keyboard().game);
    }
    assert_eq!(state.play_log.step, 1);
}
