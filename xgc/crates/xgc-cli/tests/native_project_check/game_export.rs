//! 独立玩家导出的读写边界和真实窗口程序。临时项目不含原生代码。
use super::*;

fn project(root: &Path) -> PathBuf {
    let game = root.join("游戏 源码");
    xgc_store::ProjectSession::create(&game, "main", &World::new(), &[]).unwrap();
    game
}

#[test]
fn game_export_rejects_changed_window_settings_before_publishing() {
    let root = Temp::new("game-settings");
    let game = project(&root.0);
    let session = xgc_store::ProjectSession::open(&game).unwrap();
    let revision = session.windows_profile().unwrap().revision(&session);
    fs::write(game.join("export.windows.json"), r#"{"name":"Other"}"#).unwrap();
    let target = root.0.join("unpublished");
    let result = xgc()
        .arg("export-game")
        .arg(&game)
        .arg(&target)
        .arg("--expect-settings")
        .arg(revision)
        .output()
        .unwrap();
    assert!(!result.status.success());
    assert!(String::from_utf8_lossy(&result.stderr).contains("settings.changed"));
    assert!(!target.exists());
}

#[test]
fn game_export_rejects_profile_paths_and_implicit_authorization() {
    let root = Temp::new("game-bounds");
    let game = project(&root.0);
    for (text, needle) in [
        (r#"{"name":"../outside"}"#, "name"),
        (r#"{"output":"../replace"}"#, "output"),
        (r#"{"icon":"../secret.png"}"#, "icon"),
        (r#"{"platform":"android"}"#, "platform"),
        (r#"{"scene":"missing"}"#, "missing"),
        (r#"{"grants":[]}"#, "grants"),
        (r#"{"publisher_key":"secret"}"#, "publisher_key"),
    ] {
        fs::write(game.join("export.windows.json"), text).unwrap();
        let output = xgc().arg("export-game").arg(&game).output().unwrap();
        let err = String::from_utf8_lossy(&output.stderr);
        assert!(!output.status.success() && err.contains(needle), "{err}");
    }
}

#[test]
#[ignore = "需要同目录的 xgc.exe 和 xgc-game.exe，XGC_EXPORT_CLI 指向同次构建的命令行"]
fn game_export_relocates_verifies_and_preserves_the_last_good_build() {
    let root = Temp::new("game-windows");
    let project = project(&root.0);
    let profile = project.join("export.windows.json");
    let text = r#"{"name":"星 港","version":"1.2.3","platform":"windows-x86_64","output":"成品","quality":"Low","scene":"scenes/main.json","icon":"icon.png"}"#;
    let mut icon = png::Encoder::new(
        fs::File::create(project.join("icon.png")).unwrap(),
        256,
        256,
    );
    icon.set_color(png::ColorType::Rgba);
    icon.write_header()
        .unwrap()
        .write_image_data(&[10, 80, 200, 255].repeat(256 * 256))
        .unwrap();
    fs::write(project.join("PROJECT-LICENSES.txt"), "sample-attribution").unwrap();
    fs::write(&profile, text).unwrap();
    let cli = std::env::var_os("XGC_EXPORT_CLI").unwrap();
    let build = |extra: &[&str]| {
        Command::new(&cli)
            .arg("export-game")
            .arg(&project)
            .args(extra)
            .current_dir(&root.0)
            .output()
            .unwrap()
    };
    let success = |output: Output| {
        assert!(
            output.status.success(),
            "{}\n{}",
            String::from_utf8_lossy(&output.stdout),
            String::from_utf8_lossy(&output.stderr)
        )
    };
    let dir = root.0.join("成品");
    let verify = |path: &Path| {
        Command::new(path.join("星 港.exe"))
            .arg("--verify")
            .current_dir(&root.0)
            .output()
            .unwrap()
    };
    success(build(&[]));
    let check_delivery = |dir: &Path| {
        let mut entries = fs::read_dir(dir)
            .unwrap()
            .map(|e| e.unwrap().file_name())
            .collect::<Vec<_>>();
        entries.sort();
        assert_eq!(entries, ["星 港.exe", "星 港.xgpak"]);
    };
    check_delivery(&dir);
    let pak = dir.join("星 港.xgpak");
    let archive = xgc_asset::game::Archive::open(&pak, None).unwrap();
    assert_eq!(archive.version(), "1.2.3");
    assert!(archive.publisher().is_none());
    assert!(archive.notices().contains("sample-attribution"));
    let notices = Command::new(dir.join("星 港.exe"))
        .arg("--licenses")
        .output()
        .unwrap();
    assert!(notices.status.success());
    assert_eq!(notices.stdout, archive.notices().as_bytes());
    let package = archive.verify(None, |_| None).unwrap().manifest;
    assert_eq!(
        package.runtime.quality.preset,
        Some(xgc_base::render_settings::QualityPreset::Low)
    );
    let original = snapshot(&dir);
    fs::write(&profile, r#"{"output":"成品","icon":"missing.png"}"#).unwrap();
    assert!(!build(&[]).status.success());
    assert_eq!(snapshot(&dir), original);
    success(verify(&dir));
    fs::write(&profile, text).unwrap();
    // 模拟旧目录已改名、暂存目录尚未发布时进程退出，再故意破坏本次工程。
    let previous = root.0.join(".xgc-game-previous-成品");
    fs::rename(&dir, &previous).unwrap();
    let scene = project.join("scenes/main.json");
    let bytes = fs::read(&scene).unwrap();
    fs::remove_file(&scene).unwrap();
    assert!(!build(&[]).status.success());
    assert_eq!(snapshot(&dir), original);
    fs::write(&scene, bytes).unwrap();
    success(verify(&dir));
    let key = root.0.join("sign.key");
    let publisher = xgc_asset::publisher::generate_key(&key).unwrap();
    let signed = || build(&["--publisher-key", key.to_str().unwrap()]);
    success(signed());
    check_delivery(&dir);
    let archive = xgc_asset::game::Archive::open(&pak, None).unwrap();
    assert_eq!(archive.publisher(), Some(publisher.as_str()));
    archive.verify(None, |_| None).unwrap();
    let verify_publisher = |key: &str| {
        Command::new(&cli)
            .arg("verify-package")
            .arg(&pak)
            .args(["--publisher", key])
            .output()
            .unwrap()
    };
    success(verify_publisher(&publisher));
    assert!(!verify_publisher(&"0".repeat(64)).status.success());
    let nested = dir.join("inner");
    assert!(!Command::new(&cli)
        .arg("export-game")
        .arg(&project)
        .arg(&nested)
        .status()
        .unwrap()
        .success());
    assert!(!nested.exists());
    let signed_bytes = fs::read(&pak).unwrap();
    let old = previous.join("星 港.xgpak");
    fs::copy(old, &pak).unwrap();
    assert!(!verify(&dir).status.success());
    assert!(!signed().status.success());
    fs::write(&pak, &signed_bytes).unwrap();
    fs::write(dir.join("keep.txt"), "用户文件").unwrap();
    assert!(!signed().status.success());
    assert_eq!(
        fs::read_to_string(dir.join("keep.txt")).unwrap(),
        "用户文件"
    );
    let moved = root.0.join("Moved 游戏");
    fs::rename(&dir, &moved).unwrap();
    fs::rename(&project, root.0.join("offline")).unwrap();
    success(verify(&moved));
    let pak = moved.join("星 港.xgpak");
    let mut damaged = signed_bytes.clone();
    for i in [0, 8, 16, 80, 144, damaged.len() - 1] {
        damaged[i] ^= 1;
        fs::write(&pak, &damaged).unwrap();
        assert!(!verify(&moved).status.success(), "未拒绝偏移 {i} 的损坏");
        damaged[i] ^= 1;
    }
    fs::write(&pak, &damaged[..damaged.len() - 1]).unwrap();
    assert!(!verify(&moved).status.success());
    damaged.push(0);
    fs::write(&pak, &damaged).unwrap();
    assert!(!verify(&moved).status.success());
    fs::remove_file(pak).unwrap();
    assert!(!verify(&moved).status.success());
}
