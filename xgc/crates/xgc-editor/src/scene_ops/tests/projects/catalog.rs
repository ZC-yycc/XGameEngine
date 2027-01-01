//! 清单草稿、顺序和显式入口的操作与落盘回归。
use super::*;

fn two(root: &Path) -> (EditorState, SceneList) {
    let mut state = create(root, Template::Empty);
    let mut list = SceneList::open(&state).unwrap();
    list.set_pending_name("结尾".into());
    list.save(&mut state).unwrap();
    (state, list)
}

#[test]
fn catalog_session_second_drag_rejects_a_late_release() {
    let tmp = Scratch::new();
    let (_state, mut list) = two(&tmp.0);
    let first = list.begin_drag(0).unwrap();
    let second = list.begin_drag(1).unwrap();
    assert!(
        list.insertion(&first, DropAt::After(1)).is_none(),
        "上一轮拖动仍可提交"
    );
    assert!(!list.release(&first, DropAt::After(1)));
    assert_eq!(list.insertion(&second, DropAt::Before(0)), Some(0));
    assert!(!list.dirty());
}

#[test]
fn catalog_session_release_cannot_move_a_different_row_after_reordering() {
    let tmp = Scratch::new();
    let (_state, mut list) = two(&tmp.0);
    let drag = list.begin_drag(0).unwrap();
    assert_eq!(list.insertion(&drag, DropAt::After(1)), Some(1));
    assert!(list.set_indexed(MAIN, false));
    assert!(list.set_indexed(MAIN, true));
    assert!(
        !list.release(&drag, DropAt::After(1)),
        "旧行号移动了另一个场景"
    );
    assert_eq!(list.catalog().build_order, [END, MAIN]);
}

#[test]
fn catalog_session_reverting_entry_after_two_saves_does_not_revive_an_old_draft() {
    let tmp = Scratch::new();
    let (mut state, mut list) = two(&tmp.0);
    let mut older = SceneList::open(&state).unwrap();
    older.set_pending_name("旧申请".into());
    for scene in [END, MAIN] {
        assert!(list.set_startup(scene));
        list.save(&mut state).unwrap();
    }
    let manifest = tmp.0.join("project.xgc");
    let before = fs::read(&manifest).unwrap();
    assert!(
        older.save(&mut state).is_err(),
        "入口改回后，旧草稿又能建场景"
    );
    assert!(older.dirty());
    assert_eq!(fs::read(&manifest).unwrap(), before);
    assert!(!tmp.0.join("scenes/旧申请.json").exists());
}

#[test]
fn catalog_session_clean_save_does_not_replace_the_manifest() {
    use std::{
        fs::{FileTimes, OpenOptions},
        time::{Duration, UNIX_EPOCH},
    };
    let tmp = Scratch::new();
    let (mut state, mut list) = two(&tmp.0);
    let file = tmp.0.join("project.xgc");
    let stamp = UNIX_EPOCH + Duration::from_secs(1_700_000_000);
    OpenOptions::new()
        .write(true)
        .open(&file)
        .unwrap()
        .set_times(FileTimes::new().set_modified(stamp))
        .unwrap();
    let before = fs::metadata(&file).unwrap().modified().unwrap();
    let bytes = fs::read(&file).unwrap();
    assert!(!list.dirty());
    list.save(&mut state).unwrap();
    assert_eq!(fs::read(&file).unwrap(), bytes);
    assert_eq!(
        fs::metadata(&file).unwrap().modified().unwrap(),
        before,
        "未编辑的清单被重新写入"
    );
}

const FIRST: &str = "scenes/跳台关.json";
const WIN: &str = "scenes/通关 画面.json";

#[derive(Clone, Copy)]
enum Reorder {
    Button,
    After,
    Before,
}

fn make_pair(state: &mut EditorState, path: &Path, mode: Reorder) -> EntityId {
    let mut page = form(path);
    page.set_first("跳台关".into());
    page.refresh();
    page.submit(page.press().unwrap())
        .unwrap()
        .open_clean(state)
        .unwrap();
    let file = path.join("project.xgc");
    assert!(load_project(&file).unwrap().native_plugins.is_empty());
    assert!(state.entities().is_empty());
    assert_eq!(state.current_scene(), Some(FIRST));
    let first = state.spawn_entity("Entity").unwrap();
    state.save().unwrap();
    let mut list = SceneList::open(state).unwrap();
    list.set_pending_name("通关 画面".into());
    list.save(state).unwrap();
    assert!(list.pending_name().is_empty());
    state.open_scene(WIN).unwrap();
    let second = state.spawn_entity("Entity").unwrap();
    state.save().unwrap();
    assert_eq!([first.raw(), second.raw()], [1, 2]);
    let before = fs::read(&file).unwrap();
    match mode {
        Reorder::Button => assert!(list.shift(FIRST, 1)),
        Reorder::After => {
            let drag = list.begin_drag(0).unwrap();
            assert!(list.release(&drag, DropAt::After(1)));
        }
        Reorder::Before => {
            let drag = list.begin_drag(1).unwrap();
            assert!(list.release(&drag, DropAt::Before(0)));
        }
    }
    assert_eq!(fs::read(&file).unwrap(), before);
    list.save(state).unwrap();
    assert_eq!(state.current_scene(), Some(WIN));
    let saved = load_project(&file).unwrap().scene_catalog;
    assert_eq!(saved.entry_scene, FIRST);
    assert_eq!(saved.build_order, [WIN, FIRST]);
    let reopened = EditorState::open(path).unwrap();
    assert_eq!(reopened.current_scene(), Some(FIRST));
    assert_eq!(reopened.entities()[0].id, first);
    second
}

#[test]
fn catalog_session_two_scenes_reopen_by_explicit_startup_independent_of_order() {
    for mode in [Reorder::Button, Reorder::After, Reorder::Before] {
        let tmp = Scratch::new();
        let mut state = EditorState::default();
        let second = make_pair(&mut state, &tmp.0, mode);
        let mut list = SceneList::open(&state).unwrap();
        assert!(list.set_startup(WIN));
        list.save(&mut state).unwrap();
        let file = tmp.0.join("project.xgc");
        let mut reopened = EditorState::open(&file).unwrap();
        assert_eq!(reopened.current_scene(), Some(WIN));
        assert_eq!(reopened.entities()[0].id, second);
        reopened.play(Default::default()).unwrap();
        reopened
            .advance_play(std::time::Duration::from_millis(50))
            .unwrap();
        reopened.stop();
        assert!(!reopened.is_dirty());
        assert_eq!(
            load_project(&file).unwrap().scene_catalog.build_order,
            [WIN, FIRST]
        );
    }
}

#[test]
fn catalog_session_name_conflict_keeps_the_file_draft_selection_and_history() {
    let tmp = Scratch::new();
    let mut state = create(&tmp.0, Template::Empty);
    let id = state.spawn_entity("保留").unwrap();
    state.select(Some(id));
    let world = state.world().world_data();
    let path = tmp.0.join("project.xgc");
    let before = fs::read(&path).unwrap();
    let occupied = tmp.0.join("scenes/保留.json");
    fs::write(&occupied, b"mine").unwrap();
    let mut list = SceneList::open(&state).unwrap();
    list.set_pending_name("保留".into());
    assert!(list.save(&mut state).is_err());
    assert_eq!(list.pending_name(), "保留");
    assert_eq!(fs::read(&path).unwrap(), before);
    assert_eq!(fs::read(&occupied).unwrap(), b"mine");
    list.set_pending_name("冲突".into());
    let mut changed = load_project(&path).unwrap();
    changed.name = "另一个窗口".into();
    xgc_store::save_project(&path, &changed).unwrap();
    assert!(list.save(&mut state).is_err());
    assert_eq!(list.pending_name(), "冲突");
    assert_eq!(load_project(&path).unwrap(), changed);
    assert!(!tmp.0.join("scenes/冲突.json").exists());
    assert_eq!(state.selected(), Some(id));
    assert_eq!(state.world().world_data(), world);
    assert!(state.is_dirty() && state.can_undo());
}

const ENTRY: &str = "levels/启航.json";
const VALLEY: &str = "levels/河谷.json";
const PORT: &str = "levels/海港.json";
const EXTRA: &str = "levels/尾声.json";

/// 启动场景有内容，三个不同登记名对应的空世界具有相同哈希。
fn route(root: &Path) -> (EditorState, SceneList) {
    xgc_store::ProjectSession::create(root, "Board", EditorState::demo().world(), &[]).unwrap();
    let worlds = ["scenes/Board.json", "empty.json", "port.json", "end.json"];
    let empty = xgc_world::World::new().world_data();
    for world in &worlds[1..] {
        xgc_store::save_world(&root.join(world), &empty).unwrap();
    }
    let path = root.join("project.xgc");
    let mut manifest = load_project(&path).unwrap();
    let mut catalog = xgc_store::SceneCatalog::from_world_paths(ENTRY, worlds);
    for (row, scene) in catalog.files.iter_mut().zip([ENTRY, VALLEY, PORT, EXTRA]) {
        row.scene = scene.into();
    }
    catalog.build_order = [ENTRY, VALLEY, PORT].map(String::from).to_vec();
    manifest.scene_catalog = catalog;
    xgc_store::save_project(&path, &manifest).unwrap();
    let state = EditorState::open(root).unwrap();
    let list = SceneList::open(&state).unwrap();
    (state, list)
}

#[test]
fn catalog_session_cancel_and_invalid_drops_preserve_the_pending_scene_and_order() {
    let tmp = Scratch::new();
    let (_state, mut list) = route(&tmp.0);
    let original = list.catalog().clone();
    list.set_pending_name("另一关".into());
    let drag = list.begin_drag(0).unwrap();
    assert_eq!(list.insertion(&drag, DropAt::After(2)), Some(2));
    list.cancel_drag();
    assert!(!list.release(&drag, DropAt::After(2)));
    for invalid in [
        DropAt::Outside,
        DropAt::Before(3),
        DropAt::After(usize::MAX),
        DropAt::Before(1),
    ] {
        let drag = list.begin_drag(0).unwrap();
        assert!(!list.release(&drag, invalid));
        assert!(!list.release(&drag, DropAt::After(2)));
    }
    let drag = list.begin_drag(0).unwrap();
    assert!(list.begin_drag(3).is_none());
    assert!(!list.release(&drag, DropAt::After(2)));
    assert!(!list.shift(ENTRY, isize::MIN));
    assert!(!list.shift(EXTRA, -1));
    assert_eq!(list.pending_name(), "另一关");
    assert_eq!(list.catalog(), &original);
}

#[test]
fn catalog_session_external_startup_survives_conflicting_drag_save() {
    let tmp = Scratch::new();
    let (mut state, mut list) = route(&tmp.0);
    let drag = list.begin_drag(2).unwrap();
    assert!(list.release(&drag, DropAt::Before(0)));
    let path = tmp.0.join("project.xgc");
    let mut external = load_project(&path).unwrap();
    external.scene_catalog.entry_scene = VALLEY.into();
    xgc_store::save_project(&path, &external).unwrap();
    assert!(list.save(&mut state).is_err() && list.dirty());
    assert_eq!(list.catalog().build_order, [PORT, ENTRY, VALLEY]);
    assert_eq!(load_project(&path).unwrap(), external);
    assert_eq!(
        EditorState::open(&path).unwrap().current_scene(),
        Some("empty.json")
    );
}

fn unindex_startup(root: &Path) {
    let (mut state, mut list) = route(root);
    state.spawn_entity("保留").unwrap();
    let world = state.world().world_data();
    let file = root.join("project.xgc");
    let before = fs::read(&file).unwrap();
    let drag = list.begin_drag(0).unwrap();
    assert!(list.release(&drag, DropAt::After(2)));
    assert_eq!(fs::read(&file).unwrap(), before);
    list.save(&mut state).unwrap();
    assert_eq!(
        load_project(&file).unwrap().scene_catalog.build_order,
        [VALLEY, PORT, ENTRY]
    );
    assert!(list.set_indexed(ENTRY, false));
    list.save(&mut state).unwrap();
    let catalog = load_project(&file).unwrap().scene_catalog;
    assert_eq!(catalog.entry_scene, ENTRY);
    assert_eq!(catalog.files.len(), 4);
    assert_eq!(catalog.build_order, [VALLEY, PORT]);
    assert_eq!(
        list.rows()
            .iter()
            .map(|f| f.scene.as_str())
            .collect::<Vec<_>>(),
        [VALLEY, PORT, ENTRY, EXTRA]
    );
    assert_eq!(state.world().world_data(), world);
    assert!(state.can_undo() && state.is_dirty());
    let reopened = EditorState::open(root).unwrap();
    assert_eq!(reopened.current_scene(), Some("scenes/Board.json"));
    assert_eq!(
        reopened.world().world_data(),
        EditorState::demo().world().world_data()
    );
}

#[test]
fn catalog_session_unindexed_startup_keeps_all_files_and_the_unsaved_world() {
    let tmp = Scratch::new();
    unindex_startup(&tmp.0);
}

#[cfg(windows)]
#[test]
#[ignore = "需要 XGC_SAVE_PROJECT、XGC_CREATE_OUTPUT、XGC_ORDER_OUTPUT，在两个空目录中生成选关验收工程"]
fn catalog_session_xgame_switch_to_new_projects_and_export_order_cases() {
    use crate::play::native_tests::{assert_project_unchanged, env_path, project_files};
    let project = env_path("XGC_SAVE_PROJECT");
    let before = project_files(&project);
    let dual = env_path("XGC_CREATE_OUTPUT");
    let order = env_path("XGC_ORDER_OUTPUT");
    for dir in [&dual, &order] {
        assert_eq!(fs::read_dir(dir).unwrap().count(), 0);
    }
    // 沿用打包验收的工程名。这里覆盖三种排序操作，窗口尺寸由后续实窗验收。
    for (suffix, mode) in [
        (1280, Reorder::Button),
        (1440, Reorder::After),
        (1920, Reorder::Before),
    ] {
        let mut state = EditorState::load(&project, false).unwrap();
        let pair = dual.join(format!("跳台 试作 {suffix}"));
        let route = order.join(format!("航路 {suffix}"));
        fs::create_dir(&pair).unwrap();
        fs::create_dir(&route).unwrap();
        make_pair(&mut state, &pair, mode);
        unindex_startup(&route);
        assert_project_unchanged(&project, &before);
        eprintln!(
            "XGame preserved -> {} -> {}",
            pair.display(),
            route.display()
        );
    }
}

#[test]
fn catalog_session_empty_order_and_cancel_preserve_reserved_ids() {
    let tmp = Scratch::new();
    let mut state = create(&tmp.0, Template::Empty);
    let path = tmp.0.join("project.xgc");
    let nested = tmp.0.join("嵌套");
    assert!(form(&nested).press().is_none());
    assert!(!nested.exists());
    let mut list = SceneList::open(&state).unwrap();
    let mut other = EditorState::open(&tmp.0).unwrap();
    let id = other.spawn_entity("外部实体").unwrap();
    assert!(list.set_indexed(MAIN, false));
    list.save(&mut state).unwrap();
    let saved = load_project(&path).unwrap();
    assert_eq!(saved.next_entity_id, id.raw() + 1);
    assert!(saved.scene_catalog.build_order.is_empty());
    assert_eq!(saved.scene_catalog.entry_scene, MAIN);
    assert!(list.begin_drag(0).is_none());
    assert!(list.set_indexed(MAIN, true));
    drop(list);
    assert_eq!(load_project(&path).unwrap(), saved);
    let mut list = SceneList::open(&state).unwrap();
    assert!(list.set_indexed(MAIN, true));
    list.save(&mut state).unwrap();
    assert_eq!(
        load_project(&path).unwrap().scene_catalog.build_order,
        [MAIN]
    );
}

#[test]
fn catalog_session_long_list_previews_to_the_last_index_in_one_drag() {
    let tmp = Scratch::new();
    route(&tmp.0);
    let path = tmp.0.join("project.xgc");
    let mut manifest = load_project(&path).unwrap();
    for i in 0..22 {
        let key = format!("Stage-{i}.json");
        fs::copy(tmp.0.join("empty.json"), tmp.0.join(&key)).unwrap();
        manifest.scene_catalog.files.push(xgc_store::SceneFile {
            scene: key.clone(),
            world: key.clone(),
        });
        manifest.scene_catalog.build_order.push(key);
    }
    xgc_store::save_project(&path, &manifest).unwrap();
    let mut state = EditorState::open(&tmp.0).unwrap();
    let mut list = SceneList::open(&state).unwrap();
    let drag = list.begin_drag(0).unwrap();
    for row in 1..25 {
        assert_eq!(list.insertion(&drag, DropAt::After(row)), Some(row));
        assert!(!list.dirty());
    }
    assert!(list.insertion(&drag, DropAt::Before(25)).is_none());
    assert_eq!(list.rows()[24].scene, "Stage-21.json");
    assert!(list.release(&drag, DropAt::After(24)));
    list.save(&mut state).unwrap();
    let saved = load_project(&path).unwrap().scene_catalog;
    assert_eq!(saved.build_order[24], ENTRY);
    assert_eq!(saved.entry_scene, ENTRY);
    assert_eq!(list.rows()[25].scene, EXTRA);
}
