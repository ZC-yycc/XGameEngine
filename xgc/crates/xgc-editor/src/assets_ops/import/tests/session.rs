use super::{super::Target, *};

fn selected(session: &Session, state: &EditorState) -> Target {
    session.view(state).unwrap().selection().unwrap()
}

fn ready(session: &mut Session, state: &EditorState, target: &Target) {
    let (tx, rx) = std::sync::mpsc::channel();
    session
        .start(state, target, move || tx.send(()).unwrap())
        .unwrap();
    rx.recv_timeout(std::time::Duration::from_secs(15)).unwrap();
}

fn import(session: &mut Session, state: &EditorState, target: &Target) {
    ready(session, state, target);
    assert!(session.poll(state).unwrap());
    assert!(!session.poll(state).unwrap());
}

#[test]
fn rescanning_identical_sources_cannot_export_the_previous_projects_preview() {
    let (_a, state) = sources();
    let (_b, other) = sources();
    let out = Scratch::new();
    let target = out.0.join("export.glb");
    let mut session = Session::default();
    session.scan(&state).unwrap();
    let fox = selected(&session, &state);
    session.include_animations(&state, &fox, false).unwrap();
    let fox = selected(&session, &state);
    session
        .set_destination(&state, &fox, target.to_str().unwrap().into())
        .unwrap();
    let all = session.view(&state).unwrap().all();
    import(&mut session, &state, &all);
    let old = selected(&session, &state);
    assert_eq!(session.view(&state).unwrap().counts.unwrap().built, 2);
    assert!(session.view(&other).is_err());
    assert!(session.export(&other, &old).is_err());
    session.scan(&other).unwrap();
    assert!(session.export(&other, &old).is_err());
    let fox = selected(&session, &other);
    let result = session.export(&other, &fox);
    assert!(
        result.is_err() && !target.exists(),
        "旧工程成品写入了上次的导出路径"
    );
    let view = session.view(&other).unwrap();
    let item = &view.items[FOX];
    assert!(item.good.is_none() && !item.skip_clips && item.destination.is_empty());
    assert!(view.counts.is_none());
}

#[test]
fn reopening_the_same_directory_invalidates_the_import_cache() {
    let (dir, state) = sources();
    let mut session = Session::default();
    session.scan(&state).unwrap();
    let all = session.view(&state).unwrap().all();
    import(&mut session, &state, &all);
    let old = selected(&session, &state);
    let reopened = EditorState::open(&dir.0).unwrap();
    session.scan(&reopened).unwrap();
    assert!(session
        .view(&reopened)
        .unwrap()
        .items
        .values()
        .all(|it| it.good.is_none()));
    assert!(session.start(&reopened, &old, || {}).is_err());
}

#[test]
fn a_removed_selection_must_not_retarget_import_selected_to_the_first_source() {
    let (dir, state) = sources();
    let mut session = Session::default();
    session.scan(&state).unwrap();
    let mat = session.view(&state).unwrap().source(MAT).unwrap();
    session.select(&state, &mat).unwrap();
    let old = selected(&session, &state);
    fs::remove_file(dir.0.join(MAT)).unwrap();
    session.scan(&state).unwrap();
    let view = session.view(&state).unwrap();
    assert!(view.scan_issue.unwrap().contains(MAT));
    assert!(view.selected.is_none() && view.selection().is_err());
    assert!(session.start(&state, &old, || {}).is_err());
    session.scan(&state).unwrap();
    assert!(session.view(&state).unwrap().selected.is_none());
}

#[test]
fn unread_results_expire_on_refresh_and_project_change_but_survive_scene_switches() {
    let (_a, mut state) = sources();
    let (_b, other) = sources();
    let mut session = Session::default();
    session.scan(&state).unwrap();
    let mat = session.view(&state).unwrap().source(MAT).unwrap();
    session.select(&state, &mat).unwrap();
    let import_mat = selected(&session, &state);
    ready(&mut session, &state, &import_mat);
    session.scan(&state).unwrap();
    assert!(!session.poll(&state).unwrap());
    assert!(session.view(&state).unwrap().items[MAT].good.is_none());
    let import_mat = selected(&session, &state);
    ready(&mut session, &state, &import_mat);
    state.open_scene("empty.json").unwrap();
    assert!(session.poll(&state).unwrap());
    let view = session.view(&state).unwrap();
    assert_eq!(view.selected, Some(MAT));
    assert_eq!(view.counts.unwrap().built, 1);
    let another = view.selection().unwrap();
    ready(&mut session, &state, &another);
    assert!(session.poll(&other).is_err());
    assert!(session.progress().is_none());
    session.scan(&other).unwrap();
    let view = session.view(&other).unwrap();
    assert!(view.counts.is_none() && view.items[MAT].good.is_none());
    assert!(!state.is_dirty() && !other.is_dirty());
}

#[test]
fn queued_cache_commands_cannot_discard_a_new_result_or_cancel_a_later_batch() {
    let (_dir, state) = sources();
    let mut session = Session::default();
    session.scan(&state).unwrap();
    let mat = session.view(&state).unwrap().source(MAT).unwrap();
    session.select(&state, &mat).unwrap();
    let target = selected(&session, &state);
    ready(&mut session, &state, &target);
    let cancel = session.view(&state).unwrap().all();
    assert!(session.poll(&state).unwrap());
    let clear = session.view(&state).unwrap().all();
    let target = selected(&session, &state);
    ready(&mut session, &state, &target);
    assert!(session.cancel(&state, &cancel).is_err());
    let accepted = session.poll(&state).unwrap();
    assert!(session.clear(&state, &clear).is_err());
    assert!(accepted);
    assert_eq!(session.view(&state).unwrap().counts.unwrap().reused, 1);
}

fn inputs(root: &Path) -> std::collections::BTreeMap<PathBuf, (std::time::SystemTime, String)> {
    xgc_asset::find_files(root, |_| true)
        .unwrap()
        .into_iter()
        .map(|path| {
            let modified = path.metadata().unwrap().modified().unwrap();
            let hash = xgc_asset::content_digest(&fs::read(&path).unwrap());
            (path, (modified, hash))
        })
        .collect()
}

#[test]
fn all_seven_sources_reuse_and_only_fox_rebuilds_without_clips() {
    let (dir, state) = sources();
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    for path in [
        "Resources/Box.glb",
        "Resources/Materials/BlueGloss.mat",
        "Resources/Materials/Concrete.mat",
        "Resources/Materials/PolishedMetal.mat",
        "Resources/Materials/RedPlastic.mat",
    ] {
        fs::copy(sample.join(path), dir.0.join(path)).unwrap();
    }
    let before = inputs(&dir.0);
    let world = state.world().world_data();
    let mut session = Session::default();
    session.scan(&state).unwrap();
    let view = session.view(&state).unwrap();
    assert_eq!(view.files.len(), 7);
    assert_eq!(view.files[0], "Resources/Box.glb");
    assert_eq!(view.files[1], FOX);
    assert_eq!(view.files.last().unwrap(), MAT);
    let fox = view.source(FOX).unwrap();
    session.select(&state, &fox).unwrap();
    for expected in [(7, 0), (0, 7)] {
        let all = session.view(&state).unwrap().all();
        ready(&mut session, &state, &all);
        assert_eq!(session.view(&state).unwrap().progress, Some((7, 7)));
        assert!(session.poll(&state).unwrap());
        let view = session.view(&state).unwrap();
        let counts = view.counts.unwrap();
        assert_eq!((counts.built, counts.reused), expected);
        assert_eq!(counts.failed + counts.discarded, 0);
        assert!(view.items[FOX]
            .good
            .as_ref()
            .unwrap()
            .info
            .iter()
            .any(|v| v == "Clips 3"));
    }
    let fox = selected(&session, &state);
    session.include_animations(&state, &fox, false).unwrap();
    assert!(session.view(&state).unwrap().items[FOX].pending());
    assert!(session.start(&state, &fox, || {}).is_err());
    let changed = selected(&session, &state);
    import(&mut session, &state, &changed);
    let view = session.view(&state).unwrap();
    let counts = view.counts.unwrap();
    assert_eq!((counts.built, counts.reused, counts.failed), (1, 0, 0));
    let artifact = view.items[FOX].good.as_ref().unwrap();
    assert!(artifact.info.iter().any(|v| v == "Clips 0"));
    assert!(decode_glb(&artifact.bytes).unwrap().animations.is_none());
    let batch = view.all();
    session.clear(&state, &batch).unwrap();
    let view = session.view(&state).unwrap();
    assert!(view.counts.is_none() && view.items.values().all(|it| it.good.is_none()));
    assert!(view.items[FOX].skip_clips);
    assert_eq!(view.selected, Some(FOX));
    assert!(!state.is_dirty() && !state.can_undo());
    assert_eq!(state.world().world_data(), world);
    assert_eq!(inputs(&dir.0), before);
}

#[test]
fn missing_buffer_keeps_preview_and_blocks_export_until_retry() {
    let (dir, state) = sources();
    let out = Scratch::new();
    let target = out.0.join("fox.glb");
    let mut session = Session::default();
    session.scan(&state).unwrap();
    let fox = selected(&session, &state);
    session
        .set_destination(&state, &fox, target.to_str().unwrap().into())
        .unwrap();
    let fox = selected(&session, &state);
    import(&mut session, &state, &fox);
    let buffer = dir.0.join(BIN);
    let bytes = fs::read(&buffer).unwrap();
    fs::remove_file(&buffer).unwrap();
    let fox = selected(&session, &state);
    import(&mut session, &state, &fox);
    let view = session.view(&state).unwrap();
    assert_eq!(view.counts.unwrap().failed, 1);
    let item = &view.items[FOX];
    assert!(item.error.as_deref().unwrap().contains(BIN));
    assert!(item
        .good
        .as_ref()
        .unwrap()
        .info
        .iter()
        .any(|v| v == "Clips 3"));
    fs::write(buffer, bytes).unwrap();
    let retry = view.selection().unwrap();
    assert!(session.export(&state, &retry).is_err());
    assert!(!target.exists());
    import(&mut session, &state, &retry);
    let view = session.view(&state).unwrap();
    assert_eq!(view.counts.unwrap().reused, 1);
    assert!(view.items[FOX].error.is_none());
    let export = view.selection().unwrap();
    session.export(&state, &export).unwrap();
    assert!(load_model(&target).unwrap() == load_model(&dir.0.join(FOX)).unwrap());
    assert!(session.export(&state, &export).is_err());
    fs::remove_file(dir.0.join(FOX)).unwrap();
    session.scan(&state).unwrap();
    let view = session.view(&state).unwrap();
    assert!(view.items[FOX].good.is_some() && view.items[FOX].error.is_some());
    let batch = view.all();
    session.clear(&state, &batch).unwrap();
    let view = session.view(&state).unwrap();
    assert!(!view.items.contains_key(FOX) && view.selected.is_none());
}

#[test]
fn export_checks_selection_destination_play_and_live_input_bytes() {
    let (dir, mut state) = sources();
    let out = Scratch::new();
    let a = out.0.join("a.mat");
    let b = out.0.join("b.mat");
    let mut session = Session::default();
    session.scan(&state).unwrap();
    let mat = session.view(&state).unwrap().source(MAT).unwrap();
    session.select(&state, &mat).unwrap();
    let mat = selected(&session, &state);
    assert!(session.include_animations(&state, &mat, false).is_err());
    import(&mut session, &state, &mat);
    let mat = selected(&session, &state);
    session
        .set_destination(&state, &mat, a.to_str().unwrap().into())
        .unwrap();
    let old = selected(&session, &state);
    session
        .set_destination(&state, &old, b.to_str().unwrap().into())
        .unwrap();
    assert!(session.export(&state, &old).is_err());
    let stale = selected(&session, &state);
    for path in [FOX, MAT] {
        let row = session.view(&state).unwrap().source(path).unwrap();
        session.select(&state, &row).unwrap();
    }
    assert!(session.export(&state, &stale).is_err());
    let current = selected(&session, &state);
    state.play(Default::default()).unwrap();
    assert!(session.export(&state, &current).is_err());
    assert!(session.start(&state, &current, || {}).is_err());
    state.stop();
    let source = dir.0.join(MAT);
    let bytes = fs::read(&source).unwrap();
    fs::write(&source, b"()").unwrap();
    assert!(session.export(&state, &current).is_err());
    assert!(!a.exists() && !b.exists());
    fs::write(&source, &bytes).unwrap();
    session.export(&state, &current).unwrap();
    assert_eq!(fs::read(b).unwrap(), bytes);
    assert!(!a.exists());
}

#[test]
fn revisiting_an_empty_import_list_never_writes_project_files() {
    let dir = static_project();
    let before = inputs(&dir.0);
    let state = EditorState::open(&dir.0).unwrap();
    let world = state.world().world_data();
    let mut session = Session::default();
    for _ in 0..2 {
        session.scan(&state).unwrap();
        let view = session.view(&state).unwrap();
        assert!(view.files.is_empty() && view.selected.is_none());
        let all = view.all();
        assert!(session.start(&state, &all, || {}).is_err());
    }
    assert_eq!(inputs(&dir.0), before);
    assert_eq!(world, state.world().world_data());
    assert!(!state.is_dirty());
    assert!(session.scan(&EditorState::demo()).is_err());
}
