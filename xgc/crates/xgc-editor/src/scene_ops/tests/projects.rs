//! 不依赖窗口，检查预览、提交、重定位和场景登记的完整文件结果。
use super::*;
use crate::scene_ops::{
    catalog::{DropAt, SceneList},
    form::ProjectForm,
    project::Template,
    recent::List,
};
use xgc_store::project::RecentProjects;

mod catalog;
mod collect;
mod creation;
mod location;

fn form(path: &Path) -> ProjectForm {
    let mut form = ProjectForm::default();
    form.drop_path(path);
    form.refresh();
    form
}

fn create(root: &Path, template: Template) -> EditorState {
    let mut form = form(root);
    form.set_template(template);
    form.refresh();
    let request = form.submit(form.press().unwrap()).unwrap();
    let mut state = EditorState::default();
    request.open_clean(&mut state).unwrap();
    state
}

#[test]
fn folder_and_template_changes_require_a_fresh_request() {
    let tmp = Scratch::new();
    let root = tmp.0.join("跨语言 日本語");
    let mut form = form(&tmp.0.join(""));
    assert!(form.press().is_none());
    form.set_name("../别处".into());
    form.refresh();
    assert!(form.press().is_none());
    form.set_name("跨语言 日本語".into());
    form.set_first("..".into());
    form.refresh();
    assert!(form.press().is_none());
    form.set_first("  第一关  ".into());
    form.refresh();
    let old = form.press().unwrap();
    form.browse();
    assert!(form.press().is_none());
    form.cancel_browse();
    form.set_template(Template::Demo);
    form.refresh();
    assert!(form.submit(old).is_none());
    assert!(!root.exists());
    let request = form.submit(form.press().unwrap()).unwrap();
    let mut state = EditorState::default();
    request.open_clean(&mut state).unwrap();
    assert_eq!(state.current_scene(), Some("scenes/第一关.json"));
    assert_eq!(
        state.world().world_data(),
        EditorState::demo().world().world_data()
    );
    assert!(root.join("input.ron").is_file());
    assert!(request.open_clean(&mut state).is_err());
}

#[test]
fn occupied_folder_cannot_commit_a_draft_or_create_files() {
    let (source, mut state) = draft();
    let path = source.0.join("showcase.json");
    let bytes = fs::read(&path).unwrap();
    let tmp = Scratch::new();
    let folder = tmp.0.join("工程");
    fs::create_dir(&folder).unwrap();
    let mut form = form(&folder);
    let request = form.submit(form.press().unwrap()).unwrap();
    let mut review = Review::new(Destination::Switch(request), &mut state);
    fs::write(folder.join("用户.txt"), "保留").unwrap();
    assert!(review.decide(&mut state, Choice::Save).is_err());
    assert!(fs::read(path).unwrap() == bytes);
    assert!(state.can_undo() && state.is_dirty());
    assert_eq!(fs::read_dir(&folder).unwrap().count(), 1);
    assert_eq!(fs::read_to_string(folder.join("用户.txt")).unwrap(), "保留");
}

#[test]
fn collect_template_creates_distinct_games_with_authored_files() {
    let tmp = Scratch::new();
    let mut ids = std::collections::HashSet::new();
    for game in ["收集一", "收集二"] {
        let root = tmp.0.join(game);
        let state = create(&root, Template::Collect);
        assert!(ids.insert(load_project(&root.join("project.xgc")).unwrap().game_id));
        assert!(state.entities().iter().any(|row| row.name == "Star.2"));
        for (file, bytes) in Template::Collect.assets() {
            assert!(fs::read(root.join(file)).unwrap() == *bytes);
        }
        assert_eq!(state.current_scene(), Some("scenes/Main.json"));
        assert!(root.join("Scripts/Collect.lua").is_file() && root.join("locales.ron").is_file());
    }
}

#[test]
fn filter_pin_relocate_and_reopen_only_the_selected_root() {
    let tmp = Scratch::new();
    let file = tmp.0.join("recent.txt");
    let mut history = RecentProjects::at(file.clone());
    let roots = ["Alpha", "Bravo"].map(|name| {
        let parent = tmp.0.join(name);
        fs::create_dir(&parent).unwrap();
        let root = parent.join("一个游戏");
        create(&root, Template::Empty)
            .remember_project(&mut history)
            .unwrap();
        root
    });
    let mut list = List::default();
    list.load(&history);
    let matching: Vec<_> = list.matching("alpha").collect();
    assert_eq!(matching.len(), 1);
    assert_eq!(list.matching("standalone").count(), 2);
    let old = matching[0].root.clone();
    list.pin(&mut history, &old, true).unwrap();
    let moved = tmp.0.join("新址");
    fs::rename(&roots[0], &moved).unwrap();
    assert!(list.open(old.clone()).is_err());
    assert!(list.pin(&mut history, &old, false).is_err());
    assert!(list.locate(&old).is_err());
    list.refresh(&mut history).unwrap();
    list.locate(&old).unwrap();
    let mut form = ProjectForm::default();
    form.mode(true, Some(old.clone()));
    form.drop_path(&moved.join("..").join("新址").join("project.xgc"));
    form.refresh();
    let request = form.submit(form.press().unwrap()).unwrap();
    let mut state = EditorState::default();
    request.open_clean(&mut state).unwrap();
    state.remember_project(&mut history).unwrap();
    let saved = RecentProjects::at(file);
    assert_eq!(saved.roots().len(), 2);
    assert!(!saved.roots()[0]
        .components()
        .any(|c| c == std::path::Component::ParentDir));
    assert!(saved.is_pinned(&saved.roots()[0]) && !saved.is_pinned(&old));
    assert_eq!(
        saved.roots()[0].canonicalize().unwrap(),
        moved.canonicalize().unwrap()
    );
    assert_eq!(
        saved.roots()[1].canonicalize().unwrap(),
        roots[1].canonicalize().unwrap()
    );
}

#[test]
fn change_of_entry_world_rejects_open_and_pin_before_writing() {
    let (source, mut state) = draft();
    let path = source.0.join("showcase.json");
    let original = fs::read(&path).unwrap();
    let tmp = Scratch::new();
    let root = tmp.0.join("目标");
    let file = tmp.0.join("recent.txt");
    let mut history = RecentProjects::at(file.clone());
    create(&root, Template::Empty)
        .remember_project(&mut history)
        .unwrap();
    let target = history.roots()[0].clone();
    let recent = fs::read(&file).unwrap();
    let mut list = List::default();
    list.load(&history);
    let mut review = Review::new(
        Destination::Switch(list.open(target.clone()).unwrap()),
        &mut state,
    );
    let manifest = root.join("project.xgc");
    let mut data = load_project(&manifest).unwrap();
    fs::copy(root.join("scenes/Main.json"), root.join("other.json")).unwrap();
    data.scene_catalog.files[0].world = "other.json".into();
    xgc_store::save_project(&manifest, &data).unwrap();
    assert!(review.decide(&mut state, Choice::Save).is_err());
    assert!(state.is_dirty() && state.can_undo());
    assert!(fs::read(path).unwrap() == original);
    assert!(list.pin(&mut history, &target, true).is_err());
    assert_eq!(fs::read(file).unwrap(), recent);
    list.refresh(&mut history).unwrap();
    list.open(target)
        .unwrap()
        .open_clean(&mut EditorState::default())
        .unwrap();
}

const MAIN: &str = "scenes/Main.json";
const END: &str = "scenes/结尾.json";

#[test]
fn ordering_is_independent_of_startup_and_scene_history() {
    let tmp = Scratch::new();
    let mut state = create(&tmp.0, Template::Empty);
    let mut list = SceneList::open(&state).unwrap();
    list.set_pending_name("结尾".into());
    list.save(&mut state).unwrap();
    assert!(!list.dirty());
    let manifest = tmp.0.join("project.xgc");
    state.spawn_entity("保留").unwrap();
    let before = fs::read(&manifest).unwrap();
    let draft = state.world().world_data();
    let drag = list.begin_drag(0).unwrap();
    assert!(
        list.insertion(&drag, DropAt::After(0)).is_none()
            && list.insertion(&drag, DropAt::Before(2)).is_none()
    );
    assert_eq!(list.insertion(&drag, DropAt::After(1)), Some(1));
    assert!(list.release(&drag, DropAt::After(1)));
    assert!(list.insertion(&drag, DropAt::Before(1)).is_none());
    assert_eq!(list.rows()[0].scene, END);
    assert_eq!(fs::read(&manifest).unwrap(), before);
    list.save(&mut state).unwrap();
    let saved = load_project(&manifest).unwrap();
    assert_eq!(saved.scene_catalog.entry_scene, MAIN);
    assert_eq!(saved.scene_catalog.build_order, [END, MAIN]);
    assert!(state.can_undo() && state.is_dirty());
    assert_eq!(state.world().world_data(), draft);
    assert!(list.set_indexed(MAIN, false));
    assert!(!list.set_indexed(END, true));
    assert!(!list.set_startup("不存在"));
    assert_eq!(list.rows()[1].scene, MAIN);
    list.save(&mut state).unwrap();
    let saved = load_project(&manifest).unwrap().scene_catalog;
    assert_eq!(saved.entry_scene, MAIN);
    assert_eq!(saved.build_order, [END]);
    assert_eq!(saved.files.len(), 2);
    assert!(list.set_indexed(MAIN, true));
    assert!(list.set_startup(END));
    list.save(&mut state).unwrap();
    assert_eq!(
        EditorState::open(&tmp.0).unwrap().current_scene(),
        Some(END)
    );
    assert_eq!(state.current_scene(), Some(MAIN));
}

#[test]
fn order_survives_scene_navigation_but_not_reopen_or_another_save() {
    let tmp = Scratch::new();
    let mut state = create(&tmp.0, Template::Empty);
    let mut first = SceneList::open(&state).unwrap();
    first.set_pending_name("结尾".into());
    first.save(&mut state).unwrap();
    let mut second = SceneList::open(&state).unwrap();
    let drag = first.begin_drag(0).unwrap();
    assert!(second.insertion(&drag, DropAt::After(1)).is_none());
    state.open_scene(END).unwrap();
    assert!(first.set_startup(END));
    first.save(&mut state).unwrap();
    second.set_pending_name("冲突".into());
    assert!(second.save(&mut state).is_err());
    first.set_pending_name("旧决定".into());
    let mut reopened = EditorState::open(&tmp.0).unwrap();
    assert!(first.save(&mut reopened).is_err());
    assert!(first.dirty() && second.dirty());
    assert_eq!(fs::read_dir(tmp.0.join("scenes")).unwrap().count(), 2);
}

#[test]
fn registration_preserves_reserved_ids_and_refuses_external_writes_and_play() {
    let tmp = Scratch::new();
    let mut state = create(&tmp.0, Template::Demo);
    let path = tmp.0.join("project.xgc");
    let original = fs::read(&path).unwrap();
    let mut list = SceneList::open(&state).unwrap();
    for bad in [
        "../outside",
        r"sub\level",
        "main",
        "a.prefab.json",
        "..",
        "CON",
        "a:stream",
    ] {
        list.set_pending_name(bad.into());
        assert!(list.save(&mut state).is_err());
    }
    assert_eq!(fs::read(&path).unwrap(), original);
    list.set_pending_name("新关卡".into());
    state.play(Default::default()).unwrap();
    assert!(list.save(&mut state).is_err());
    state.stop();
    let mut other = EditorState::open(&tmp.0).unwrap();
    let id = other.spawn_entity("外部实体").unwrap();
    list.save(&mut state).unwrap();
    assert_eq!(load_project(&path).unwrap().next_entity_id, id.raw() + 1);
    let mut other = EditorState::open(&tmp.0).unwrap();
    let mut external = SceneList::open(&other).unwrap();
    assert!(external.set_indexed(MAIN, false));
    external.save(&mut other).unwrap();
    let saved = fs::read(&path).unwrap();
    list.set_pending_name("不能新建".into());
    assert!(list.save(&mut state).is_err() && list.dirty());
    assert_eq!(fs::read(&path).unwrap(), saved);
    assert!(!tmp.0.join("scenes/不能新建.json").exists());
}
#[test]
fn failed_history_update_keeps_the_last_persisted_order() {
    let tmp = Scratch::new();
    let list = tmp.0.join("recent-projects.txt");
    let mut recent = RecentProjects::at(list.clone());
    recent.remember(&tmp.0.join("第一个"), None).unwrap();
    let before = recent.roots().to_owned();
    let original = fs::read(&list).unwrap();
    fs::remove_file(list.with_extension("lock")).unwrap();
    fs::create_dir(list.with_extension("lock")).unwrap();
    assert!(recent.remember(&tmp.0.join("第二个"), None).is_err());
    assert_eq!(original, fs::read(&list).unwrap());
    assert_eq!(recent.roots(), before, "写入失败后内存历史已漂移");
}

// 按路径定位而非列表序号，另一进程调整顺序后旧窗口仍只改目标项。
#[test]
fn pins_merge_across_sessions_follow_relocation_and_outlive_the_recent_limit() {
    let tmp = Scratch::new();
    let list = tmp.0.join("recent-projects.txt");
    let a = tmp.0.join("一");
    let b = tmp.0.join("二");
    let moved = tmp.0.join("新位置");
    let mut first = RecentProjects::at(list.clone());
    first.remember(&a, None).unwrap();
    first.remember(&b, None).unwrap();
    let mut second = RecentProjects::at(list.clone());
    first.set_pinned(&a, true).unwrap();
    second.set_pinned(&b, true).unwrap();
    assert!(second.is_pinned(&a) && second.is_pinned(&b));
    first.remember(&moved, Some(&a)).unwrap();
    assert!(first.is_pinned(&moved) && first.is_pinned(&b));
    assert!(second.set_pinned(&a, false).is_err());
    for i in 0..15 {
        second
            .remember(&tmp.0.join(format!("游戏{i}")), None)
            .unwrap();
    }
    let mut restored = RecentProjects::at(list.clone());
    assert_eq!(restored.roots().len(), 12);
    assert!(!restored.roots().contains(&a));
    assert!(restored.is_pinned(&moved) && restored.is_pinned(&b));
    restored.set_pinned(&b, false).unwrap();
    let restored = RecentProjects::at(list);
    assert_eq!(restored.roots()[0], moved);
    assert!(restored.is_pinned(&moved) && !restored.is_pinned(&b));
    assert_eq!(restored.roots().len(), 11);
}

#[test]
fn collect_level_identifies_a_star_outside_the_play_area_before_saving_progress() {
    let tmp = Scratch::new();
    let root = tmp.0.join("目标越界");
    let state = &mut create(&root, Template::Collect);
    let star = state
        .entities()
        .into_iter()
        .find(|row| row.name == "Star.2")
        .unwrap()
        .id;
    state.set_entity_position(star, [0., 15., 0.]).unwrap();
    state.play(Default::default()).unwrap();
    let _ = state.advance_play(std::time::Duration::from_millis(60));
    let found = state.play_log.entries.iter().any(|(_, issue)| {
        issue.message.contains("Star.2") && issue.message.contains("2.7") && issue.line.is_some()
    });
    assert!(found, "Play 诊断应包含越界的目标名、范围和脚本行号");
    state.stop();
    assert_eq!(state.entity_position(star).unwrap(), [0., 15., 0.]);
}

#[test]
fn collect_level_labels_are_portable_without_system_fonts() {
    use xgc_render::{FontAtlas, GlyphCoverage};
    for ch in include_str!("../project/locales.ron").chars() {
        assert_eq!(
            FontAtlas::coverage(ch),
            GlyphCoverage::Bundled,
            "缺少 {ch:?}"
        );
    }
}
