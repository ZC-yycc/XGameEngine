//! 直接使用发布场景的 HUD 组件和原脚本，不执行无关插件。
use std::path::Path;
use xgc_host::{asset_paths, binding_labels, window::WindowInput, Language, ScriptedRunner};
use xgc_render::FontAtlas;
use xgc_sim::InputMap;
use xgc_world::{Name, UiElement, World};

fn sample() -> (ScriptedRunner, InputMap) {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let mut data = xgc_store::load_world(&root.join("scenes/showcase.json")).unwrap();
    data.entities
        .retain(|row| (26..=32).contains(&row.id.raw()));
    let mut world = World::new();
    world.restore_world_data(&data).unwrap();
    assert_eq!(world.count::<UiElement>(), 7);
    let map = InputMap::load(&root.join("input.ron")).unwrap();
    let (mut runner, _) = ScriptedRunner::with_assets(world, asset_paths(Some(&root), &[]));
    runner.load_game_text(Some(&map)).unwrap();
    (runner, map)
}

fn element<'a>(world: &'a World, name: &str) -> &'a UiElement {
    let key = world
        .entity_keys()
        .find(|(_, k)| world.get::<Name>(*k).is_some_and(|n| n.value == name))
        .unwrap()
        .1;
    world.get(key).unwrap()
}

#[test]
fn showcase_tab_and_click_reach_the_same_button() {
    use xgc_sim::{KeyCode as Key, MouseButton};
    use xgc_world::UiInteraction;
    let (mut runner, map) = sample();
    let mut input = WindowInput::default();
    for _ in 0..2 {
        input.key(Key::Tab, true);
        input.key(Key::Tab, false);
        runner.step_window(Some(&map), &mut input).unwrap();
        let w = runner.world();
        let focused: Vec<_> = w
            .entity_keys()
            .filter(|(_, k)| w.get::<UiInteraction>(*k).is_some_and(|s| s.focused))
            .map(|(id, _)| id.raw())
            .collect();
        assert_eq!(focused, [31], "装饰元素不应抢走按钮焦点");
    }
    for (p, n) in [([120., 158.], 1), ([201., 158.], 1)] {
        input.move_to(Some(p));
        input.button(MouseButton::Left, true);
        input.button(MouseButton::Left, false);
        runner.step_window(Some(&map), &mut input).unwrap();
        assert_eq!(
            element(runner.world(), "HUD.ClickCount").text,
            format!("loc://hud.count?n={n}")
        );
    }
    for (key, n) in [(Key::Enter, 2), (Key::Space, 3)] {
        input.key(key, true);
        input.key(key, false);
        runner.step_window(Some(&map), &mut input).unwrap();
        assert_eq!(
            element(runner.world(), "HUD.ClickCount").text,
            format!("loc://hud.count?n={n}")
        );
    }
}

#[test]
fn localized_hud_keeps_count_and_updates_binding_in_each_language() {
    let (mut runner, mut map) = sample();
    let mut input = WindowInput::default();
    input.key(xgc_sim::KeyCode::KeyE, true);
    runner.step_window(Some(&map), &mut input).unwrap();
    let world = runner.world();
    let button = &element(world, "HUD.Button").text;
    let count = &element(world, "HUD.ClickCount").text;
    let hint = &element(world, "HUD.Hint").text;
    assert_eq!(button, "loc://hud.pressed?n=1");
    assert_eq!(count, "loc://hud.count?n=1");
    let before = (world.state_hash(), world.revision());
    let catalog = &runner.game_text().catalog;
    map.actions.insert(
        "Interact".into(),
        vec![xgc_sim::Binding::Key(xgc_sim::KeyCode::KeyJ)],
    );
    let keys = binding_labels(&map);
    let mut translations = std::collections::BTreeSet::new();
    for lang in Language::ALL {
        let display = |raw: &str| catalog.resolve(raw, lang, &keys).unwrap();
        assert!(display(button).ends_with("(1)"));
        assert!(display(hint).contains('J'));
        let counter = display(count);
        assert!(counter.ends_with('1'));
        assert!(translations.insert(counter));
    }
    assert_eq!((world.state_hash(), world.revision()), before);
}

#[test]
fn localized_hud_fits_long_key_and_four_digits_on_a_bright_scene() {
    let (runner, _) = sample();
    let world = runner.world();
    let panel = element(world, "HUD").background;
    let brightness = |[r, g, b, _]: [f32; 4]| 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let on_white = brightness(panel) * panel[3] + (1. - panel[3]);
    let keys = std::collections::BTreeMap::from([("Interact".to_owned(), "ArrowRight".to_owned())]);
    let mut font = FontAtlas::load().expect("应能加载随包字库");
    for name in ["HUD.Title", "HUD.Hint", "HUD.Button", "HUD.ClickCount"] {
        let e = element(world, name);
        let background = if e.kind == "button" {
            brightness(e.background)
        } else {
            on_white
        };
        let contrast = (brightness(e.text_color) + 0.05) / (background + 0.05);
        assert!(
            contrast >= 4.5,
            "{name} 在白色背景前的对比度仅 {contrast:.2}"
        );
        let inset = 2. * (e.padding + e.border_width);
        let size = std::array::from_fn(|i| e.offset_max[i] - e.offset_min[i] - inset);
        let raw = match name {
            "HUD.Button" => "loc://hud.pressed?n=9999",
            "HUD.ClickCount" => "loc://hud.count?n=9999",
            _ => &e.text,
        };
        for lang in Language::ALL {
            let text = runner
                .game_text()
                .catalog
                .resolve(raw, lang, &keys)
                .unwrap();
            let glyphs = font.layout(
                &text,
                e.text_size,
                [0.; 2],
                size,
                e.wrap.then_some(size[0]),
                &e.text_align,
                &e.text_valign,
                e.bold,
            );
            assert!(!glyphs.is_empty());
            for glyph in glyphs {
                assert!(
                    glyph.x >= -1.
                        && glyph.y >= -1.
                        && glyph.x + glyph.width <= size[0] + 1.
                        && glyph.y + glyph.height <= size[1] + 1.,
                    "{name} {lang:?} 越界 {text} {size:?} {glyph:?}"
                );
            }
        }
    }
}
#[test]
fn touch_tap_fires_once_and_cancel_never_clicks() {
    use xgc_host::window::TouchPhase::*;
    let (mut runner, map) = sample();
    let mut input = WindowInput::default();
    let point = Some([120., 158.]);
    for (id, phase, pos, n) in [
        (7, Start, point, 0),
        (7, Cancel, point, 0),
        (8, Start, point, 0),
        (9, Start, point, 0),
        (8, End, point, 1),
        (9, End, point, 1),
        (10, Start, point, 1),
        (10, End, None, 1),
    ] {
        input.touch(id, phase, pos, 0.5);
        runner.step_window(Some(&map), &mut input).unwrap();
        assert_eq!(
            element(runner.world(), "HUD.ClickCount").text,
            format!("loc://hud.count?n={n}")
        );
    }
    input.touch(20, Start, point, 1.);
    input.touch(20, End, point, 0.);
    runner.step_window(Some(&map), &mut input).unwrap();
    assert_eq!(
        element(runner.world(), "HUD.ClickCount").text,
        "loc://hud.count?n=2"
    );
}
#[test]
fn touch_during_a_mouse_drag_cancels_the_drag_instead_of_sticking() {
    use xgc_host::window::TouchPhase::*;
    let (mut runner, map) = sample();
    let mut input = WindowInput::default();
    let point = Some([120., 158.]);
    input.move_to(point);
    input.button(xgc_sim::MouseButton::Left, true);
    runner.step_window(Some(&map), &mut input).unwrap();
    input.touch(7, Start, point, 0.);
    input.touch(7, Cancel, point, 0.);
    runner.step_window(Some(&map), &mut input).unwrap();
    assert!(input.gameplay().mouse.is_empty(), "触摸取消后仍按住鼠标");
    assert_eq!(
        element(runner.world(), "HUD.ClickCount").text,
        "loc://hud.count?n=0"
    );
    for reset in [true, false] {
        input.touch(7, Start, point, 0.);
        runner.step_window(Some(&map), &mut input).unwrap();
        if reset {
            input.resize([640, 480]);
        } else {
            input.lose_focus();
        }
        input.touch(7, End, point, 0.);
        runner.step_window(Some(&map), &mut input).unwrap();
        assert!(input.gameplay().mouse.is_empty());
        assert_eq!(
            element(runner.world(), "HUD.ClickCount").text,
            "loc://hud.count?n=0"
        );
    }
}
