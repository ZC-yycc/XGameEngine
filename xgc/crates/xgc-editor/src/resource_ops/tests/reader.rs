//! 从真实脚本槽位进入预览。源码允许检查与复制，不能在阅读时改写文件或挂载。
use super::*;

#[test]
fn script_reader_source_offsets_follow_the_lua_diagnostic_for_mixed_newlines() {
    let tmp = script_project(&[START]);
    let file = tmp.0.join(START);
    let source = "-- à\r-- 窗口\n\r-- last\r\nlocal =";
    fs::write(&file, source).unwrap();
    let script = ScriptPreview::read(START, &file).unwrap();
    let line = script.error.as_ref().unwrap().span.as_ref().unwrap().line as usize;
    assert_eq!(line, 4);
    assert_eq!(script.lines.get(line - 1).copied(), source.find("local ="));
    assert_eq!(script.source, source);
}

const SLOT: Binding = Binding::Script(Some(0));
const MID: Binding = Binding::Script(Some(1));
const JUMPER: &str = "Scripts/Jumper.lua";

fn snapshot(root: &Path) -> BTreeMap<std::path::PathBuf, (std::time::SystemTime, Vec<u8>)> {
    xgc_asset::find_files(root, |_| true)
        .unwrap()
        .into_iter()
        .map(|p| {
            let date = fs::metadata(&p).unwrap().modified().unwrap();
            let bytes = fs::read(&p).unwrap();
            (p, (date, bytes))
        })
        .collect()
}

#[test]
fn script_reader_late_syntax_error_fits_in_the_initial_preview_without_any_write() {
    let tmp = script_project(&[SPIN]);
    let path = "Scripts/bad.lua";
    fs::write(
        tmp.0.join(path),
        format!("{}local =", "-- 说明\r\n".repeat(59)),
    )
    .unwrap();
    let before = snapshot(&tmp.0);
    let mut state = open(&tmp, SPINNER);
    let (picker, library) = select(&mut state, SLOT, path);
    let selection = picker.selection(&state).unwrap();
    assert!(!selection.ready());
    let script = selection.script_preview().unwrap();
    assert_eq!(script.error_line(), Some(60));
    assert_eq!(script.preview_lines(5), 56..61);
    assert_eq!(script.line(60), Some("local ="));
    assert_eq!(script.line(0), None);
    assert_eq!(script.line(61), None);
    assert!(picker.apply(&mut state, &library).is_err());
    picker.cancel(&mut state).unwrap();
    assert_eq!(before, snapshot(&tmp.0));
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn script_reader_long_line_and_recheck_stay_read_only() {
    let tmp = script_project(&[START]);
    let source = format!(
        "error('do not run')\r\n{}-- {}SAPPHIRE\r\n-- between\r\n-- sapphire tail",
        "-- line\r\n".repeat(1100),
        "相机・Fox 탑 ".repeat(75)
    );
    let file = tmp.0.join(START);
    fs::write(&file, &source).unwrap();
    let mut state = open(&tmp, SPINNER);
    let before = state.world().world_data();
    let (picker, library) = select(&mut state, SLOT, START);
    let script = picker.selection(&state).unwrap().script_preview().unwrap();
    assert!(script.error.is_none());
    let original = script.source.as_ptr();
    let handle = picker.expand_source(&mut state).unwrap();
    let mut view = handle.view(&mut state).unwrap();
    assert_eq!(view.path(), START);
    assert_eq!(view.script().source.as_ptr(), original);
    assert_eq!(view.script().source, source);
    view.find("sapphire");
    assert_eq!(view.hits().len(), 2);
    for (direction, ordinal, line, matched) in [
        (None, 1, 1102, "SAPPHIRE"),
        (Some(false), 2, 1104, "sapphire"),
        (Some(true), 1, 1102, "SAPPHIRE"),
        (Some(true), 2, 1104, "sapphire"),
        (Some(false), 1, 1102, "SAPPHIRE"),
    ] {
        if let Some(back) = direction {
            assert!(view.step(back));
        }
        let (n, hit) = view.current().unwrap();
        assert_eq!((n, hit.line), (ordinal, line));
        assert_eq!(&view.script().source[hit.bytes.clone()], matched);
        assert_eq!(view.reveal_byte(), source.find(matched));
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), source);
    fs::write(&file, format!("{}local =", "-- comment\r\n".repeat(240))).unwrap();
    let files = state.browser_assets().files;
    let refreshed = handle
        .refresh(&mut state, &library, &files)
        .unwrap()
        .unwrap();
    assert!(handle.view(&mut state).is_err() && handle.back(&mut state).is_err());
    assert!(handle.refresh(&mut state, &library, &files).is_err());
    let view = refreshed.view(&mut state).unwrap();
    assert!(view.query().is_empty() && view.current().is_none());
    assert_eq!(view.script().error_line(), Some(241));
    assert_eq!(
        &view.script().source[view.reveal_byte().unwrap()..],
        "local ="
    );
    refreshed.back(&mut state).unwrap();
    assert!(picker.apply(&mut state, &library).is_err());
    fs::write(&file, &source).unwrap();
    picker.refresh(&mut state, &library, &files).unwrap();
    assert!(picker.selection(&state).unwrap().ready());
    picker.cancel(&mut state).unwrap();
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo() && !state.is_playing());
}

#[test]
fn script_reader_rejects_hidden_controls_and_stale_window_actions() {
    let tmp = script_project(&[START, END]);
    let mut state = open(&tmp, SPINNER);
    let (picker, library) = select(&mut state, SLOT, JUMPER);
    let handle = picker.expand_source(&mut state).unwrap();
    let selection = picker.selection(&state).unwrap();
    assert!(!selection.ready() && selection.blocked(&state).is_some());
    assert!(picker.apply(&mut state, &library).is_err());
    assert!(picker.clear(&mut state).is_err());
    assert!(picker.choose(&mut state, &library, END).is_err());
    assert!(picker.expand_source(&mut state).is_err());
    assert!(picker.search(&mut state, "other").is_err());
    assert!(picker.find_broken(&mut state).is_err());
    assert_eq!(handle.view(&mut state).unwrap().path(), JUMPER);
    handle.back(&mut state).unwrap();
    let next = picker.expand_source(&mut state).unwrap();
    assert!(handle.back(&mut state).is_err());
    assert_eq!(next.view(&mut state).unwrap().path(), JUMPER);
    picker.cancel(&mut state).unwrap();
    assert!(next.view(&mut state).is_err());
    let (picker, _) = select(&mut state, SLOT, JUMPER);
    let reopened = picker.expand_source(&mut state).unwrap();
    assert!(next.back(&mut state).is_err());
    assert_eq!(mounts(&state), [START, END]);
    state.open_scene("empty.json").unwrap();
    assert!(reopened.view(&mut state).is_err());
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn script_reader_maps_case_expansions_and_cycles_matching_lines_after_hiding() {
    let tmp = script_project(&[START]);
    let source = "-- İK 窗口 π π\n-- π\n-- π\n";
    fs::write(tmp.0.join(START), source).unwrap();
    let mut state = open(&tmp, SPINNER);
    let (picker, _) = select(&mut state, SLOT, START);
    let first = picker.expand_source(&mut state).unwrap();
    let mut view = first.view(&mut state).unwrap();
    assert_eq!(view.script().line(4), Some(""));
    assert_eq!(view.script().preview_lines(0).len(), 0);
    assert_eq!(view.script().preview_lines(usize::MAX), 1..5);
    for (query, expected) in [("i", "İ"), ("\u{307}k", "İK"), ("K", "K"), ("窗口", "窗口")]
    {
        view.find(query);
        let (_, hit) = view.current().unwrap();
        assert_eq!(&source[hit.bytes.clone()], expected);
    }
    view.find("Π");
    assert_eq!(view.hits().len(), 3);
    assert_eq!(view.reveal_byte(), source.find('π'));
    for (backwards, line) in [(false, 2), (true, 1), (true, 3), (false, 1), (false, 2)] {
        assert!(view.step(backwards));
        assert_eq!(view.current().unwrap().1.line, line);
    }
    picker.hide(&mut state).unwrap();
    assert!(first.view(&mut state).is_err());
    let second = state.resource_selection().unwrap().reader().unwrap();
    let mut view = second.view(&mut state).unwrap();
    view.find("Π");
    assert_eq!(view.current().unwrap().0, 2);
    view.find("");
    assert!(view.hits().is_empty() && view.current().is_none());
    assert!(!view.step(true) && view.reveal_byte().is_none());
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn script_reader_losing_the_file_discards_the_old_source_and_can_recover() {
    let tmp = script_project(&[START]);
    let mut state = open(&tmp, SPINNER);
    let (picker, library) = select(&mut state, SLOT, END);
    let handle = picker.expand_source(&mut state).unwrap();
    let path = tmp.0.join(END);
    let saved = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();
    let (empty, files) = index(&state);
    assert!(handle
        .refresh(&mut state, &empty, &files)
        .unwrap()
        .is_none());
    let selection = picker.selection(&state).unwrap();
    assert!(selection.reader().is_none() && selection.script_preview().is_none());
    assert!(selection.preview().unwrap().is_err() && !selection.ready());
    assert!(handle.view(&mut state).is_err());
    assert!(picker.expand_source(&mut state).is_err());
    assert!(picker.apply(&mut state, &library).is_err());
    fs::write(path, saved).unwrap();
    let (library, files) = index(&state);
    picker.refresh(&mut state, &library, &files).unwrap();
    assert!(picker.selection(&state).unwrap().ready());
    assert!(picker.expand_source(&mut state).is_ok());
    assert!(handle.back(&mut state).is_err());
    picker.cancel(&mut state).unwrap();
    assert_eq!(mounts(&state), [START]);
    assert!(!state.can_undo() && !state.is_dirty());
}

#[test]
fn script_reader_disk_change_blocks_replacement_until_explicit_refresh() {
    let tmp = script_project(&[SPIN, START, END]);
    let mut state = open(&tmp, SPINNER);
    let before = state.world().world_data();
    let (picker, library) = select(&mut state, MID, START);
    picker.search(&mut state, "Jumper").unwrap();
    picker.choose(&mut state, &library, JUMPER).unwrap();
    let handle = picker.expand_source(&mut state).unwrap();
    let mut view = handle.view(&mut state).unwrap();
    view.find("missing-string");
    assert!(view.current().is_none() && !view.step(false));
    let revised = "error('not during preview')";
    fs::write(tmp.0.join(JUMPER), revised).unwrap();
    assert_ne!(view.script().source, revised);
    handle.back(&mut state).unwrap();
    let sel = picker.selection(&state).unwrap();
    assert_eq!(sel.query(), "Jumper");
    assert_eq!(sel.paths(&library), [JUMPER]);
    assert_eq!(sel.original(), Some(START));
    assert_eq!(sel.target().entity(), Some(SPINNER));
    assert_eq!(sel.slot(), MID);
    assert!(picker
        .apply(&mut state, &library)
        .is_err_and(|e| e.contains("changed")));
    assert_eq!(state.world().world_data(), before);
    assert!(!state.is_dirty() && !state.can_undo());
    let (library, files) = index(&state);
    picker.refresh(&mut state, &library, &files).unwrap();
    let updated = picker.expand_source(&mut state).unwrap();
    assert_eq!(updated.view(&mut state).unwrap().script().source, revised);
    updated.back(&mut state).unwrap();
    picker.apply(&mut state, &library).unwrap();
    assert_eq!(mounts(&state), [SPIN, JUMP, END]);
    assert!(state.undo().unwrap() && !state.can_undo());
    assert_eq!(mounts(&state), [SPIN, START, END]);
    assert!(state.redo().unwrap());
    state.save().unwrap();
    assert_eq!(
        mounts(&EditorState::open(&tmp.0).unwrap()),
        [SPIN, JUMP, END]
    );
    assert_eq!(fs::read_to_string(tmp.0.join(JUMPER)).unwrap(), revised);
}

#[test]
fn script_reader_rechecks_source_before_appending_after_syntax_failure() {
    let tmp = script_project(&[]);
    let mut state = open(&tmp, SPINNER);
    let (picker, library) = select(&mut state, Binding::Script(None), "Scripts/bad.lua");
    assert_eq!(
        picker
            .selection(&state)
            .unwrap()
            .script_preview()
            .unwrap()
            .error_line(),
        Some(2)
    );
    assert!(picker.apply(&mut state, &library).is_err());
    picker.choose(&mut state, &library, START).unwrap();
    let reader = picker.expand_source(&mut state).unwrap();
    let view = reader.view(&mut state).unwrap();
    assert!(view.script().error.is_none());
    assert_eq!(view.script().source, "error('preview must not execute')");
    reader.back(&mut state).unwrap();
    fs::write(tmp.0.join(START), "return 4").unwrap();
    assert!(picker.apply(&mut state, &library).is_err());
    assert!(mounts(&state).is_empty() && !state.can_undo() && !state.is_dirty());
    let files = state.browser_assets().files;
    picker.refresh(&mut state, &library, &files).unwrap();
    picker.apply(&mut state, &library).unwrap();
    assert_eq!(mounts(&state), [START]);
    assert!(!tmp.0.join("Scripts/start.lua.meta").exists());
    assert!(state.undo().unwrap() && !state.can_undo());
    assert!(mounts(&state).is_empty());
}

#[test]
fn script_reader_same_name_uses_the_indexed_path_and_rejects_duplicate_ids() {
    let tmp = script_project(&["Spinner.lua"]);
    let manifest = tmp.0.join("project.xgc");
    let mut data = xgc_store::load_project(&manifest).unwrap();
    data.search_paths = vec!["Library".into(), "Scripts".into()];
    xgc_store::save_project(&manifest, &data).unwrap();
    let mut state = open(&tmp, SPINNER);
    let (picker, library) = select(&mut state, SLOT, "Spinner.lua");
    let sel = picker.selection(&state).unwrap();
    assert_eq!(sel.path(), Some("Scripts/Spinner.lua"));
    assert_eq!(sel.usages().len(), 1);
    picker.apply(&mut state, &library).unwrap();
    assert!(!state.is_dirty() && !state.can_undo());
    let (picker, _) = select(&mut state, SLOT, "Spinner.lua");
    fs::create_dir(tmp.0.join("Library")).unwrap();
    let new = "Library/Spinner.lua";
    fs::write(tmp.0.join(new), "return 3").unwrap();
    fs::copy(
        tmp.0.join("Scripts/Jumper.lua.meta"),
        tmp.0.join("Scripts/start.lua.meta"),
    )
    .unwrap();
    let (library, files) = index(&state);
    picker.refresh(&mut state, &library, &files).unwrap();
    let previous = picker.selection(&state).unwrap();
    assert_eq!(previous.path(), Some("Scripts/Spinner.lua"));
    assert!(previous.usages().is_empty());
    picker.choose(&mut state, &library, "Spinner.lua").unwrap();
    assert_eq!(picker.selection(&state).unwrap().usages().len(), 1);
    let reader = picker.expand_source(&mut state).unwrap();
    let view = reader.view(&mut state).unwrap();
    assert_eq!(view.path(), new);
    assert_eq!(view.script().source, "return 3");
    reader.back(&mut state).unwrap();
    picker.choose(&mut state, &library, JUMPER).unwrap();
    assert!(picker
        .selection(&state)
        .unwrap()
        .candidate()
        .unwrap()
        .identity()
        .is_err());
    assert!(picker.apply(&mut state, &library).is_err());
    assert_eq!(mounts(&state), ["Spinner.lua"]);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT，只读 XGame 的 Main Camera 脚本"]
fn script_reader_xgame_camera_follow_preserves_the_second_match() {
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let disk = snapshot(&root);
    let id = EntityId::from_raw(35);
    let mut state = EditorState::load(&root, false).unwrap();
    state.select(Some(id));
    let before = state.world().world_data();
    let reference = SLOT.current(&state, id).unwrap().to_owned();
    let (picker, _) = select(&mut state, SLOT, &reference);
    let handle = picker.expand_source(&mut state).unwrap();
    let mut view = handle.view(&mut state).unwrap();
    assert_eq!(view.path(), "Scripts/CameraFollow.lua");
    assert_eq!(
        view.script().source.as_bytes(),
        fs::read(root.join(view.path())).unwrap()
    );
    assert!(view.script().error.is_none());
    view.find("TARGET_NAME");
    assert_eq!(view.hits().len(), 2);
    for (hit, line, code) in [
        (&view.hits()[0], 15, "local TARGET_NAME = \"Fox\""),
        (
            &view.hits()[1],
            20,
            "    local target = entity_id(ctx, TARGET_NAME)",
        ),
    ] {
        assert_eq!(hit.line, line);
        assert_eq!(view.script().line(line), Some(code));
        assert_eq!(&view.script().source[hit.bytes.clone()], "TARGET_NAME");
        eprintln!("Camera #{id} line {line} bytes {:?}", hit.bytes);
    }
    assert!(view.step(false));
    let anchor = view.reveal_byte().unwrap();
    picker.hide(&mut state).unwrap();
    let restored = picker.selection(&state).unwrap().reader().unwrap();
    let view = restored.view(&mut state).unwrap();
    assert_eq!(view.query(), "TARGET_NAME");
    assert_eq!(view.current().unwrap().1.line, 20);
    assert_eq!(view.reveal_byte(), Some(anchor));
    restored.back(&mut state).unwrap();
    assert_eq!(
        picker.selection(&state).unwrap().original(),
        Some(reference.as_str())
    );
    picker.cancel(&mut state).unwrap();
    assert_eq!(state.world().world_data(), before);
    assert!(snapshot(&root) == disk);
    assert!(!state.is_dirty() && !state.can_undo() && !state.is_playing());
}

#[test]
#[ignore = "需要 XGC_SAVE_PROJECT，在独立副本写回脚本列表"]
fn script_reader_xgame_replace_reopen_and_locate_bouncer() {
    let source = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let disk = snapshot(&source);
    let tmp = Scratch::new();
    let target = tmp.0.join("脚本 试作");
    let mut state = EditorState::load(&source, false).unwrap();
    state.save_project_as(&target).unwrap();
    state.select(Some(SPINNER));
    let mid = "Scripts/A_Mid.lua";
    let tail = "Scripts/B_Tail.lua";
    let bad = "Scripts/C_Bad.lua";
    fs::write(target.join(mid), "function start(ctx) end").unwrap();
    fs::write(
        target.join(tail),
        "function start(ctx) set_pos(ctx, 2, 1, 0) end",
    )
    .unwrap();
    fs::write(
        target.join(bad),
        "-- 只编译，不执行\nfunction start(ctx)\n    local = 1\nend",
    )
    .unwrap();
    assert_eq!(mounts(&state), [SPIN]);
    let scene = target.join("scenes/showcase.json");
    let saved = fs::read(&scene).unwrap();
    for path in [mid, tail] {
        let (add, lib) = select(&mut state, Binding::Script(None), path);
        add.apply(&mut state, &lib).unwrap();
    }
    assert_eq!(mounts(&state), [SPIN, mid, tail]);
    let (picker, library) = select(&mut state, MID, mid);
    picker.choose(&mut state, &library, bad).unwrap();
    let handle = picker.expand_source(&mut state).unwrap();
    let view = handle.view(&mut state).unwrap();
    assert_eq!(view.script().error_line(), Some(3));
    assert!(view.script().source[view.reveal_byte().unwrap()..].contains("local = 1"));
    handle.back(&mut state).unwrap();
    assert!(picker.apply(&mut state, &library).is_err());
    assert_eq!(mounts(&state), [SPIN, mid, tail]);
    let other = "Scripts/Components/Spinner.lua";
    picker.choose(&mut state, &library, other).unwrap();
    assert_eq!(picker.selection(&state).unwrap().path(), Some(other));
    picker.search(&mut state, "Jumper").unwrap();
    assert_eq!(picker.selection(&state).unwrap().paths(&library), [JUMPER]);
    picker.choose(&mut state, &library, JUMPER).unwrap();
    picker.apply(&mut state, &library).unwrap();
    assert_eq!(mounts(&state), [SPIN, JUMP, tail]);
    assert!(state.undo().unwrap());
    assert_eq!(mounts(&state), [SPIN, mid, tail]);
    assert!(state.redo().unwrap());
    assert_eq!(fs::read(&scene).unwrap(), saved);
    fs::remove_file(target.join(bad)).unwrap();
    state.save().unwrap();
    let mut state = EditorState::open(&target).unwrap();
    assert_eq!(mounts(&state), [SPIN, JUMP, tail]);
    state.select(Some(SPINNER));
    let (picker, _) = select(&mut state, MID, JUMP);
    let sel = picker.selection(&state).unwrap();
    assert!(sel.report().errors.is_empty());
    assert!(sel.report().rows(None).is_empty());
    let bouncer = EntityId::from_raw(17);
    let row = sel
        .usages()
        .iter()
        .find(|r| {
            r.entity == bouncer
                && r.slot == SLOT
                && r.source == "scenes/showcase.json"
                && r.name == "Bouncer"
        })
        .unwrap()
        .clone();
    assert!(matches!(
        state.locate_resource(&row),
        Ok(selection::Visit::Located)
    ));
    assert_eq!(state.selected(), Some(bouncer));
    assert!(!state.is_dirty() && !state.is_playing());
    assert!(snapshot(&source) == disk);
    eprintln!("Spinner #16 paths[1] = {JUMP}, Bouncer #17 paths[0], no broken scripts");
}

#[test]
fn script_reader_rejects_inactive_refresh_after_the_file_changes() {
    let tmp = script_project(&[SPIN]);
    let mut state = open(&tmp, SPINNER);
    let (picker, library) = select(&mut state, SLOT, START);
    let files = state.browser_assets().files;
    let old = picker.expand_source(&mut state).unwrap();
    old.view(&mut state).unwrap().find("preview");
    picker.hide(&mut state).unwrap();
    let current = picker.selection(&state).unwrap().reader().unwrap();
    fs::write(tmp.0.join(START), "return 4").unwrap();
    // 先前排队的预览刷新不代表作者已在阅读器确认新的磁盘内容。
    assert!(old.refresh(&mut state, &library, &files).is_err());
    let result = picker.refresh(&mut state, &library, &files);
    assert!(result.is_err(), "后台刷新覆盖了阅读中的脚本");
    let view = current.view(&mut state).unwrap();
    assert_eq!(view.query(), "preview");
    assert!(view.script().source.contains("preview"));
    current.back(&mut state).unwrap();
    assert!(picker.apply(&mut state, &library).is_err());
    assert!(!state.can_undo() && !state.is_dirty());
}
