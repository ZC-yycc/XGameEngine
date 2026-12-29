use super::*;

const VALID: &str = r#"{
    "hud.count": {
        "zh-CN": "Count {n}", "zh-TW": "Count {n}", "en": "Count {n}",
        "ja": "Count {n}", "ko": "Count {n}", "ru": "{n} clicks"
    }
}"#;

fn fixture(root: &Path) {
    let mut world = World::new();
    world.spawn((xgc_world::UiElement {
        text: "loc://hud.count?n=0".into(),
        ..Default::default()
    },));
    xgc_store::ProjectSession::create(root, "main", &world, &[]).unwrap();
}

#[test]
fn new_project_controls_resolve_in_translations_and_ship_with_the_package() {
    use xgc_sim::KeyCode::{KeyE, KeyJ, KeyR, Space};
    let root = Temp::new("new-controls");
    let source = root.0.join("game");
    fixture(&source);
    let keys = "{key:MoveX-} {key:MoveX+} {key:MoveY-} {key:MoveY+} {key:Jump} {key:Interact} {key:Rescue}";
    fs::write(
        source.join("locales.ron"),
        VALID.replace("{n}", &format!("{{n}} {keys}")),
    )
    .unwrap();
    check(&source, 0);
    let file = source.join("input.ron");
    let edited = fs::read_to_string(&file)
        .unwrap()
        .replace("Key(Space)", "Key(KeyJ)");
    fs::write(&file, edited).unwrap();
    let out = root.0.join("playable");
    let result = xgc().arg("pack").args([&source, &out]).output().unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert_eq!(
        fs::read(out.join("input.ron")).unwrap(),
        fs::read(&file).unwrap()
    );
    let (package, _) = xgc_host::CookedSession::open(&out, None, None).unwrap();
    let map = package.input_map().unwrap().unwrap();
    let mut input = xgc_sim::InputState::default();
    input.keys.extend([KeyE, KeyR, Space]);
    assert!(map.action_down("Interact", &input) && map.action_down("Rescue", &input));
    assert!(!map.action_down("Jump", &input));
    input.keys.insert(KeyJ);
    assert!(map.action_down("Jump", &input));
    let packed = snapshot(&out);
    fs::remove_file(&file).unwrap();
    check(&source, 2);
    assert!(!xgc()
        .arg("pack")
        .args([&source, &out])
        .output()
        .unwrap()
        .status
        .success());
    assert_eq!(snapshot(&out), packed);
    assert!(!file.exists());
}

#[test]
fn localization_accepts_partial_catalogs_but_rejects_bad_entries() {
    let root = Temp::new("text-check");
    fixture(&root.0);
    let file = root.0.join("locales.ron");
    let absent = check(&root.0, 2);
    let error = String::from_utf8_lossy(&absent.stdout);
    assert!(
        error.contains("hud.count") && error.contains("main.json") && error.contains("实体"),
        "{error}"
    );
    for valid in [
        VALID.replace(r#""ja": "Count {n}","#, ""),
        r#"{"hud.count":{"en":"Count {n}"}}"#.into(),
    ] {
        fs::write(&file, &valid).unwrap();
        check(&root.0, 0);
        assert_eq!(fs::read_to_string(&file).unwrap(), valid);
    }
    for (bad, expected) in [
        (r#"{"hud.count":{}}"#.to_string(), "至少"),
        (VALID.replace("{n} clicks", "{other} clicks"), "other"),
        (VALID.replace("{n} clicks", "{n} 🛸\u{10ffff}"), "U+10FFFF"),
        (VALID.replace("{n} clicks", "{n} {key:Missing}"), "Missing"),
    ] {
        fs::write(&file, &bad).unwrap();
        let out = check(&root.0, 2);
        let error = String::from_utf8_lossy(&out.stdout);
        assert!(
            error.contains("hud.count") && error.contains(expected),
            "{error}"
        );
        assert_eq!(fs::read_to_string(&file).unwrap(), bad);
    }
    fs::write(&file, VALID).unwrap();
    check(&root.0, 0);
}

#[test]
#[cfg(windows)]
fn localization_reports_a_system_only_glyph_without_blocking_export() {
    let root = Temp::new("text-system");
    fixture(&root.0);
    let file = root.0.join("locales.ron");
    // Segoe UI 提供希腊字母，六语界面子集并不包含整个希腊字母表。
    let text = VALID.replace("{n} clicks", "{n} \u{03a9}\u{03a9}");
    fs::write(&file, &text).unwrap();
    let result = check(&root.0, 0);
    let report = String::from_utf8_lossy(&result.stdout);
    assert!(
        report.contains("[text.system_font]") && report.contains("hud.count ru"),
        "{report}"
    );
    assert_eq!(report.matches("U+03A9").count(), 1, "{report}");
    assert_eq!(fs::read_to_string(&file).unwrap(), text);
    fs::write(&file, VALID).unwrap();
    let result = check(&root.0, 0);
    assert!(!String::from_utf8_lossy(&result.stdout).contains("[text.system_font]"));
}

#[test]
fn localization_packs_exact_catalog_and_rejects_bad_replacement() {
    let root = Temp::new("text-pack");
    let source = root.0.join("game");
    fs::create_dir(&source).unwrap();
    fixture(&source);
    let file = source.join("locales.ron");
    fs::write(&file, VALID).unwrap();
    let out = root.0.join("pack");
    let pack = || xgc().arg("pack").args([&source, &out]).output().unwrap();
    let result = pack();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    assert!(out.join("locales.ron").is_file(), "词条没有进入游戏包");
    assert_eq!(fs::read_to_string(out.join("locales.ron")).unwrap(), VALID);
    let saved = snapshot(&out);
    fs::write(file, VALID.replace("{n} clicks", "{x} clicks")).unwrap();
    assert!(!pack().status.success());
    assert_eq!(snapshot(&out), saved);
}
