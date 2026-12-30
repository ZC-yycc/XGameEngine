//! 资源预览和字段命令须独立于 Play。只有显式的设备测试会打开输出流。
use super::{
    egui, materials::drag, text, unsaved::click, visible_text, EditorState, EntityId, HierarchyUi,
};
use crate::{app::first_frame_tests::static_project, scratch::Scratch};
use std::{fs, path::Path};
use xgc_reflect::{Component, Value};
use xgc_world::{AudioSource, Script};

mod mixer;
mod range;

#[test]
fn bus_monitor_from_inspector_tracks_route_and_has_no_edit_samples() {
    let (_tmp, mut ui) = workspace(BEEP);
    click(&mut ui, "Open Mixer");
    let out = ui.frame(vec![]);
    text(&out, "Audio Mixer");
    text(&out, "#16 Spinner    SFX");
    text(&out, "No samples");
    click(&mut ui, "Close");
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
}

#[test]
fn bus_monitor_window_reopens_and_docks_without_play() {
    let (_tmp, mut ui) = workspace(BEEP);
    for name in [
        "Window",
        "Audio Mixer",
        "Dock Right",
        "Close",
        "Window",
        "Audio Mixer",
    ] {
        click(&mut ui, name);
    }
    text(&ui.frame(vec![]), "No samples");
    assert!(!ui.app.state.is_playing());
}

const ID: EntityId = EntityId::from_raw(16);
const BEEP: &str = "guid://9b1f53440712e1c691708b1f952e9208";
const OLD: &str = "Resources/Beep.wav";
const NEW: &str = "Resources/Click.wav";

fn source(state: &EditorState) -> &AudioSource {
    let w = state.world();
    w.get(w.key(ID).unwrap()).unwrap()
}

fn pulse(path: &Path) {
    let mut samples = vec![0.; 8000];
    for (i, sample) in samples.iter_mut().take(500).enumerate() {
        *sample = (if i % 2 == 0 { 0.01 } else { -0.01 }) * (1. - i as f32 / 500.);
    }
    xgc_sim::write_wav_mono(path, 8000, &samples).unwrap();
}

pub(super) fn workspace(reference: &str) -> (Scratch, HierarchyUi<'static>) {
    let tmp = static_project();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let mut data = xgc_store::load_world(&src.join("scenes/showcase.json")).unwrap();
    data.entities.retain(|e| e.id == ID);
    let field = |id| {
        data.entities[0]
            .components
            .iter()
            .position(|c| c.component == id)
            .unwrap()
    };
    let (script, audio) = (field(Script::ID), field(AudioSource::ID));
    data.entities[0].components[script].fields[0].1 =
        Value::List(vec![Value::String("Scripts/fx.lua".into())]);
    data.entities[0].components[audio].fields[0].1 = Value::String(reference.into());
    xgc_store::save_world(&tmp.0.join("showcase.json"), &data).unwrap();
    for dir in ["Resources", "Scripts", "Library"] {
        fs::create_dir_all(tmp.0.join(dir)).unwrap();
    }
    // Spinner 同时引用蓝色材质，作为候选场景必须具备完整依赖。
    for file in ["BlueGloss.mat", "BlueGloss.mat.meta"] {
        fs::copy(
            src.join("Resources/Materials").join(file),
            tmp.0.join("Resources").join(file),
        )
        .unwrap();
    }
    for file in ["Beep.wav", "Beep.wav.meta"] {
        fs::copy(
            src.join("Resources/Audio").join(file),
            tmp.0.join("Resources").join(file),
        )
        .unwrap();
    }
    pulse(&tmp.0.join(NEW));
    fs::write(tmp.0.join("Resources/Bad.wav"), "bad").unwrap();
    fs::write(tmp.0.join("Resources/Unsupported.ogg"), "bad").unwrap();
    fs::write(
        tmp.0.join("Scripts/fx.lua"),
        "-- 'Click.wav'\nlocal fx = [[Beep.wav]]\nlocal also = 'Resources/Beep.wav'",
    )
    .unwrap();
    fs::write(tmp.0.join("Scripts/unused.lua"), "local fx = 'Click.wav'").unwrap();
    let manifest = tmp.0.join("project.xgc");
    let mut project = xgc_store::load_project(&manifest).unwrap();
    project.search_paths = vec!["Library".into(), "Resources".into()];
    xgc_store::save_project(&manifest, &project).unwrap();
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(ID));
    let mut ui = HierarchyUi::with_state(state, 1280);
    ui.app.field_query = "audio.source".into();
    (tmp, ui)
}

#[test]
fn replace_clip_preserves_source_parameters_history_and_script_dependencies() {
    let (tmp, mut ui) = workspace(BEEP);
    let old = source(&ui.app.state).clone();
    let scene = tmp.0.join("showcase.json");
    let before = fs::read(&scene).unwrap();
    click(&mut ui, "Beep.wav");
    let out = ui.frame(vec![]);
    text(&out, "#16 Spinner    audio.source.clip");
    text(&out, "Play Original");
    text(&out, "Audio source 1");
    text(&out, "Lua    Scripts/fx.lua");
    assert!(visible_text(&out, "Resources/Unsupported.ogg").is_none());
    click(&mut ui, "Search Audio paths");
    ui.frame(vec![egui::Event::Text("cLiCk".into())]);
    assert!(visible_text(&ui.frame(vec![]), "Resources/Bad.wav").is_none());
    click(&mut ui, NEW);
    let out = ui.frame(vec![]);
    text(&out, "1.000 s    8000 Hz    Channels 1");
    assert!(visible_text(&out, "Lua    Scripts/fx.lua").is_none());
    assert!(visible_text(&out, "Lua    Scripts/unused.lua").is_none());
    click(&mut ui, "Apply Audio");
    let next = AudioSource {
        clip: NEW.into(),
        ..old.clone()
    };
    assert_eq!(source(&ui.app.state), &next);
    assert_eq!(ui.app.original_color, None);
    ui.app.state.undo().unwrap();
    assert_eq!(source(&ui.app.state), &old);
    assert!(!ui.app.state.is_dirty() && !ui.app.state.can_undo());
    ui.app.state.redo().unwrap();
    assert_eq!(fs::read(&scene).unwrap(), before);
    click(&mut ui, "Save");
    assert_eq!(source(&EditorState::open(&tmp.0).unwrap()), &next);
    assert!(!tmp.0.join("Resources/Click.wav.meta").exists());
    click(&mut ui, "Click.wav");
    click(&mut ui, OLD);
    let out = ui.frame(vec![]);
    text(&out, "Audio source 0");
    text(&out, "Lua    Scripts/fx.lua");
}

#[test]
fn missing_clip_can_be_located_repaired_and_cleared() {
    let (_tmp, mut ui) = workspace("lost.wav");
    ui.app.state.select(None);
    click(&mut ui, "Content Browser");
    click(&mut ui, "Audio");
    text(&ui.frame(vec![]), "Broken audio source 1");
    click(&mut ui, "showcase.json    #16 Spinner");
    assert_eq!(ui.app.state.selected(), Some(ID));
    assert_eq!(ui.app.field_query, "audio.source");
    click(&mut ui, "Broken reference");
    click(&mut ui, OLD);
    click(&mut ui, "Apply Audio");
    assert_eq!(source(&ui.app.state).clip, BEEP);
    click(&mut ui, "Beep.wav");
    click(&mut ui, "Clear Reference");
    assert!(source(&ui.app.state).clip.is_empty());
    ui.app.state.undo().unwrap();
    assert_eq!(source(&ui.app.state).clip, BEEP);
    ui.app.state.undo().unwrap();
    assert_eq!(source(&ui.app.state).clip, "lost.wav");
}

#[test]
fn drag_rejects_wrong_types_and_invalid_wav() {
    let (_tmp, mut ui) = workspace("lost.wav");
    for bad in ["fx.lua", "Unsupported.ogg", "Bad.wav"] {
        ui.app.status = None;
        drag(&mut ui, bad, "Broken reference");
        assert!(!ui.app.state.can_undo());
        assert!(ui.app.status.is_some(), "{bad} 未收到拖放");
    }
    ui.app.status = None;
    drag(&mut ui, "Click.wav", "Broken reference");
    assert_eq!(source(&ui.app.state).clip, NEW, "{:?}", ui.app.status);
    assert_eq!(ui.app.original_color, None);
    ui.app.state.undo().unwrap();
    assert_eq!(source(&ui.app.state).clip, "lost.wav");
}

#[test]
fn reject_changed_samples_or_metadata_and_keep_search_path_precedence() {
    let (tmp, mut ui) = workspace("Beep.wav");
    click(&mut ui, "Beep.wav");
    click(&mut ui, "Apply Audio");
    assert_eq!(source(&ui.app.state).clip, "Beep.wav");
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Beep.wav");
    click(&mut ui, NEW);
    xgc_sim::write_wav_mono(&tmp.0.join(NEW), 8000, &[0.; 8000]).unwrap();
    click(&mut ui, "Apply Audio");
    assert!(!ui.app.state.can_undo() && ui.app.windows.picker.is_some());
    click(&mut ui, "Cancel");
    pulse(&tmp.0.join("Library/Beep.wav"));
    click(&mut ui, "Beep.wav");
    click(&mut ui, "Refresh");
    text(&ui.frame(vec![]), "Audio source 0");
    click(&mut ui, "Cancel");
    click(&mut ui, "Beep.wav");
    let out = ui.frame(vec![]);
    text(&out, "Library/Beep.wav");
    text(&out, "Audio source 1");
    click(&mut ui, OLD);
    fs::remove_file(tmp.0.join("Resources/Beep.wav.meta")).unwrap();
    click(&mut ui, "Apply Audio");
    assert!(!ui.app.state.is_dirty() && ui.app.windows.picker.is_some());
}

#[test]
fn audio_report_separates_draft_other_scene_prefab_and_missing_lua_paths() {
    let (tmp, mut ui) = workspace(BEEP);
    let mut data = xgc_store::load_world(&tmp.0.join("showcase.json")).unwrap();
    data.entities[0].id = EntityId::from_raw(23);
    xgc_store::save_world(&tmp.0.join("empty.json"), &data).unwrap();
    xgc_store::save_prefab(
        &tmp.0.join("Resources/fx.prefab.json"),
        &xgc_store::PrefabDefinition::Flat { world: data },
    )
    .unwrap();
    fs::write(tmp.0.join("Scripts/fx.lua"), "local fx = 'gone.wav'").unwrap();
    click(&mut ui, "Beep.wav");
    click(&mut ui, NEW);
    click(&mut ui, "Apply Audio");
    click(&mut ui, "Click.wav");
    click(&mut ui, OLD);
    let out = ui.frame(vec![]);
    text(&out, "Audio source 2");
    text(&out, "empty.json    #23 Spinner");
    text(&out, "Resources/fx.prefab.json    #23 Spinner");
    click(&mut ui, "Find Broken");
    let out = ui.frame(vec![]);
    text(&out, "Broken audio source 0");
    text(&out, "Lua    Scripts/fx.lua → gone.wav");
    click(&mut ui, "Cancel");
    assert_eq!(source(&ui.app.state).clip, NEW);
}

#[test]
fn dragging_from_filtered_browser_replaces_a_valid_clip() {
    let (_tmp, mut ui) = workspace(BEEP);
    ui.app.asset_query = "click.wav".into();
    drag(&mut ui, "Click.wav", "Beep.wav");
    assert_eq!(source(&ui.app.state).clip, NEW, "{:?}", ui.app.status);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(source(&ui.app.state).clip, BEEP);
}

#[test]
#[ignore = "需要默认音频输出设备。只在独立临时工程里播放低电平测试脉冲"]
fn audition_can_stop_switch_cancel_refresh_and_finish_on_device() {
    let (tmp, mut ui) = workspace(NEW);
    let scene = tmp.0.join("showcase.json");
    let before = fs::read(&scene).unwrap();
    let old = source(&ui.app.state).clone();
    click(&mut ui, "Click.wav");
    for action in [
        "Stop Preview",
        OLD,
        "Refresh",
        "Find Broken",
        "Cancel",
        "自然结束",
    ] {
        click(&mut ui, "Play Original");
        text(&ui.frame(vec![]), "Stop Preview");
        if action == "自然结束" {
            let start = std::time::Instant::now();
            while visible_text(&ui.frame(vec![]), "Play Original").is_none() {
                assert!(start.elapsed().as_secs() < 5, "设备没有消费完 PCM");
                std::thread::sleep(std::time::Duration::from_millis(20));
            }
            assert!(start.elapsed().as_millis() >= 500, "过早关流");
        } else {
            click(&mut ui, action);
            assert!(visible_text(&ui.frame(vec![]), "Stop Preview").is_none());
            match action {
                "Cancel" => {
                    assert!(ui.app.windows.picker.is_none());
                    click(&mut ui, "Click.wav");
                }
                "Find Broken" | OLD => {
                    click(&mut ui, NEW);
                }
                _ => {}
            }
        }
        assert!(!ui.app.state.is_playing() && !ui.app.state.can_undo());
        assert_eq!(source(&ui.app.state), &old);
        assert_eq!(fs::read(&scene).unwrap(), before);
    }
}

#[test]
#[ignore = "需要 GPU 和已准备的 XGC_SAVE_PROJECT。使用全新的 XGC_AUDIO_OUTPUT 目录"]
fn xgame_audio_picker_at_three_widths() {
    use super::{gpu::press, EditorApp};
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_AUDIO_OUTPUT").unwrap());
    for width in [1280, 1440, 1920] {
        let target = out.join(format!("音频 试作 {width}"));
        let mut state = EditorState::load(&root, false).unwrap();
        state.save_project_as(&target).unwrap();
        let old = source(&state).clone();
        assert_eq!(old.clip, BEEP);
        let next = "Resources/Audio/Click.wav";
        pulse(&target.join(next));
        pulse(&target.join("Resources/Audio/Unused.wav"));
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = super::gpu::frames(width);
        let shot = |step: &str| out.join(format!("{step}-{width}.png"));
        press(width, &mut frame, &mut app, "#16", None);
        press(width, &mut frame, &mut app, "Search properties", None);
        frame(&mut app, vec![egui::Event::Text("audio".into())], None);
        let (view, area) = frame(&mut app, vec![], None);
        text(&view, "Not running");
        let at = text(&view, "Preview Source");
        for _ in 0..5 {
            let (stable, canvas) = frame(&mut app, vec![], None);
            assert_eq!(canvas, area);
            assert_eq!(at, text(&stable, "Preview Source"));
        }
        let scene = target.join("scenes/showcase.json");
        let before = fs::read(&scene).unwrap();
        press(
            width,
            &mut frame,
            &mut app,
            "Beep.wav",
            Some(&shot("source")),
        );
        let (screen, _) = frame(&mut app, vec![], None);
        text(&screen, "Lua    Scripts/Jumper.lua");
        text(&screen, "Play Original");
        text(&screen, "Preview settings");
        press(width, &mut frame, &mut app, next, Some(&shot("shared")));
        press(
            width,
            &mut frame,
            &mut app,
            "Cancel",
            Some(&shot("preview")),
        );
        assert!(!app.state.is_dirty() && !app.state.can_undo());
        press(width, &mut frame, &mut app, "Beep.wav", None);
        press(width, &mut frame, &mut app, next, None);
        press(width, &mut frame, &mut app, "Apply Audio", None);
        let expected = AudioSource {
            clip: next.into(),
            ..old.clone()
        };
        assert_eq!(source(&app.state), &expected);
        assert_eq!(app.original_color, None);
        press(width, &mut frame, &mut app, "Undo", Some(&shot("replaced")));
        assert_eq!(source(&app.state), &old);
        press(width, &mut frame, &mut app, "Redo", None);
        assert_eq!(fs::read(&scene).unwrap(), before);
        press(width, &mut frame, &mut app, "Save", None);
        app.state = EditorState::open(&target).unwrap();
        app.reset_scene_panels();
        app.refresh_assets();
        assert_eq!(source(&app.state), &expected);
        press(width, &mut frame, &mut app, "Content Browser", None);
        press(width, &mut frame, &mut app, "Audio", Some(&shot("browser")));
        text(&frame(&mut app, vec![], None).0, "Broken audio source 0");
        press(
            width,
            &mut frame,
            &mut app,
            "Resources/Audio/Beep.wav",
            None,
        );
        let (screen, _) = frame(&mut app, vec![], None);
        text(&screen, "Audio source 0");
        text(&screen, "Lua    Scripts/Jumper.lua");
        press(width, &mut frame, &mut app, next, Some(&shot("lua")));
        press(
            width,
            &mut frame,
            &mut app,
            "scenes/showcase.json    #16 Spinner",
            Some(&shot("locate")),
        );
        assert_eq!(app.state.selected(), Some(ID));
        assert_eq!(app.field_query, "audio.source");
        assert!(!app.state.is_dirty());
    }
}

#[test]
fn source_units_and_derived_gain_follow_real_values_without_editing() {
    let (_tmp, mut ui) = workspace(BEEP);
    ui.app.field_query = "audio".into();
    let before = ui.app.state.world().world_data();
    let view = ui.frame(vec![]);
    for label in [
        "Volume",
        "-9.1 dB",
        "Pitch & speed",
        "0.05–16×",
        "Loop",
        "Preview Source",
        "Runtime gain",
        "Not running",
    ] {
        text(&view, label);
    }
    click(&mut ui, "Runtime gain");
    let view = ui.frame(vec![]);
    text(&view, "audio.gain.gain");
    text(&view, "Read only");
    assert_eq!(ui.app.state.world().world_data(), before);
    assert!(!ui.app.state.can_undo());
    ui.app.field_query = "PiTcH".into();
    let view = ui.frame(vec![]);
    text(&view, "Pitch & speed");
    assert!(visible_text(&view, "Volume").is_none());
    ui.app.field_query = "audio".into();
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.select(Some(ID));
    let view = ui.frame(vec![]);
    assert!(visible_text(&view, "Preview Source").is_none());
    assert!(visible_text(&view, "Not running").is_none());
    text(&view, "Runtime gain");
    ui.app.state.stop();
    assert!(!ui.app.state.can_undo());
}

#[test]
fn pitch_lower_bound_and_zero_volume_stay_in_sync_with_history() {
    let (_tmp, mut ui) = workspace(BEEP);
    for (field, value) in [("pitch", 0.05), ("volume", 0.0)] {
        ui.app
            .state
            .edit_field(ID, AudioSource::ID.0, field, Value::F64(value))
            .unwrap();
    }
    ui.app.field_query = "volume".into();
    text(&ui.frame(vec![]), "Muted");
    click(&mut ui, "0.00");
    ui.frame(vec![super::key(egui::Key::ArrowDown)]);
    assert_eq!(source(&ui.app.state).volume, 0.);
    ui.frame(vec![super::key(egui::Key::ArrowUp)]);
    assert_eq!(source(&ui.app.state).volume, 0.01);
    text(&ui.frame(vec![]), "-40.0 dB");
    ui.app.state.undo().unwrap();
    text(&ui.frame(vec![]), "Muted");
    ui.app.field_query = "pitch".into();
    click(&mut ui, "0.05");
    ui.frame(vec![super::key(egui::Key::ArrowDown)]);
    assert_eq!(source(&ui.app.state).pitch, 0.05);
    assert!(ui.app.state.can_redo());
}

#[test]
fn only_bound_audio_previews_offer_the_selected_source_settings() {
    let (tmp, mut ui) = workspace(BEEP);
    let before = fs::read(tmp.0.join("showcase.json")).unwrap();
    click(&mut ui, "Beep.wav");
    let view = ui.frame(vec![]);
    text(&view, "Audio source 1");
    text(&view, "Lua literals 1");
    let raw = text(&view, "Play Original");
    let params = text(&view, "Preview settings");
    text(&view, "35%    1.00×    Loop");
    click(&mut ui, NEW);
    let other = ui.frame(vec![]);
    assert_eq!(text(&other, "Play Original"), raw);
    assert_eq!(text(&other, "Preview settings"), params);
    click(&mut ui, "Cancel");
    click(&mut ui, "Content Browser");
    click(&mut ui, "Audio");
    click(&mut ui, OLD);
    let view = ui.frame(vec![]);
    text(&view, "Play Original");
    assert!(visible_text(&view, "Preview settings").is_none());
    click(&mut ui, "Close");
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_playing());
    assert_eq!(before, fs::read(tmp.0.join("showcase.json")).unwrap());
}

#[test]
#[ignore = "需要默认输出设备，仅在临时工程中循环播放低电平脉冲"]
fn audition_parameters_on_device_stop_with_owner_and_on_exit() {
    let (tmp, mut ui) = workspace(NEW);
    let original = ui.app.state.world().world_data();
    let scene = tmp.0.join("showcase.json");
    let before = fs::read(&scene).unwrap();
    click(&mut ui, "Preview Source");
    text(&ui.frame(vec![]), "Stop Preview");
    ui.app.field_query = "core.name".into();
    ui.frame(vec![]);
    ui.app.field_query = "audio".into();
    text(&ui.frame(vec![]), "Preview Source");
    click(&mut ui, "Preview Source");
    text(&ui.frame(vec![]), "Stop Preview");
    click(&mut ui, "Click.wav");
    let open = ui.frame(vec![]);
    assert!(visible_text(&open, "Stop Preview").is_none());
    click(&mut ui, "Preview settings");
    text(&ui.frame(vec![]), "Stop Preview");
    std::thread::sleep(std::time::Duration::from_millis(1250));
    text(&ui.frame(vec![]), "Stop Preview");
    click(&mut ui, "Play Original");
    text(&ui.frame(vec![]), "Preview settings");
    text(&ui.frame(vec![]), "Stop Preview");
    click(&mut ui, "Preview settings");
    text(&ui.frame(vec![]), "Play Original");
    click(&mut ui, "Cancel");
    assert!(ui.app.prompt.is_none());
    text(&ui.frame(vec![]), "Preview Source");
    click(&mut ui, "Preview Source");
    ui.app.state.select(None);
    ui.frame(vec![]);
    ui.app.state.select(Some(ID));
    text(&ui.frame(vec![]), "Preview Source");
    assert!(!ui.app.state.is_playing() && !ui.app.state.can_undo());
    assert_eq!(ui.app.state.world().world_data(), original);
    assert_eq!(fs::read(scene).unwrap(), before);
}

#[test]
fn read_gain_only_after_a_play_step_and_never_write_it_back() {
    let (_tmp, mut ui) = workspace(BEEP);
    ui.app.field_query = "audio.gain".into();
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.select(Some(ID));
    ui.app.state.pause();
    text(&ui.frame(vec![]), "Waiting for first frame");
    ui.app.state.step().unwrap();
    let world = ui.app.state.world();
    let v = world
        .get::<xgc_world::AudioGain>(world.key(ID).unwrap())
        .unwrap()
        .gain;
    let view = ui.frame(vec![]);
    text(&view, &format!("{v:.2}"));
    text(&view, &format!("{:.1} dB", 20. * v.log10()));
    ui.app.state.stop();
    ui.app.state.select(Some(ID));
    text(&ui.frame(vec![]), "Not running");
    assert!(!ui.app.state.can_undo());
}

#[test]
fn looping_and_bus_are_reversible_without_rebinding_the_clip() {
    let (_tmp, mut ui) = workspace(BEEP);
    ui.app.field_query = "looping".into();
    let original = source(&ui.app.state).clone();
    let y = text(&ui.frame(vec![]), "Loop").y;
    ui.click(egui::pos2(1254., y));
    assert!(!source(&ui.app.state).looping);
    ui.app.field_query = "audio.source".into();
    text(&ui.frame(vec![]), "35%    1.00×    Once");
    click(&mut ui, "sfx");
    click(&mut ui, "voice");
    assert_eq!(source(&ui.app.state).bus, "voice");
    click(&mut ui, "voice");
    click(&mut ui, "master");
    assert_eq!(source(&ui.app.state).group(), None);
    ui.app.state.undo().unwrap();
    assert_eq!(source(&ui.app.state).bus, "voice");
    ui.app.state.undo().unwrap();
    ui.app.state.undo().unwrap();
    assert_eq!(source(&ui.app.state), &original);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn switched_scene_waits_for_its_own_first_gain() {
    let (tmp, mut ui) = workspace(BEEP);
    fs::write(
        tmp.0.join("Scripts/fx.lua"),
        "function update(ctx) load_scene(ctx,'empty.json') end",
    )
    .unwrap();
    let mut other = xgc_store::load_world(&tmp.0.join("showcase.json")).unwrap();
    other.entities[0].id = EntityId::from_raw(23);
    other.entities[0]
        .components
        .retain(|c| c.component != Script::ID);
    xgc_store::save_world(&tmp.0.join("empty.json"), &other).unwrap();
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.pause();
    ui.app.state.step().unwrap();
    assert_eq!(ui.app.state.play_scene_generation(), Some(1));
    ui.app.state.select(Some(EntityId::from_raw(23)));
    ui.app.field_query = "audio.gain".into();
    let view = ui.frame(vec![]);
    text(&view, "Runtime gain");
    text(&view, "Waiting for first frame");
    ui.app.state.step().unwrap();
    assert!(visible_text(&ui.frame(vec![]), "Waiting for first frame").is_none());
    ui.app.state.stop();
    assert!(!ui.app.state.can_undo());
}

#[test]
fn reference_group_audio_never_counts_dynamic_use_as_a_confirmed_binding() {
    let (tmp, mut ui) = workspace(BEEP);
    fs::write(tmp.0.join("Scripts/fx.lua"),"-- 'Click.wav'\nlocal dir = 'Resources/'\nlocal path = dir .. name .. '.wav'\nplay_sound(ctx, path)\nlocal also = [[Beep.wav]]").unwrap();
    click(&mut ui, "Beep.wav");
    let out = ui.frame(vec![]);
    text(&out, "Audio source 1");
    text(&out, "Lua literals 1");
    text(&out, "Lua    Scripts/fx.lua");
    text(&out, "Dynamic paths unknown. Verify in Play.");
    click(&mut ui, "Audio source 1");
    let bound = ui.frame(vec![]);
    text(&bound, "showcase.json    #16 Spinner");
    assert!(visible_text(&bound, "Lua    Scripts/fx.lua").is_none());
    click(&mut ui, "Lua literals 1");
    let scripts = ui.frame(vec![]);
    text(&scripts, "Lua    Scripts/fx.lua");
    assert!(visible_text(&scripts, "showcase.json    #16 Spinner").is_none());
    click(&mut ui, NEW);
    let out = ui.frame(vec![]);
    text(&out, "Audio source 0");
    text(&out, "Lua literals 0");
    text(&out, "Dynamic paths unknown. Verify in Play.");
    assert!(visible_text(&out, "Lua    Scripts/fx.lua").is_none());
    fs::remove_file(tmp.0.join("Scripts/fx.lua")).unwrap();
    click(&mut ui, "Refresh");
    text(&ui.frame(vec![]), "Script not indexed    Scripts/fx.lua");
    assert!(!ui.app.state.is_dirty());
}
