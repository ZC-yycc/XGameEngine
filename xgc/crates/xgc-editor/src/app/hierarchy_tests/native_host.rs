//! 真实示例只读。另编译一个只有测试符号、缺少直接依赖的独立库，验证静态定位不触发装载。
use super::{text, unsaved::click, EditorApp, EditorState, HierarchyUi};
use crate::app::first_frame_tests::static_project;
use std::{
    fs,
    path::{Path, PathBuf},
};

fn project() -> crate::scratch::Scratch {
    let tmp = static_project();
    let dir = tmp.0.join("Plugins");
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("behaviors.json"),
        include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../examples/behaviors-plugin/plugin.json"
        )),
    )
    .unwrap();
    tmp
}

#[test]
fn native_host_rejects_an_unreadable_image_and_forgets_it_on_rescan() {
    let tmp = project();
    fs::write(tmp.0.join("Plugins/behaviors.dll"), b"not a PE image").unwrap();
    let manifest = tmp.0.join("project.xgc");
    let before = fs::read(&manifest).unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    for button in ["Window", "Native Plugins", "Review Pair", "Host Check"] {
        click(&mut ui, button);
    }
    text(&ui.frame(vec![]), "Invalid or unsupported PE image.");
    let report = click(&mut ui, "Copy Host Report")
        .platform_output
        .copied_text;
    assert!(
        report.contains("Plugins/behaviors.dll")
            && report.contains("Invalid or unsupported PE image.")
    );
    click(&mut ui, "Rescan");
    assert!(super::visible_text(&ui.frame(vec![]), "Copy Host Report").is_none());
    assert_eq!(fs::read(manifest).unwrap(), before);
}

fn missing_dependency(dir: &Path) {
    let src = dir.join("import_test.rs");
    fs::write(
        &src,
        r#"
#[link(name="xgc_absent_test_runtime",kind="raw-dylib")]
extern "system"{fn fixture_value()->i32;}
#[no_mangle]
pub extern "C" fn fixture_export()->i32{ unsafe{fixture_value()} }
"#,
    )
    .unwrap();
    let result = std::process::Command::new("rustc")
        .current_dir(dir)
        .args([
            "--edition",
            "2021",
            "--crate-type",
            "cdylib",
            "import_test.rs",
            "-o",
            "behaviors.dll",
        ])
        .output()
        .unwrap();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
#[ignore = "需要 GPU、Rust 工具链、已准备的示例 DLL 和 XGC_WINDOWS_OUTPUT"]
fn native_host_direct_imports_and_entry_at_three_widths() {
    use super::gpu::{frames_at, press};
    let source =
        PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap()).join("Plugins/behaviors.dll");
    let output = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let tmp = project();
    let folder = tmp.0.join("Plugins");
    let manifest = tmp.0.join("project.xgc");
    let before = fs::read(&manifest).unwrap();
    missing_dependency(&folder);
    // 宿主不搜索工程目录，即使工程下有同名文件也不能据此判断依赖满足。
    fs::write(folder.join("xgc_absent_test_runtime.dll"), b"project file").unwrap();
    for tag in ["missing", "sample"] {
        if tag == "sample" {
            fs::copy(&source, folder.join("behaviors.dll")).unwrap();
        }
        for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
            let mut app = EditorApp::new(EditorState::open(&tmp.0).unwrap(), Default::default());
            app.content_open = Some(false);
            let mut frame = frames_at(w, h, std::time::Instant::now);
            for control in ["Window", "Native Plugins", "Review Pair", "Host Check"] {
                press(w, &mut frame, &mut app, control, None);
            }
            for dock in ["bottom", "side"] {
                if dock == "side" {
                    press(w, &mut frame, &mut app, "Dock Right", None);
                }
                frame(&mut app, vec![], None);
                let (screen, _) = frame(
                    &mut app,
                    vec![],
                    Some(&output.join(format!("{tag}-{dock}-{w}.png"))),
                );
                if tag == "missing" {
                    text(&screen, "Missing descriptor export");
                    text(&screen, "xgc_absent_test_runtime.dll");
                    text(&screen, "Not in System32");
                } else {
                    text(&screen, "Descriptor export found");
                    text(&screen, "KERNEL32.dll");
                    text(&screen, "In System32");
                }
                assert_eq!(fs::read(&manifest).unwrap(), before);
                assert!(app
                    .state
                    .project
                    .as_ref()
                    .unwrap()
                    .manifest()
                    .native_plugins
                    .is_empty());
            }
        }
    }
}
