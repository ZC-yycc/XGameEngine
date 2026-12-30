//! 暂停菜单是临时工程中的普通控件和 Lua，编辑器只提供创作与运行入口。
use super::super::{
    egui,
    game::pixels,
    gpu::{frames_at, press},
    key,
    unsaved::click,
    EditorApp, EditorState, EntityId, HierarchyUi,
};
use crate::app::first_frame_tests::static_project;
use std::{
    cell::Cell,
    fs,
    path::Path,
    time::{Duration, Instant},
};
use xgc_world::{UiElement, UiInteraction};

pub(super) fn author(root: &Path) -> [EntityId; 4] {
    // 低电平测试信号。音频与脚本均只写到验收临时工程。
    let audio = root.join("Resources");
    fs::create_dir_all(&audio).unwrap();
    xgc_sim::write_wav_mono(&audio.join("Ambient.wav"), 48_000, &[0.01; 6400]).unwrap();
    xgc_sim::write_wav_mono(
        &audio.join("Click.wav"),
        48_000,
        &[0.02, -0.02, 0.01, -0.01],
    )
    .unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(root).unwrap(), 1280);
    let ids = ["UI Panel", "UI Text", "UI Button", "UI Button"].map(|kind| {
        click(&mut ui, "New");
        click(&mut ui, kind);
        ui.app.state.selected().unwrap()
    });
    let [panel, title, resume, options] = ids;
    click(&mut ui, "Test Input");
    click(&mut ui, "Add Script Component");
    click(&mut ui, "Search properties");
    ui.frame(vec![egui::Event::Text("script.lua".into())]);
    click(&mut ui, "Add Script");
    click(&mut ui, "New Lua Script");
    click(&mut ui, "File name");
    ui.frame(vec![egui::Event::Paste("Menu".into())]);
    click(&mut ui, "Lua source");
    let code = format!(
        r#"
local panel, title, resume, options = {panel}, {title}, {resume}, {options}
local hints = true
function start(ctx)
    set_pause_mix(ctx,0.25,1/60)
    play_sound_bus(ctx,"Resources/Ambient.wav","bgm",1,1)
    ui_set_visible(ctx, panel, false)
    ui_set_text(ctx, title, 'Paused')
    ui_set_text(ctx, resume, 'Continue')
    ui_set_text(ctx, options, 'Hints On')
end
function update(ctx)
    if key_pressed(ctx, 'P') then
        ui_set_visible(ctx, panel, true)
        ui_set_focus(ctx, resume)
        set_game_paused(ctx, true)
    end
end
function paused_update(ctx)
    if ui_clicked(ctx, options) then
        play_ui_sound(ctx,"Resources/Click.wav",1,1)
        hints = not hints
        ui_set_text(ctx, options, hints and 'Hints On' or 'Hints Off')
    elseif ui_clicked(ctx, resume) or key_pressed(ctx, 'P') then
        play_ui_sound(ctx,"Resources/Click.wav",1,1)
        ui_clear_focus(ctx)
        ui_set_visible(ctx, panel, false)
        set_game_paused(ctx, false)
    end
end
"#
    );
    ui.frame(vec![egui::Event::Paste(code)]);
    click(&mut ui, "Create File");
    click(&mut ui, "Apply Script");
    click(&mut ui, "Save");
    assert!(!ui.app.state.is_dirty());
    ids
}

#[test]
fn hud_menu_author_from_project_and_reopen() {
    let project = static_project();
    let ids = author(&project.0);
    let state = EditorState::open(&project.0).unwrap();
    let world = state.world();
    assert_eq!(
        world
            .get::<xgc_world::Script>(world.key(ids[3]).unwrap())
            .unwrap()
            .paths,
        ["Scripts/Menu.lua"]
    );
    assert!(!state.is_dirty());
}

#[test]
#[ignore = "需要同版 XGC_PLAYER、GPU 和 XGC_WINDOWS_OUTPUT"]
fn hud_menu_game_pause_matches_standalone_at_three_widths() {
    let project = static_project();
    let [panel, _, resume, options] = author(&project.0);
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let scratch = crate::scratch::Scratch::new();
    let replay = scratch.0.join("player");
    let input = scratch.0.join("keys.txt");
    fs::write(&input,"frames 7\n2 P down\n2 P up\n3 Tab down\n3 Tab up\n4 Enter down\n4 Enter up\n5 Tab down\n5 Tab up\n6 Enter down\n6 Enter up\n").unwrap();
    let result = std::process::Command::new(std::env::var_os("XGC_PLAYER").unwrap())
        .arg(&project.0)
        .args(["7", "--replay"])
        .arg(input)
        .arg(&replay)
        .args(["--capture", "1,2,3,4,5,6,7"])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let trace = fs::read_to_string(replay.join("trace.txt")).unwrap();
    use egui::Key;
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let clock = Cell::new(Instant::now());
        let mut frame = frames_at(w, h, || clock.get());
        let mut app = EditorApp::new(EditorState::open(&project.0).unwrap(), Default::default());
        let original = app.state.world().world_data();
        for item in ["Window", "Audio Mixer", "Window", "Game", "Play"] {
            press(w, &mut frame, &mut app, item, None);
        }
        assert!(app.game.focused);
        for (i, k) in [
            None,
            Some(Key::P),
            Some(Key::Tab),
            Some(Key::Enter),
            Some(Key::Tab),
            Some(Key::Enter),
            None,
        ]
        .into_iter()
        .enumerate()
        {
            let n = i + 1;
            let mut events = vec![];
            if let Some(k) = k {
                events.push(key(k));
                let mut release = key(k);
                if let egui::Event::Key { pressed, .. } = &mut release {
                    *pressed = false;
                }
                events.push(release);
            }
            clock.set(clock.get() + Duration::from_secs_f32(1. / 60.));
            frame(&mut app, events, None);
            // 总线面板先于画布绘制，用相同时间戳重画，不得额外推进。
            let view = frame(
                &mut app,
                vec![],
                Some(&out.join(format!("step{n}-{w}.png"))),
            )
            .0;
            assert_eq!(app.state.play_log.step, n as u64);
            let runner = &app.state.play.as_ref().unwrap().runner;
            let m = runner.bus_monitor().expect("缺少本步监听");
            assert_eq!(m.paused, (3..=6).contains(&n));
            assert_eq!(m.ui_voices, usize::from(n == 4 || n == 6));
            assert_eq!(m.scene_gain[1], if m.paused { 0.25 } else { 1. });
            if n == 4 || n == 6 {
                super::super::text(&view, "UI voices    1");
                assert!(m.channels[0][0] > 0.019);
            }
            assert!(m.channels[1][799] > 0.);
            assert_eq!(m.output, runner.audio_samples());
            let pcm = runner
                .audio_samples()
                .iter()
                .fold(0xcbf2_9ce4_8422_2325_u64, |sum, sample| {
                    (sum ^ u64::from(sample.to_bits())).wrapping_mul(0x100_0000_01b3)
                });
            let hash = format!("{pcm:016x}");
            assert_eq!(
                Some(hash.as_str()),
                trace.lines().nth(n).unwrap().split('\t').nth(7)
            );
            eprintln!(
                "{w} step={n} pcm={hash} gain={:?} ui={}",
                m.scene_gain, m.ui_voices
            );
            let world = app.state.world();
            let element = |id| world.get::<UiElement>(world.key(id).unwrap()).unwrap();
            assert_eq!(element(panel).visible, (2..=5).contains(&n), "step {n}");
            assert_eq!(
                element(options).text,
                if n < 4 { "Hints On" } else { "Hints Off" }
            );
            for (id, expected) in [(resume, n == 2 || n == 5), (options, n == 3 || n == 4)] {
                assert_eq!(
                    world
                        .get::<UiInteraction>(world.key(id).unwrap())
                        .unwrap()
                        .focused,
                    expected,
                    "{w} step {n} #{id}"
                );
            }
            let hash = format!("{:016x}", world.state_hash());
            assert_eq!(
                Some(hash.as_str()),
                trace.lines().nth(n).unwrap().split('\t').nth(4)
            );
            let png = fs::read(replay.join(format!("frame-{n}.png"))).unwrap();
            let expected = eframe::icon_data::from_png_bytes(&png).unwrap().rgba;
            let actual = pixels(&app);
            assert_eq!(actual.len(), expected.len());
            let diff = actual
                .chunks_exact(4)
                .zip(expected.chunks_exact(4))
                .filter(|(a, b)| a != b)
                .count();
            eprintln!("{w} step={n} hash={hash} pixel_diff={diff}");
            assert_eq!(diff, 0);
        }
        press(w, &mut frame, &mut app, "Stop", None);
        assert_eq!(app.state.world().world_data(), original);
        assert!(!app.state.is_dirty());
    }
}
