//! 导出验证直接调用后台任务，未创建窗口。安装目录来自本次构建的 CLI 与游戏模板。
use super::{Action, Export, Outcome};
use crate::{fixtures::static_project, scratch::Scratch, EditorState};
use std::{
    fs,
    time::{Duration, Instant},
};

#[test]
fn profile_saves_only_its_file_and_rejects_another_session_or_disk_edit() {
    let root = static_project();
    let game = root.0.join("project.xgc");
    let before = fs::read(&game).unwrap();
    let file = root.0.join("export.windows.json");
    let state = EditorState::open(&root.0).unwrap();
    let other = EditorState::open(&root.0).unwrap();
    let mut panel = Export::open(&state).unwrap();
    panel.edit_profile();
    panel.draft.as_mut().unwrap().scene = Some("empty.json".into());
    assert!(panel.save(&other).is_err() && panel.dirty());
    assert!(!file.exists());
    panel.save(&state).unwrap();
    assert_eq!(
        panel.preview.as_ref().unwrap().as_ref().unwrap().startup,
        "empty.json"
    );
    assert_eq!(fs::read(&game).unwrap(), before);
    let good = fs::read(&file).unwrap();
    panel.edit_profile();
    panel.draft.as_mut().unwrap().output = Some("..".into());
    assert!(panel.save(&state).is_err());
    assert_eq!(fs::read(&file).unwrap(), good);
    panel.draft.as_mut().unwrap().output = Some("Output".into());
    fs::write(&file, b"{}").unwrap();
    assert!(panel.save(&state).is_err() && panel.dirty());
    assert_eq!(fs::read(&file).unwrap(), b"{}");
}

#[test]
fn profile_cannot_run_from_another_project_or_while_unsaved() {
    let root = static_project();
    let mut state = EditorState::open(&root.0).unwrap();
    let another = EditorState::open(&root.0).unwrap();
    let mut panel = Export::open(&state).unwrap();
    let rejected = |s: &EditorState, p: &mut Export, pending| {
        let error = p
            .start(s, Action::Build, Default::default(), pending)
            .unwrap_err();
        assert!(!p.running());
        error
    };
    assert!(rejected(&another, &mut panel, None).contains("Project changed"));
    assert_eq!(
        rejected(&state, &mut panel, Some("Scene order")),
        "Scene order"
    );
    panel.edit_profile();
    assert!(rejected(&state, &mut panel, None).contains("save"));
    panel.draft = None;
    state.spawn_entity("draft").unwrap();
    assert!(rejected(&state, &mut panel, None).contains("save"));
    assert!(state.undo().unwrap());
    fs::write(root.0.join("export.windows.json"), b"{}").unwrap();
    assert!(rejected(&state, &mut panel, None).contains("Profile changed"));
}

fn finish<'a>(panel: &'a mut Export, state: &EditorState, action: Action) -> &'a Outcome {
    panel
        .start(state, action, Default::default(), None)
        .unwrap();
    assert!(panel.running());
    assert!(panel
        .start(state, Action::Check, Default::default(), None)
        .is_err());
    let start = Instant::now();
    while panel.running() {
        assert!(start.elapsed() < Duration::from_secs(120));
        std::thread::sleep(Duration::from_millis(20));
        panel.poll();
    }
    panel
        .result
        .as_ref()
        .unwrap_or_else(|| panic!("{:?}", panel.message))
}

#[test]
#[ignore = "需要同次构建的 XGC_PLAYER、xgc.exe 和 xgc-game.exe，使用临时成品目录"]
fn hidden_export_rechecks_real_output_and_keeps_the_last_good_package() {
    let tmp = Scratch::new();
    let root = tmp.0.join("Source");
    xgc_store::ProjectSession::create(&root, "main", EditorState::demo().world(), &[]).unwrap();
    let state = EditorState::open(&root).unwrap();
    let mut panel = Export::open(&state).unwrap();
    panel.edit_profile();
    let profile = panel.draft.as_mut().unwrap();
    profile.name = Some("Orbit".into());
    profile.output = Some("Build".into());
    panel.save(&state).unwrap();
    let dir = tmp.0.join("Once");
    panel.path = dir.to_str().unwrap().to_owned();
    assert!(finish(&mut panel, &state, Action::Check).ok);
    assert!(!dir.exists() && !panel.path.is_empty());
    let report = finish(&mut panel, &state, Action::Build);
    assert!(report.ok, "{}", report.log);
    assert!(report.report.is_some() && report.path.is_some());
    assert!(panel.path.is_empty());
    assert!(!tmp.0.join("Build").exists());
    let snapshot = || {
        let exe = dir.join("Orbit.exe");
        let pak = dir.join("Orbit.xgpak");
        let archive = xgc_asset::game::Archive::open(&pak, None).unwrap();
        (
            fs::read(exe).unwrap(),
            fs::read(pak).unwrap(),
            archive.verify(None, |_| None).unwrap().manifest.signature,
        )
    };
    let original = snapshot();
    let input = root.join("input.ron");
    let bytes = fs::read(&input).unwrap();
    fs::write(&input, b"InputMap(").unwrap();
    panel.path = dir.to_str().unwrap().to_owned();
    let failure = finish(&mut panel, &state, Action::Build);
    assert!(
        !failure.ok
            && failure
                .progress
                .audit
                .issues
                .iter()
                .any(|(code, _)| code == "input.parse")
    );
    assert!(failure.path.is_none() && failure.report.is_none());
    assert_eq!(panel.path, dir.to_str().unwrap());
    assert!(snapshot() == original);
    fs::write(input, bytes).unwrap();
    panel.edit_profile();
    panel.draft.as_mut().unwrap().version = Some("2.1.0".into());
    panel.save(&state).unwrap();
    let report = finish(&mut panel, &state, Action::Build);
    assert!(report.ok, "{}", report.log);
    assert!(report.report.as_ref().unwrap().previous.is_some());
    let next = snapshot();
    assert!(original.0 != next.0 && original.2 == next.2);
    assert!(panel.path.is_empty());
}

#[test]
#[ignore = "需要同次构建的 XGC_PLAYER 和 xgc.exe，使用临时工程"]
fn missing_reference_can_only_locate_the_reviewed_field() {
    let tmp = Scratch::new();
    let root = tmp.0.join("Source");
    xgc_store::ProjectSession::create(&root, "board", EditorState::demo().world(), &[]).unwrap();
    let scene = root.join("scenes/board.json");
    let data = fs::read_to_string(&scene).unwrap();
    let broken = data.replacen("builtin://quad", "Models/Absent.glb", 1);
    assert_ne!(broken, data);
    fs::write(&scene, &broken).unwrap();
    let state = EditorState::open(&root).unwrap();
    let mut panel = Export::open(&state).unwrap();
    let result = finish(&mut panel, &state, Action::Check);
    assert!(!result.ok);
    let site = result
        .progress
        .audit
        .references
        .iter()
        .find(|r| r.value == "Models/Absent.glb")
        .unwrap();
    assert_eq!(state.checked_usage(site).unwrap().entity.raw(), 1);
    fs::write(&scene, &data).unwrap();
    let repaired = EditorState::open(&root).unwrap();
    assert!(repaired.checked_usage(site).is_err());
    assert_eq!(fs::read_to_string(&scene).unwrap(), data);
}
