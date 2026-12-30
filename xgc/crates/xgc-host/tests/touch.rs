//! 对照 egui 同时发送的原始触摸和模拟指针。缩放与裁切沿用 Game 视图的真坐标。
#![cfg(feature = "editor-window")]
use egui::{
    pos2, vec2, Context, Event, Modifiers, PointerButton, RawInput, Rect, TouchDeviceId, TouchId,
    TouchPhase,
};
use xgc_host::{asset_paths, window::WindowInput, ScriptedRunner};
use xgc_world::{Script, Transform, UiPointerEdge, Velocity, World};

#[test]
fn two_touches_reach_lua_without_duplicate_mouse_edges() {
    let root = std::env::temp_dir().join(format!("xgc-contacts-{}", std::process::id()));
    std::fs::create_dir(&root).unwrap();
    std::fs::write(
        root.join("contact.lua"),
        r#"
    function update(ctx)
        local ids=touch_ids(ctx)
        local a=touch(ctx,7)
        local b=touch(ctx,21)
        local score=0
        if a and a.x==240 and a.y==160 and a.force==0.5 and a.phase=='started' then score=1 end
        if b and b.phase=='started' and #ids==2 and ids[1]==7 and ids[2]==21 then score=score+2 end
        if a and a.phase=='stationary' then score=score+4 end
        if b and b.phase=='moved' then score=score+8 end
        if a and a.phase=='ended' then score=score+16 end
        if b and b.phase=='cancelled' and #ids==1 and ids[1]==21 then score=score+32 end
        set_velocity(ctx,self_id(ctx),touch_count(ctx),score,mouse_down(ctx,"left") and 1 or 0)
    end"#,
    )
    .unwrap();
    let mut world = World::new();
    let entity = world.spawn((
        Transform::default(),
        Velocity::default(),
        Script {
            paths: vec!["contact.lua".into()],
        },
    ));
    let (mut runner, _) = ScriptedRunner::with_assets(world, asset_paths(Some(&root), &[]));
    let context = Context::default();
    let mut input = WindowInput::default();
    let viewport = Rect::from_min_size(pos2(100., 50.), vec2(640., 360.));
    let clip = Rect::from_min_size(pos2(100., 50.), vec2(420., 300.));
    input.set_display([1280, 720], Some(clip));
    let _ = input.take_ui_input();
    let touch = |id, phase, x| Event::Touch {
        device_id: TouchDeviceId(3),
        id: TouchId(id),
        phase,
        pos: pos2(x, 130.),
        force: Some(0.5),
    };
    let pointer = |pressed| Event::PointerButton {
        pos: pos2(220., 130.),
        button: PointerButton::Primary,
        pressed,
        modifiers: Modifiers::NONE,
    };
    let mut step = |events, expected| {
        let _ = context.run(
            RawInput {
                events,
                ..Default::default()
            },
            |ctx| input.sample(ctx, Some(viewport)),
        );
        let edges = input.take_ui_input().pointer_edges;
        runner.step_window(None, &mut input).unwrap();
        assert_eq!(
            runner.world().get::<Velocity>(entity).unwrap().linear,
            expected
        );
        edges
    };
    use TouchPhase::*;
    let edges = step(
        vec![
            touch(7, Start, 220.),
            Event::PointerMoved(pos2(220., 130.)),
            pointer(true),
            touch(21, Start, 240.),
            touch(25, Start, 622.),
        ],
        [2., 3., 1.],
    );
    assert!(matches!(
        edges.as_slice(),
        [UiPointerEdge::Press(Some([240., 160.]))]
    ));
    assert!(step(vec![touch(21, Move, 330.)], [2., 12., 1.]).is_empty());
    let edges = step(
        vec![touch(7, End, 220.), pointer(false), Event::PointerGone],
        [1., 16., 0.],
    );
    assert!(matches!(
        edges.as_slice(),
        [UiPointerEdge::Release(Some([240., 160.]))]
    ));
    assert!(step(vec![touch(21, Move, 530.)], [0., 32., 0.]).is_empty());
    step(vec![], [0.; 3]);
    std::fs::remove_dir_all(root).unwrap();
}
