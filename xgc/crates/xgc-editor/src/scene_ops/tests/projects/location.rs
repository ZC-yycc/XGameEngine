//! 同名项目的实际位置和最近记录必须来自同一次打开。
use super::*;

#[test]
fn project_location_restored_source_keeps_its_pin_after_relocation() {
    let tmp = Scratch::new();
    let file = tmp.0.join("recent.txt");
    let mut history = RecentProjects::at(file.clone());
    let old = tmp.0.join("原址");
    let moved = tmp.0.join("迁入");
    create(&old, Template::Empty);
    history.remember(&old, None).unwrap();
    history.set_pinned(&old, true).unwrap();
    fs::rename(&old, &moved).unwrap();
    let mut form = ProjectForm::new(&history);
    form.recent.locate(&old).unwrap();
    form.mode(true, Some(old.clone()));
    form.drop_path(&moved.join("project.xgc"));
    form.refresh();
    let request = form.submit(form.request().unwrap()).unwrap();
    let mut state = EditorState::default();
    request.open_clean(&mut state).unwrap();
    let before = fs::read(&file).unwrap();
    create(&old, Template::Empty);
    assert!(
        state.remember_project(&mut history).is_err(),
        "A restored project lost its pin to the relocation"
    );
    assert_eq!(fs::read(&file).unwrap(), before);
    assert!(history.is_pinned(&old) && !history.is_pinned(&moved));
}

#[test]
fn project_location_replaced_game_cannot_be_remembered_as_the_open_one() {
    let tmp = Scratch::new();
    let file = tmp.0.join("recent.txt");
    let mut history = RecentProjects::at(file.clone());
    let root = tmp.0.join("同名");
    let mut state = create(&root, Template::Empty);
    state.spawn_entity("留在草稿").unwrap();
    let draft = state.world().world_data();
    fs::rename(&root, tmp.0.join("已移出")).unwrap();
    create(&root, Template::Empty);
    assert!(
        state.remember_project(&mut history).is_err(),
        "A new game at the old path was added to Recent Projects"
    );
    assert!(history.roots().is_empty() && !file.exists());
    assert_eq!(state.world().world_data(), draft);
    assert!(state.is_dirty() && state.can_undo());
}

#[test]
fn project_location_clicked_alias_is_replaced_without_retelling_the_open_path() {
    let tmp = Scratch::new();
    let file = tmp.0.join("recent.txt");
    let mut history = RecentProjects::at(file.clone());
    let [a, b] = ["作品甲", "作品乙"].map(|branch| {
        let parent = tmp.0.join(branch);
        fs::create_dir(&parent).unwrap();
        let root = parent.join("同名");
        create(&root, Template::Empty);
        root
    });
    let alias = b.join("..").join("同名");
    history.remember(&a, None).unwrap();
    history.remember(&alias, None).unwrap();
    history.set_pinned(&alias, true).unwrap();
    let mut list = List::default();
    list.load(&history);
    let mut state = EditorState::open(&a).unwrap();
    list.open(alias.clone())
        .unwrap()
        .open_clean(&mut state)
        .unwrap();
    state.remember_project(&mut history).unwrap();
    let saved = RecentProjects::at(file);
    assert_eq!(
        saved.roots().len(),
        2,
        "The clicked alias survived a successful open"
    );
    assert!(saved.is_pinned(&b) && !saved.is_pinned(&alias));
    assert_eq!(saved.roots(), [b, a]);
}

fn long_siblings(tmp: &Scratch) -> [std::path::PathBuf; 2] {
    ["作品甲", "作品乙"].map(|branch| {
        let parent = tmp
            .0
            .join("共同的制作目录".repeat(7))
            .join(branch)
            .join("共用的关卡制作子目录".repeat(3));
        fs::create_dir_all(&parent).unwrap();
        let root = parent.join("跳台 试作 1440");
        create(&root, Template::Empty);
        root
    })
}

fn width(font: &mut xgc_render::FontAtlas, text: &str) -> f32 {
    font.layout(text, 16., [0.; 2], [4096., 32.], None, "left", "top", false)
        .into_iter()
        .map(|g| g.x + g.width)
        .fold(0., f32::max)
}

#[test]
fn project_location_disambiguates_common_parents_before_and_after_reopening() {
    let tmp = Scratch::new();
    let [first, second] = long_siblings(&tmp);
    let list = tmp.0.join("recent.txt");
    let mut history = RecentProjects::at(list.clone());
    for root in [&first, &second] {
        history.remember(root, None).unwrap();
    }
    let first_files = || ["project.xgc", MAIN].map(|file| fs::read(first.join(file)).unwrap());
    let untouched = first_files();
    let mut state = EditorState::open(&first).unwrap();
    let mut recent = List::default();
    let mut history = RecentProjects::at(list.clone());
    recent.load(&history);
    let mut font = xgc_render::FontAtlas::load().unwrap();
    let visible: Vec<_> = recent.matching("  作品乙 ").collect();
    assert_eq!(visible.len(), 1);
    let target = visible[0].root().to_owned();
    for available in [240., 300., 400.] {
        let labels: Vec<_> = recent
            .matching("")
            .map(|row| row.label(&recent, |s| width(&mut font, s) <= available))
            .collect();
        assert_eq!(labels.len(), 2);
        for (label, branch) in labels.iter().zip(["作品乙", "作品甲"]) {
            assert!(
                width(&mut font, label) <= available && label.contains(branch),
                "{label} {available}"
            );
            assert!(label.ends_with("跳台 试作 1440"));
            assert_eq!(label.matches("跳台 试作 1440").count(), 1);
        }
    }
    recent.open(target).unwrap().open_clean(&mut state).unwrap();
    state.remember_project(&mut history).unwrap();
    let location = state.project_location().unwrap();
    assert!(location
        .label(&recent, |s| width(&mut font, s) <= 240.)
        .contains("作品乙"));
    assert_eq!(
        Path::new(location.folder()).canonicalize().unwrap(),
        second.canonicalize().unwrap()
    );
    assert!(state.window_title().ends_with(location.folder()));
    let id = state.spawn_entity("只改乙").unwrap();
    state.save().unwrap();
    let mut recent = List::default();
    recent.load(&RecentProjects::at(list));
    recent
        .open(second.clone())
        .unwrap()
        .open_clean(&mut state)
        .unwrap();
    assert!(state.world().key(id).is_some());
    assert_eq!(first_files(), untouched);
    assert!(EditorState::open(&first).unwrap().entities().is_empty());
    eprintln!("recent folders=2 widths=240/300/400 edited=乙 original=unchanged");
}

#[test]
fn project_location_single_long_folder_and_version_suffix_use_measured_widths() {
    let tmp = Scratch::new();
    let [first, _] = long_siblings(&tmp);
    let root = first
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("跳台 试作 1440");
    let mut font = xgc_render::FontAtlas::load().unwrap();
    let state = create(&root, Template::Empty);
    let recent = List::default();
    let location = state.project_location().unwrap();
    let suffix = Path::new("作品甲").join("跳台 试作 1440");
    for limit in [240., 300., 400.] {
        let label = location.label(&recent, |s| width(&mut font, s) <= limit);
        assert!(Path::new(&label).ends_with(&suffix), "{label}");
        assert_eq!(label.matches("跳台 试作 1440").count(), 1);
    }
    let name = format!("{}-B2026", "跳台完整版".repeat(12));
    let long = tmp.0.join(&name);
    let mut state = create(&long, Template::Empty);
    let location = state.project_location().unwrap();
    assert_eq!(location.name(), name);
    assert!(state.window_title().contains(&name));
    for limit in [120., 240., 360.] {
        let label = location.label(&recent, |s| width(&mut font, s) <= limit);
        assert!(
            label.starts_with('…')
                && label.ends_with("-B2026")
                && width(&mut font, &label) <= limit,
            "{label}"
        );
    }
    assert!(location.label(&recent, |_| false).is_empty());
    let folder = location.folder().to_owned();
    let id = state.spawn_entity("留在原目录").unwrap();
    state.save().unwrap();
    assert_eq!(
        Path::new(&folder).canonicalize().unwrap(),
        long.canonicalize().unwrap()
    );
    assert!(EditorState::open(&long).unwrap().world().key(id).is_some());
}

#[cfg(windows)]
#[test]
fn project_location_export_uses_verified_source_and_rejects_a_previous_session() {
    use crate::build_ops::Export;
    let tmp = Scratch::new();
    let [a, b] = long_siblings(&tmp);
    let mut history = RecentProjects::default();
    history.remember(&a, None).unwrap();
    history.remember(&b, None).unwrap();
    let mut recent = List::default();
    recent.load(&history);
    let mut state = EditorState::open(&a).unwrap();
    let earlier = Export::open(&state).unwrap();
    let before = fs::read(b.join("project.xgc")).unwrap();
    recent
        .open(b.clone())
        .unwrap()
        .open_clean(&mut state)
        .unwrap();
    assert!(earlier.source(&state).is_err());
    let export = Export::open(&state).unwrap();
    let source = export.source(&state).unwrap();
    assert!(std::ptr::eq(source, state.project_location().unwrap()));
    assert!(source
        .label(&recent, |s| s.chars().count() <= 32)
        .contains("作品乙"));
    assert_eq!(
        Path::new(source.folder()).canonicalize().unwrap(),
        b.canonicalize().unwrap()
    );
    drop(export);
    assert!(!state.is_dirty() && !b.join("export.windows.json").exists());
    assert_eq!(fs::read(b.join("project.xgc")).unwrap(), before);
}

#[test]
fn project_location_kind_and_full_path_distinguish_source_and_build_copy() {
    let source = static_project();
    let release = Scratch::new();
    fs::write(source.0.join("project.xgc.in"), "").unwrap();
    fs::write(source.0.join("files.txt"), "").unwrap();
    let copy = release.0.join("projects/XGame");
    fs::create_dir_all(&copy).unwrap();
    fs::write(release.0.join("release.json"), "{}").unwrap();
    fs::write(release.0.join("Open-Editor.cmd"), "").unwrap();
    for file in ["project.xgc", "showcase.json", "empty.json"] {
        fs::copy(source.0.join(file), copy.join(file)).unwrap();
    }
    let mut recent = List::default();
    let mut history = RecentProjects::default();
    for (root, kind) in [(&source.0, "Source project"), (&copy, "Build copy")] {
        let mut state = EditorState::open(root).unwrap();
        let loc = state.project_location().unwrap();
        assert_eq!(loc.name(), "首帧");
        assert_eq!(loc.kind(), kind);
        assert_eq!(
            Path::new(loc.folder()).canonicalize().unwrap(),
            root.canonicalize().unwrap()
        );
        assert_eq!(
            state.window_title(),
            format!("XGC Editor  |  {kind}   首帧  |  {}", loc.folder())
        );
        assert!(state.save_project_as(release.0.join("new")).is_err());
        assert!(!state.is_dirty() && !release.0.join("new").exists());
        state.remember_project(&mut history).unwrap();
    }
    recent.load(&history);
    assert_eq!(recent.matching("首帧").count(), 2);
    let build = recent
        .matching("BUILD Copy")
        .next()
        .unwrap()
        .root()
        .to_owned();
    assert_eq!(build.canonicalize().unwrap(), copy.canonicalize().unwrap());
    recent.pin(&mut history, &build, true).unwrap();
    assert!(history.is_pinned(&build) && !history.is_pinned(&source.0));
    assert_eq!(recent.matching("source PROJECT").count(), 1);
    assert_eq!(EditorState::default().window_title(), "XGC Editor");
}

#[test]
fn project_location_history_retry_keeps_the_original_pin_and_consumes_replacement_once() {
    let tmp = Scratch::new();
    let file = tmp.0.join("recent.txt");
    let old = tmp.0.join("before");
    let moved = tmp.0.join("after");
    create(&old, Template::Empty);
    let mut history = RecentProjects::at(file.clone());
    history.remember(&old, None).unwrap();
    history.set_pinned(&old, true).unwrap();
    fs::rename(&old, &moved).unwrap();
    let mut form = ProjectForm::new(&history);
    form.mode(true, Some(old.clone()));
    form.drop_path(&moved);
    form.refresh();
    let request = form.submit(form.request().unwrap()).unwrap();
    let mut state = EditorState::default();
    request.open_clean(&mut state).unwrap();
    let before = fs::read(&file).unwrap();
    let lock = file.with_extension("lock");
    let saved = tmp.0.join("held");
    fs::rename(&lock, &saved).unwrap();
    fs::create_dir(&lock).unwrap();
    assert!(state.remember_project(&mut history).is_err());
    assert!(history.is_pinned(&old) && fs::read(&file).unwrap() == before);
    fs::remove_dir(&lock).unwrap();
    fs::rename(&saved, &lock).unwrap();
    state.remember_project(&mut history).unwrap();
    assert!(history.is_pinned(&moved) && !history.is_pinned(&old));
    let mut other = RecentProjects::at(file.clone());
    other.remember(&old, None).unwrap();
    other.set_pinned(&old, true).unwrap();
    state.remember_project(&mut history).unwrap();
    let disk = RecentProjects::at(file);
    assert!(disk.is_pinned(&moved) && disk.is_pinned(&old));
    assert_eq!(disk.roots().len(), 2);
}

#[cfg(windows)]
#[test]
#[ignore = "需要 XGC_SAVE_PROJECT，核对原生工程、同名副本和失效目录"]
fn project_location_xgame_recent_sources_refresh_only_after_explicit_review() {
    use crate::play::native_tests::{assert_project_unchanged, env_path, project_files};
    let project = env_path("XGC_SAVE_PROJECT");
    let files = project_files(&project);
    let tmp = Scratch::new();
    let file = tmp.0.join("recent.txt");
    let mut history = RecentProjects::at(file.clone());
    let [standalone, build, missing] =
        ["Alpha", "Beta", "Moved"].map(|branch| tmp.0.join(branch).join("XGame"));
    for root in [&standalone, &build] {
        fs::create_dir(root.parent().unwrap()).unwrap();
        create(root, Template::Empty);
    }
    for file in ["Open-Editor.cmd", "release.json"] {
        fs::write(build.parent().unwrap().join(file), "").unwrap();
    }
    for path in [&missing, &standalone, &build, &project] {
        history.remember(path, None).unwrap();
    }
    let before = fs::read(&file).unwrap();
    let mut list = List::default();
    list.load(&history);
    let mut font = xgc_render::FontAtlas::load().unwrap();
    assert_eq!(list.matching("XGame").count(), 4);
    assert_eq!(list.matching("missing").next().unwrap().root(), missing);
    assert!(list.open(missing.clone()).is_err());
    for (root, kind) in [
        (&standalone, "Standalone"),
        (&build, "Build copy"),
        (&project, "Source project"),
    ] {
        let game = load_project(&root.join("project.xgc")).unwrap().game_id;
        for query in [kind, &game.as_str()[..8]] {
            let rows: Vec<_> = list.matching(query).collect();
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].root(), root);
        }
    }
    for limit in [240., 300., 400.] {
        let labels: std::collections::HashSet<_> = list
            .matching("")
            .map(|row| row.label(&list, |s| width(&mut font, s) <= limit))
            .collect();
        assert_eq!(labels.len(), 4, "{labels:?}");
        assert!(labels
            .iter()
            .all(|text| text.ends_with("XGame") && width(&mut font, text) <= limit));
    }
    let mut state = EditorState::load(&project, false).unwrap();
    let input = state.world().world_data();
    let stale = list.open(standalone.clone()).unwrap();
    let old = load_project(&standalone.join("project.xgc"))
        .unwrap()
        .game_id;
    fs::rename(&standalone, tmp.0.join("Original")).unwrap();
    create(&standalone, Template::Empty);
    let fresh = load_project(&standalone.join("project.xgc"))
        .unwrap()
        .game_id;
    assert_ne!(old, fresh);
    assert!(stale.open_clean(&mut state).is_err());
    assert!(list.open(standalone.clone()).is_err());
    assert!(list.pin(&mut history, &standalone, true).is_err());
    assert_eq!(input, state.world().world_data());
    assert_eq!(fs::read(&file).unwrap(), before);
    list.refresh(&mut history).unwrap();
    assert_eq!(list.matching(old.as_str()).count(), 0);
    assert_eq!(list.matching(fresh.as_str()).count(), 1);
    assert!(stale.open_clean(&mut state).is_err());
    list.open(standalone.clone())
        .unwrap()
        .open_clean(&mut state)
        .unwrap();
    assert_eq!(state.project.as_ref().unwrap().manifest().game_id, fresh);
    assert_eq!(state.project_location().unwrap().kind(), "Standalone");
    assert_eq!(fs::read(&file).unwrap(), before);
    assert_project_unchanged(&project, &files);
    eprintln!("XGame sources=3 missing=1 unique_labels=4 widths=240/300/400 replaced=Alpha");
}
