//! 按日志发生时的脚本身份核验源码与跳转位置。
use super::{play_diagnostics::editor, text, unsaved::click};
use std::fs;

const BROKEN: &str = "function update(ctx)\n error('original')\nend";
const REPLACED: &str = "function update(ctx)\n error('modified')\nend";
const FILE: &str = "Scripts/计数.lua";

#[test]
fn source_jump_compares_the_same_line_and_refreshes_while_open() {
    let (tmp, mut ui) = editor(BROKEN);
    for command in ["Play", "Pause", "Step", "Play Log"] {
        click(&mut ui, command);
    }
    fs::write(tmp.0.join(FILE), REPLACED).unwrap();
    click(&mut ui, "View Source");
    let out = ui.frame(vec![]);
    text(&out, "Lua update failed   runtime error: original");
    text(&out, "Disk differs");
    text(&out, "Recorded   2    error('original')");
    text(&out, " error('modified')");
    let copy = click(&mut ui, "Copy Location").platform_output.copied_text;
    assert!(
        copy.replace('\\', "/").ends_with("/Scripts/计数.lua:2:1"),
        "{copy}"
    );
    fs::write(tmp.0.join(FILE), BROKEN).unwrap();
    click(&mut ui, "Refresh");
    text(&ui.frame(vec![]), "Disk matches");
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn source_jump_configures_a_personal_executable() {
    let (_tmp, mut ui) = editor(BROKEN);
    click(&mut ui, "Preferences");
    click(&mut ui, "External Tools");
    text(&ui.frame(vec![]), "Script editor");
}

// 只启动本测试编译的参数记录程序，避免把脚本发送到用户日常使用的编辑器。
#[cfg(windows)]
#[test]
#[ignore = "需要 rustc 和本地进程启动权限"]
fn source_jump_sends_one_unicode_path_only_after_explicit_click() {
    use std::time::{Duration, Instant};
    let settings = crate::scratch::Scratch::new();
    let program = settings.0.join("代码 工具.exe");
    let logged = program.with_extension("args");
    let prefs = settings.0.join("tools.json");
    let probe = settings.0.join("probe.rs");
    fs::write(
        &probe,
        r#"fn main() {
        let out=std::env::current_exe().unwrap().with_extension("args");
        std::fs::write(out,std::env::args().skip(1).collect::<Vec<_>>().join("\n")).unwrap();
    }"#,
    )
    .unwrap();
    assert!(std::process::Command::new("rustc")
        .arg(&probe)
        .arg("-o")
        .arg(&program)
        .status()
        .unwrap()
        .success());
    {
        let (_tmp, mut ui) = editor(BROKEN);
        ui.app.enable_tools(prefs.clone());
        for label in [
            "Preferences",
            "External Tools",
            "Absolute path to executable",
        ] {
            click(&mut ui, label);
        }
        ui.frame(vec![super::egui::Event::Text(
            program.to_str().unwrap().into(),
        )]);
        click(&mut ui, "Save Editor");
        text(&ui.frame(vec![]), "Editor saved");
    }
    let (tmp, mut ui) = editor(BROKEN);
    ui.app.enable_tools(prefs);
    for label in ["Play", "Pause", "Step", "Play Log", "View Source"] {
        click(&mut ui, label);
    }
    let file = tmp.0.join(FILE);
    fs::write(&file, REPLACED).unwrap();
    click(&mut ui, "Edit Script");
    text(&ui.frame(vec![]), "File changed. Refresh before opening.");
    click(&mut ui, "Refresh");
    assert!(!logged.exists());
    click(&mut ui, "Edit Script");
    let limit = Instant::now() + Duration::from_secs(5);
    let args = loop {
        if let Ok(args) = fs::read_to_string(&logged) {
            if !args.is_empty() {
                break args;
            }
        }
        assert!(Instant::now() < limit, "未收到启动参数");
        std::thread::sleep(Duration::from_millis(20));
    };
    let (flag, path) = args.split_once('\n').unwrap();
    assert_eq!(flag, "--goto");
    assert_eq!(
        fs::canonicalize(path.strip_suffix(":2:1").unwrap()).unwrap(),
        fs::canonicalize(&file).unwrap()
    );
    assert_eq!(fs::read_to_string(file).unwrap(), REPLACED);
}

#[test]
#[ignore = "需要 GPU 和 XGC_PLAY_OUTPUT"]
fn source_jump_at_three_widths() {
    use super::gpu::{frames, press};
    let out = std::path::PathBuf::from(std::env::var_os("XGC_PLAY_OUTPUT").unwrap());
    for width in [1280, 1440, 1920] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let (tmp, mut ui) = editor(BROKEN);
        let prefs = crate::scratch::Scratch::new();
        ui.app.enable_tools(prefs.0.join("tools.json"));
        let app = &mut ui.app;
        let mut frame = frames(width);
        // 慢帧可能在 Pause 点击前触发回调错误并自动暂停。固定在首步之前开始操作。
        app.state.play(Default::default()).unwrap();
        app.state.pause();
        for label in ["Step", "Play Log"] {
            press(width, &mut frame, app, label, None);
        }
        let file = tmp.0.join(FILE);
        fs::write(&file, REPLACED).unwrap();
        press(width, &mut frame, app, "View Source", None);
        let (screen, _) = frame(app, vec![], Some(&shot("different")));
        text(&screen, "Disk differs");
        text(&screen, "Recorded   2    error('original')");
        fs::remove_file(&file).unwrap();
        press(width, &mut frame, app, "Refresh", None);
        let (screen, _) = frame(app, vec![], Some(&shot("missing")));
        text(&screen, "File unavailable");
        fs::write(&file, BROKEN).unwrap();
        press(width, &mut frame, app, "Refresh", None);
        let (screen, _) = frame(app, vec![], Some(&shot("same")));
        text(&screen, "Disk matches");
        press(width, &mut frame, app, "Set Editor", None);
        frame(app, vec![], None);
        let (screen, _) = frame(app, vec![], Some(&shot("tools")));
        text(&screen, "Script editor");
        text(&screen, "Save Editor");
        assert!(app.state.is_paused());
        assert_eq!(fs::read_to_string(&file).unwrap(), BROKEN);
    }
}

// 场景切换后仍能检查历史。工程重开或 GUID 另有指向时，迟到的命令不能定位另一个脚本。
#[test]
fn diagnostic_source_rejects_a_reopened_project_even_when_scripts_match() {
    let (tmp, mut ui) = editor(BROKEN);
    for command in ["Play", "Pause", "Step", "Play Log", "View Source"] {
        click(&mut ui, command);
    }
    ui.app.state = crate::EditorState::open(&tmp.0).unwrap();
    let copy = click(&mut ui, "Copy Location").platform_output.copied_text;
    assert!(copy.is_empty(), "重开后沿用了旧的定位命令 {copy}");
}

#[test]
fn diagnostic_source_rechecks_identity_even_when_bytes_match() {
    let (tmp, mut ui) = editor(BROKEN);
    for command in ["Play", "Pause", "Step", "Play Log", "View Source"] {
        click(&mut ui, command);
    }
    let meta = tmp.0.join(format!("{FILE}.meta"));
    fs::copy(tmp.0.join(FILE), tmp.0.join("other.lua")).unwrap();
    fs::copy(&meta, tmp.0.join("other.lua.meta")).unwrap();
    let copy = click(&mut ui, "Copy Location").platform_output.copied_text;
    assert!(copy.is_empty(), "重复的 GUID 仍指向 {copy}");
    fs::remove_file(&meta).unwrap();
    click(&mut ui, "Refresh");
    text(&ui.frame(vec![]), "File unavailable");
    fs::rename(tmp.0.join("other.lua.meta"), meta).unwrap();
    click(&mut ui, "Refresh");
    text(&ui.frame(vec![]), "Disk matches");
    let copy = click(&mut ui, "Copy Location").platform_output.copied_text;
    assert!(copy.replace('\\', "/").ends_with("/Scripts/计数.lua:2:1"));
    assert!(!ui.app.state.is_dirty());
}
