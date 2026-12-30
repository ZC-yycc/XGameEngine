//! 诊断界面只解析本地回放，不执行报告中指定的程序或脚本。
use super::{text, unsaved::click, HierarchyUi, World};

#[test]
fn replay_report_open_from_log_and_recover_after_invalid_path() {
    let mut ui = HierarchyUi::new(World::new(), 1280);
    click(&mut ui, "Play Log");
    click(&mut ui, "Review Replays");
    click(&mut ui, "Load Run");
    text(&ui.frame(vec![]), "Choose a replay output folder first.");
    click(&mut ui, "Close");
    click(&mut ui, "Window");
    click(&mut ui, "Replay Review");
    text(&ui.frame(vec![]), "Load Run");
}

use super::{
    egui,
    gpu::{frames_at, press},
    visible_text, EditorApp, EditorState,
};
use crate::{app::first_frame_tests::static_project, scratch::Scratch};
use std::{
    fs,
    path::{Path, PathBuf},
    time::Instant,
};
use xgc_world::{Camera, GlobalTransform, MeshRenderer, Script, Transform};

fn project() -> Scratch {
    let project = static_project();
    let mut world = World::new();
    let camera = Transform {
        position: [0., 0., 5.],
        ..Default::default()
    };
    world.spawn((
        Camera::default(),
        camera,
        GlobalTransform::from_local(&camera),
    ));
    world.spawn((
        Transform::default(),
        GlobalTransform::default(),
        MeshRenderer {
            model: "builtin://cube".into(),
        },
        Script {
            paths: vec!["Scripts/step.lua".into()],
        },
    ));
    xgc_store::save_world(&project.0.join("showcase.json"), &world.world_data()).unwrap();
    fs::create_dir_all(project.0.join("Scripts")).unwrap();
    project
}

fn player(root: &Path, target: &Path, action: &str, images: bool) {
    let code =
        format!("local n=0\nfunction fixed_update(ctx)\n n=n+1\n if n==3 then {action} end\nend\n");
    fs::write(root.join("Scripts/step.lua"), code).unwrap();
    let input = target.with_extension("txt");
    fs::write(
        &input,
        "frames 5\nviewport 480 270\n1 D down # private-path\n1 D up\n4 D down\n5 D up\n",
    )
    .unwrap();
    let mut cmd = std::process::Command::new(std::env::var_os("XGC_PLAYER").unwrap());
    cmd.arg(root).args(["5", "--replay"]).arg(input).arg(target);
    if images {
        cmd.args(["--capture", "3"]);
    }
    let result = cmd.output().unwrap();
    assert_eq!(
        result.status.success(),
        !action.contains("error("),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
}

fn load(ui: &mut HierarchyUi<'_>, run: &Path) {
    click(ui, "Play Log");
    click(ui, "Review Replays");
    click(ui, "Player output folder");
    ui.frame(vec![egui::Event::Paste(run.display().to_string())]);
    click(ui, "Load Run");
}

#[test]
#[ignore = "需同版 XGC_PLAYER"]
fn replay_report_headless_script_and_scene_repeat() {
    let project = project();
    let tmp = Scratch::new();
    for (action, expected) in [
        ("error('private-path')", "ScriptHook"),
        ("load_scene(ctx,'missing.json')", "SceneLoad"),
    ] {
        let actual = tmp.0.join(expected);
        player(&project.0, &actual, action, false);
        let mut ui = HierarchyUi::with_state(EditorState::open(&project.0).unwrap(), 1280);
        load(&mut ui, &actual);
        let view = ui.frame(vec![]);
        text(&view, expected);
        text(&view, "First issue   3");
        click(&mut ui, "Run Prefix");
        let start = Instant::now();
        loop {
            let output = ui.frame(vec![]);
            if visible_text(&output, "CPU rerun matched through step 3").is_some() {
                break;
            }
            if start.elapsed().as_secs() > 8 {
                for item in &output.shapes {
                    if let egui::Shape::Text(t) = &item.shape {
                        eprintln!("{}", t.galley.text());
                    }
                }
                panic!("未能复现 {expected}");
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        let dir = PathBuf::from(click(&mut ui, "Copy Folder").platform_output.copied_text);
        let prefix = fs::read_to_string(dir.join("input.txt")).unwrap();
        assert_eq!(prefix, "frames 3\nviewport 480 270\n1 D down\n1 D up\n");
        let report = fs::read_to_string(dir.join("case.json")).unwrap();
        assert!(
            !report.contains("private-path")
                && !report.contains("Users")
                && !report.contains(".lua")
        );
        assert!(report.contains(expected));
        let repeated = fs::read_to_string(dir.join("result/report.json")).unwrap();
        eprintln!("{expected}: {}", repeated.replace('\n', " "));
        assert!(!ui.app.state.is_dirty());
    }
}

#[test]
#[ignore = "需 GPU、同版 XGC_PLAYER 与 XGC_WINDOWS_OUTPUT"]
fn replay_report_first_divergence_three_sizes() {
    let project = project();
    let tmp = Scratch::new();
    let root = &project.0;
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    let actual = tmp.0.join("run");
    let reference = tmp.0.join("reference");
    player(root, &reference, "set_pos(ctx,-1,0,0)", true);
    player(root, &actual, "set_pos(ctx,1,0,0)", true);
    for (folder, label) in [(&actual, "actual"), (&reference, "base")] {
        for name in ["trace.txt", "report.json", "frame-3.png", "poses.txt"] {
            fs::copy(folder.join(name), out.join(format!("{label}-{name}"))).unwrap();
        }
    }
    let original = fs::read(actual.join("trace.txt")).unwrap();
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let mut app = EditorApp::new(EditorState::open(root).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        macro_rules! clicks{($($label:expr),*)=>{$(press(width,&mut frame,&mut app,$label,None);)*}}
        clicks!("Play Log");
        press(
            width,
            &mut frame,
            &mut app,
            "Review Replays",
            Some(&shot("log")),
        );
        for (hint, path) in [
            ("Player output folder", &actual),
            ("Reference folder (optional)", &reference),
        ] {
            clicks!(hint);
            frame(
                &mut app,
                vec![egui::Event::Paste(path.display().to_string())],
                None,
            );
        }
        clicks!("Load Run");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("difference")));
        text(&screen, "Diverged at step 3");
        text(&screen, "Transforms");
        text(&screen, "First image change   3");
        text(&screen, "Reference folder");
        text(&screen, "PNG files differ");
        clicks!("Previous");
        text(&frame(&mut app, vec![], Some(&shot("before"))).0, "Step 2");
        clicks!("First image change   3", "Dock Right");
        press(
            width,
            &mut frame,
            &mut app,
            "Maximize",
            Some(&shot("right")),
        );
        press(width, &mut frame, &mut app, "Restore", Some(&shot("max")));
        clicks!("Close", "Window", "Replay Review");
        fs::write(actual.join("trace.txt"), "damaged").unwrap();
        clicks!("Load Run");
        let failed = frame(&mut app, vec![], Some(&shot("conflict"))).0;
        text(
            &failed,
            "Showing the previous run. Load the folders to update.",
        );
        text(&failed, "Diverged at step 3");
        fs::write(actual.join("trace.txt"), &original).unwrap();
        clicks!("Load Run", "Export Case");
        text(
            &frame(&mut app, vec![], Some(&shot("export"))).0,
            "Saved a local reproduction",
        );
        assert_eq!(before, app.state.world().world_data());
        assert!(!app.state.is_dirty());
    }
}
