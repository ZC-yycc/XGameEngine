//! 同一按钮在各译文和画幅下用编辑器试按，另起播放器以相同像素坐标验证。
use super::super::{
    egui,
    gpu::{frames_at, pointer, press},
    EditorApp, EditorState,
};
use super::{pixels, text, visible_text, UiElement};
use crate::app::first_frame_tests::static_project;
use std::{fs, path::PathBuf};
use xgc_host::{window::fit_viewport, Language};
use xgc_reflect::{Component, Value};

#[test]
#[ignore = "需要 GPU、同版 XGC_PLAYER 和 XGC_WINDOWS_OUTPUT"]
fn hud_replay_languages_and_pointer_match_player() {
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let project = static_project();
    let [_, title, hints, id] = super::menu::author(&project.0);
    let root = &project.0;
    fs::write(root.join("locales.ron"),r#"{
        "test.title": {"zh-CN":"已暂停","zh-TW":"已暫停","en":"Paused","ja":"一時停止","ko":"일시 정지","ru":"Пауза"},
        "test.hints": {"zh-CN":"显示提示","zh-TW":"顯示提示","en":"Show hints","ja":"ヒントを表示","ko":"힌트 표시","ru":"Подсказки"},
        "test.button": {"zh-CN":"继续游戏","zh-TW":"繼續遊戲","en":"Continue","ja":"ゲームを続ける","ko":"게임 계속","ru":"Продолжить"}
    }"#).unwrap();
    fs::write(
        root.join("Scripts/Menu.lua"),
        format!(
            r#"
function start(ctx)
    set_game_paused(ctx,true)
end
function paused_update(ctx)
    if ui_clicked(ctx,{hints}) then
        ui_set_text(ctx,{hints},"Hints "..current_language(ctx))
    elseif ui_clicked(ctx,self_id(ctx)) then
        ui_set_text(ctx,self_id(ctx),"Activated "..current_language(ctx))
        set_game_paused(ctx,false)
    end
end
"#
        ),
    )
    .unwrap();
    let mut state = EditorState::open(root).unwrap();
    for (entity, label) in [(title, "title"), (hints, "hints"), (id, "button")] {
        state
            .edit_field(
                entity,
                UiElement::ID.0,
                "text",
                Value::String(format!("loc://test.{label}")),
            )
            .unwrap();
    }
    state.save().unwrap();
    let before = state.world().world_data();
    let sizes = [[1280, 720], [720, 1280]];
    let center = |size: [u32; 2], button| {
        let mut tree = xgc_world::UiLayoutTree::default();
        tree.resolve(state.world(), size.map(|n| n as f32));
        let [x, y, w, h] = tree.get(button).unwrap().rect;
        [(x + 0.5 * w) as u32, (y + 0.5 * h) as u32]
    };
    let tmp = crate::scratch::Scratch::new();
    let mut expected = std::collections::HashMap::new();
    // 完成全部子进程后再创建画布 GPU，避免同机并行初始化两个设备。
    for size @ [width, height] in sizes {
        let [x, y] = center(size, id);
        let [hx, hy] = center(size, hints);
        let mut distinct = std::collections::HashSet::new();
        for language in Language::ALL {
            let code = language.code();
            let name = format!("{width}-{code}");
            let path = tmp.0.join(&name);
            let keys = tmp.0.join("input.txt");
            fs::write(&keys,format!("frames 5\nviewport {width} {height}\nlanguage {code}\n2 pointer down {x} {y}\n3 pointer up 1 1\n4 pointer down {hx} {hy}\n4 pointer up {hx} {hy}\n5 pointer down {x} {y}\n5 pointer up {x} {y}\n")).unwrap();
            let result = std::process::Command::new(std::env::var_os("XGC_PLAYER").unwrap())
                .arg(root)
                .args(["5", "--replay"])
                .arg(keys)
                .arg(&path)
                .args(["--capture", "1,3,4,5"])
                .output()
                .unwrap();
            assert!(
                result.status.success(),
                "{name} {}",
                String::from_utf8_lossy(&result.stderr)
            );
            assert!(fs::read_to_string(path.join("frame-3.hud.txt"))
                .unwrap()
                .contains("loc://test.button"));
            assert!(fs::read_to_string(path.join("frame-4.hud.txt"))
                .unwrap()
                .contains(&format!("Hints {code}")));
            assert!(fs::read_to_string(path.join("frame-5.hud.txt"))
                .unwrap()
                .contains(&format!("Activated {code}")));
            let image = fs::read(path.join("frame-1.png")).unwrap();
            let frame = eframe::icon_data::from_png_bytes(&image).unwrap();
            assert_eq!([frame.width, frame.height], size);
            distinct.insert(xgc_asset::content_digest(&frame.rgba));
            fs::write(out.join(format!("player-{name}.png")), image).unwrap();
            expected.insert((width, code), frame.rgba);
        }
        assert_eq!(distinct.len(), Language::ALL.len());
    }

    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut frame = frames_at(w, h, std::time::Instant::now);
        let mut editor = EditorState::open(root).unwrap();
        editor.select(Some(id));
        let mut app = EditorApp::new(editor, Default::default());
        app.content_open = Some(false);
        press(w, &mut frame, &mut app, "HUD Canvas", None);
        let mut language = Language::English;
        for size @ [width, _] in sizes {
            if width == 720 {
                press(w, &mut frame, &mut app, "1280 × 720", None);
                press(w, &mut frame, &mut app, "720 × 1280", None);
            }
            let [x, y] = center(size, id);
            for lang in Language::ALL {
                let code = lang.code();
                press(
                    w,
                    &mut frame,
                    &mut app,
                    &format!("Game text  {}", language.code()),
                    None,
                );
                press(w, &mut frame, &mut app, code, None);
                language = lang;
                let name = format!("{width}-{code}-{w}");
                let (screen, area) = frame(
                    &mut app,
                    vec![],
                    Some(&out.join(format!("canvas-{name}.png"))),
                );
                text(&screen, &format!("Game text  {code}"));
                for label in [
                    "Overflow",
                    "Missing glyph",
                    "Outside canvas",
                    "Clipped by parent",
                ] {
                    assert!(visible_text(&screen, label).is_none(), "{name} {label}");
                }
                let rgba = pixels(&app);
                let reference = &expected[&(width, code)];
                assert_eq!(rgba.len(), reference.len());
                let diff = rgba
                    .chunks_exact(4)
                    .zip(reference.chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count();
                assert_eq!(diff, 0, "{name}");
                press(w, &mut frame, &mut app, "Test Input", None);
                let image = fit_viewport(area, size).unwrap();
                let p = image.min + egui::vec2(x as f32, y as f32) * image.width() / width as f32;
                frame(
                    &mut app,
                    vec![egui::Event::PointerMoved(p), pointer(p, true)],
                    None,
                );
                frame(&mut app, vec![pointer(p, false)], None);
                let (screen, _) = frame(
                    &mut app,
                    vec![],
                    Some(&out.join(format!("clicked-{name}.png"))),
                );
                text(&screen, &format!("Clicked #{id}"));
                eprintln!("{name} pixel_diff={diff} clicked={id}");
                press(w, &mut frame, &mut app, "Edit Layout", None);
            }
        }
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.is_playing());
    }
}
