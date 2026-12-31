//! 用 XGame 的 Pillar 和真实工具栏确认只读预览、跨场景解绑和撤销边界。
use super::{egui, key, text, unsaved::click, visible_text, EditorState, EntityId, HierarchyUi};
use crate::{app::first_frame_tests::static_project, scratch::Scratch};
use std::{fs, path::Path};
use xgc_reflect::{Component, Value};
use xgc_world::{Name, Parent, PrefabInstance};

mod events;
mod graph;
mod lod;

const ASSET: &str = "Prefabs/Pillar.prefab.json";
const META: &str = "Prefabs/Pillar.prefab.json.meta";
const SCENE: &str = "showcase.json";
const OTHER: &str = "empty.json";
const MANIFEST: &str = "project.xgc";

pub(super) fn pillar() -> (Scratch, HierarchyUi<'static>) {
    let project = static_project();
    let root = &project.0;
    let sample = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    fs::create_dir(root.join("Prefabs")).unwrap();
    for file in [ASSET, META] {
        fs::copy(sample.join(file), root.join(file)).unwrap();
    }
    let mut state = EditorState::open(root).unwrap();
    state.select(Some(EntityId::from_raw(22)));
    state.revert_selected_prefab().unwrap();
    state.save().unwrap();
    let mut ui = HierarchyUi::with_state(EditorState::open(root).unwrap(), 1280);
    ui.app.state.select(Some(EntityId::from_raw(22)));
    ui.frame(vec![]);
    (project, ui)
}

fn verify_readonly(ui: &mut HierarchyUi<'_>, root: &Path) {
    let files = [ASSET, META, MANIFEST, SCENE, OTHER].map(|p| root.join(p));
    let snapshot = || {
        files.each_ref().map(|p| {
            (
                fs::read(p).unwrap(),
                p.metadata().unwrap().modified().unwrap(),
            )
        })
    };
    let before = snapshot();
    let world = ui.app.state.world().world_data();
    let selected = ui.app.state.selected();
    let history = (ui.app.state.undo.len(), ui.app.state.redo.len());
    click(ui, "Apply");
    assert!(snapshot() == before, "点击 Apply 未确认就改变了工程文件");
    let frame = ui.frame(vec![]);
    text(&frame, "Apply to Prefab");
    text(&frame, ASSET);
    text(&frame, "Apply Changes");
    click(ui, "Cancel");
    assert!(snapshot() == before, "取消写回改变了工程文件");
    assert_eq!(ui.app.state.world().world_data(), world);
    assert_eq!(ui.app.state.selected(), selected);
    assert_eq!((ui.app.state.undo.len(), ui.app.state.redo.len()), history);
    assert!(ui.app.state.is_dirty());
    assert!(!root.join(".xgc-prefab-apply.pending").exists());
}

fn rename(ui: &mut HierarchyUi<'_>, name: &str) {
    ui.app
        .state
        .edit_field(
            EntityId::from_raw(23),
            Name::ID.0,
            "value",
            Value::String(name.into()),
        )
        .unwrap();
}

#[test]
fn fields_and_root_placement_are_projected_before_confirm() {
    let (project, mut ui) = pillar();
    let root = &project.0;
    rename(&mut ui, "中段");
    ui.app
        .state
        .set_entity_position(EntityId::from_raw(22), [5., 2., 3.])
        .unwrap();
    let saved = fs::read(root.join(SCENE)).unwrap();
    verify_readonly(&mut ui, root);
    click(&mut ui, "Apply");
    let frame = ui.frame(vec![]);
    text(&frame, "core.name.value");
    text(&frame, "Middle");
    text(&frame, "中段");
    assert!(visible_text(&frame, "core.transform.position").is_none());
    ui.frame(vec![key(egui::Key::Escape)]);
    assert!(visible_text(&ui.frame(vec![]), "Apply Changes").is_none());
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(22)));
    click(&mut ui, "Apply");
    click(&mut ui, "Apply Changes");
    assert!(fs::read_to_string(root.join(ASSET))
        .unwrap()
        .contains("中段"));
    assert_eq!(fs::read(root.join(SCENE)).unwrap(), saved);
    assert!(ui.app.state.is_dirty());
}

fn add_leaf(state: &mut EditorState) -> EntityId {
    let leaf = state.spawn_entity("灯座").unwrap();
    state.add_component(leaf, Parent::NAME).unwrap();
    state
        .edit_field(leaf, Parent::ID.0, "entity", Value::Entity(23))
        .unwrap();
    state.select(Some(EntityId::from_raw(22)));
    leaf
}

#[test]
fn leaf_cancel_does_not_issue_ids_and_undo_only_removes_draft_link() {
    let (project, mut ui) = pillar();
    let root = &project.0;
    let leaf = add_leaf(&mut ui.app.state);
    let next = || {
        xgc_store::load_project(&root.join(MANIFEST))
            .unwrap()
            .next_entity_id
    };
    let id = next();
    let saved = fs::read(root.join(SCENE)).unwrap();
    verify_readonly(&mut ui, root);
    click(&mut ui, "Apply");
    let frame = ui.frame(vec![]);
    text(&frame, "Add member");
    text(&frame, "灯座");
    text(&frame, MANIFEST);
    click(&mut ui, "Apply Changes");
    assert_eq!(next(), id + 1);
    let world = ui.app.state.world();
    assert_eq!(
        world
            .get::<PrefabInstance>(world.key(leaf).unwrap())
            .unwrap()
            .source_id,
        id
    );
    let asset = fs::read(root.join(ASSET)).unwrap();
    assert!(ui.app.state.undo().unwrap());
    let world = ui.app.state.world();
    assert!(world
        .get::<PrefabInstance>(world.key(leaf).unwrap())
        .is_none());
    assert_eq!(fs::read(root.join(ASSET)).unwrap(), asset);
    assert_eq!(fs::read(root.join(SCENE)).unwrap(), saved);
    assert_eq!(next(), id + 1);
}

#[test]
fn removal_lists_only_files_detaching_members_and_keeps_entities() {
    let (project, mut ui) = pillar();
    let root = &project.0;
    let mut other = EditorState::open(root.join(OTHER)).unwrap();
    let second = other
        .instantiate_prefab_file(Path::new(ASSET), None)
        .unwrap();
    other.save().unwrap();
    ui.app.state.select(Some(EntityId::from_raw(24)));
    ui.app.state.delete_selected().unwrap();
    ui.app.state.select(Some(EntityId::from_raw(22)));
    verify_readonly(&mut ui, root);
    click(&mut ui, "Apply");
    let frame = ui.frame(vec![]);
    for label in ["Remove member", "Top", SCENE, OTHER] {
        text(&frame, label);
    }
    assert!(visible_text(&frame, MANIFEST).is_none());
    click(&mut ui, "Apply Changes");
    for (scene, id) in [(SCENE, 24), (OTHER, second.raw() + 2)] {
        let saved = EditorState::open(root.join(scene)).unwrap();
        let world = saved.world();
        let key = world.key(EntityId::from_raw(id)).unwrap();
        assert!(world.get::<PrefabInstance>(key).is_none());
    }
    assert!(ui.app.state.undo().unwrap());
    let world = ui.app.state.world();
    assert!(world
        .get::<PrefabInstance>(world.key(EntityId::from_raw(24)).unwrap())
        .is_none());
}

#[test]
fn confirmation_never_replans_over_an_external_edit() {
    let (project, mut ui) = pillar();
    rename(&mut ui, "未提交");
    click(&mut ui, "Apply");
    let file = project.0.join(ASSET);
    let mut external = fs::read(&file).unwrap();
    external.push(b' ');
    fs::write(&file, &external).unwrap();
    click(&mut ui, "Apply Changes");
    assert_eq!(fs::read(file).unwrap(), external);
    assert!(ui.app.state.is_dirty());
    assert!(ui
        .app
        .status
        .as_deref()
        .unwrap()
        .contains("changed outside"));
    assert!(visible_text(&ui.frame(vec![]), "Apply Changes").is_none());
}

#[test]
fn preview_neither_recovers_pending_transactions_nor_submits_unchanged_assets() {
    let (project, mut ui) = pillar();
    let original = fs::read(project.0.join(ASSET)).unwrap();
    click(&mut ui, "Apply");
    text(
        &ui.frame(vec![]),
        "No changes to apply. Root placement stays in the scene.",
    );
    click(&mut ui, "Apply Changes");
    assert!(ui.app.windows.review.is_some());
    click(&mut ui, "Cancel");
    let pending = project.0.join(".xgc-prefab-apply.pending");
    fs::write(&pending, b"pending").unwrap();
    click(&mut ui, "Apply");
    assert!(ui.app.status.as_deref().unwrap().contains("Pending prefab"));
    assert_eq!(fs::read(pending).unwrap(), b"pending");
    assert_eq!(fs::read(project.0.join(ASSET)).unwrap(), original);
}

#[test]
fn changing_the_draft_or_closing_the_window_abandons_preview() {
    let (project, mut ui) = pillar();
    let original = fs::read(project.0.join(ASSET)).unwrap();
    rename(&mut ui, "第一版");
    click(&mut ui, "Apply");
    rename(&mut ui, "第二版");
    click(&mut ui, "Apply Changes");
    text(
        &ui.frame(vec![]),
        "Scene, selection or draft changed. Preview again.",
    );
    click(&mut ui, "Apply");
    super::unsaved::request_close(&mut ui);
    let output = ui.frame(vec![]);
    text(&output, "Save and Close");
    assert!(visible_text(&output, "Apply Changes").is_none());
    click(&mut ui, "Cancel");
    assert!(ui.app.state.is_dirty());
    assert_eq!(fs::read(project.0.join(ASSET)).unwrap(), original);
}

#[test]
#[ignore = "需要已准备的 XGC_SAVE_PROJECT 和 GPU，在临时独立工程中确认写回"]
fn preview_xgame_at_three_widths() {
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let dir = Scratch::new();
        let target = dir.0.join("写回测试");
        let mut state = EditorState::load(&root, false).unwrap();
        state.save_project_as(&target).unwrap();
        state.select(Some(EntityId::from_raw(22)));
        state.revert_selected_prefab().unwrap();
        state.save().unwrap();
        state
            .edit_field(
                EntityId::from_raw(23),
                Name::ID.0,
                "value",
                Value::String("中段".into()),
            )
            .unwrap();
        let label = match width {
            1280 => "core.name.value",
            1440 => {
                add_leaf(&mut state);
                "Add member"
            }
            _ => {
                state.select(Some(EntityId::from_raw(24)));
                state.delete_selected().unwrap();
                state.select(Some(EntityId::from_raw(22)));
                "Remove member"
            }
        };
        let before = fs::read(target.join(ASSET)).unwrap();
        let mut app = super::EditorApp::new(state, Default::default());
        let mut frame = super::gpu::frames_at(width, height, std::time::Instant::now);
        frame(&mut app, vec![], None);
        app.request_apply();
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], None);
        let (screen, _) = frame(
            &mut app,
            vec![],
            Some(&out.join(format!("preview-{width}.png"))),
        );
        text(&screen, label);
        assert_eq!(fs::read(target.join(ASSET)).unwrap(), before);
        for (action, name) in [
            ("Dock Right", "review-bottom"),
            ("Maximize", "review-side"),
            ("Restore", "review-max"),
            ("Dock Bottom", "review-return"),
        ] {
            super::gpu::press(
                width,
                &mut frame,
                &mut app,
                action,
                Some(&out.join(format!("{name}-{width}.png"))),
            );
            assert!(fs::read(target.join(ASSET)).unwrap() == before);
        }
        super::gpu::press(width, &mut frame, &mut app, "Apply Changes", None);
        assert!(
            app.status.as_deref().unwrap().starts_with("Applied "),
            "{:?}",
            app.status
        );
        assert!(fs::read_to_string(target.join(ASSET))
            .unwrap()
            .contains("中段"));
        assert!(app.state.is_dirty());
    }
}

#[test]
fn review_exposes_shared_roots_and_ignored_placement_without_blocking_scene() {
    let (project, mut ui) = pillar();
    let mut other = EditorState::open(project.0.join(OTHER)).unwrap();
    other
        .instantiate_prefab_file(Path::new(ASSET), None)
        .unwrap();
    other.save().unwrap();
    rename(&mut ui, "中段");
    ui.app
        .state
        .set_entity_position(EntityId::from_raw(22), [5., 2., 3.])
        .unwrap();
    click(&mut ui, "Apply");
    assert!(ui.app.prompt.is_none(), "预览挡住了工作区");
    let frame = ui.frame(vec![]);
    for label in [
        "Prefab Review",
        "Ignored",
        "Root position",
        "[5, 2, 3]",
        "Shared instances",
        OTHER,
        "Before",
        "After",
        "Middle",
        "中段",
    ] {
        text(&frame, label);
    }
    click(&mut ui, "Cancel");
}

#[test]
fn field_apply_rejects_a_new_shared_instance_created_after_the_preview() {
    let (project, mut ui) = pillar();
    let asset = project.0.join(ASSET);
    let bytes = fs::read(&asset).unwrap();
    rename(&mut ui, "中段");
    click(&mut ui, "Apply");
    let mut other = EditorState::open(project.0.join(OTHER)).unwrap();
    other
        .instantiate_prefab_file(Path::new(ASSET), None)
        .unwrap();
    other.save().unwrap();
    click(&mut ui, "Apply Changes");
    assert!(
        fs::read(&asset).unwrap() == bytes,
        "未预览新增共享实例仍然写回了源文件"
    );
    assert!(ui.app.state.is_dirty());
    click(&mut ui, "Apply");
    text(&ui.frame(vec![]), OTHER);
    click(&mut ui, "Apply Changes");
    assert!(fs::read_to_string(asset).unwrap().contains("中段"));
}

#[test]
fn review_survives_hiding_but_closing_forgets_the_plan_and_selection_requires_refresh() {
    let (project, mut ui) = pillar();
    let asset = project.0.join(ASSET);
    let before = fs::read(&asset).unwrap();
    rename(&mut ui, "中段");
    for action in ["Apply", "Hide", "Window", "Prefab Review"] {
        click(&mut ui, action);
    }
    text(&ui.frame(vec![]), "中段");
    ui.app.state.select(Some(EntityId::from_raw(23)));
    click(&mut ui, "Apply Changes");
    text(
        &ui.frame(vec![]),
        "Scene, selection or draft changed. Preview again.",
    );
    assert!(fs::read(&asset).unwrap() == before);
    for action in ["Close", "Window", "Prefab Review"] {
        click(&mut ui, action);
    }
    assert!(visible_text(&ui.frame(vec![]), "Apply Changes").is_none());
    click(&mut ui, "Preview Selection");
    text(
        &ui.frame(vec![]),
        "Selection #23    3 members after applying",
    );
    click(&mut ui, "Cancel");
    assert!(fs::read(&asset).unwrap() == before);
}

#[test]
fn preview_tracks_indirect_variant_instances_and_rejects_a_changed_layer() {
    let (project, mut ui) = pillar();
    let root = &project.0;
    let mut base = "3444c856a89c3140a1b95ceed99f4989".to_owned();
    for (i, name) in ["Bronze", "Brass"].iter().enumerate() {
        let path = root.join(format!("Prefabs/{name}.prefab.json"));
        xgc_store::save_prefab(
            &path,
            &xgc_store::PrefabDefinition::Variant {
                base: format!("guid://{base}"),
                overrides: vec![],
                structure: vec![],
            },
        )
        .unwrap();
        base = format!("{:032x}", i + 99);
        fs::write(
            path.with_extension("json.meta"),
            format!("(guid: \"{base}\", kind: Prefab)"),
        )
        .unwrap();
    }
    let mut other = EditorState::open(root.join(OTHER)).unwrap();
    let id = other
        .instantiate_prefab_file(Path::new("Prefabs/Brass.prefab.json"), None)
        .unwrap();
    other.save().unwrap();
    rename(&mut ui, "中段");
    let plan = ui.app.state.plan_selected_prefab().unwrap();
    let row = plan
        .shared_instances()
        .iter()
        .find(|r| r.scene == OTHER && r.id == id)
        .unwrap();
    assert!(row.saved && !row.draft);
    assert_eq!(row.variant.as_deref(), Some("Prefabs/Brass.prefab.json"));
    assert_eq!(plan.dependent_assets().count(), 2);
    let asset = fs::read(root.join(ASSET)).unwrap();
    let path = root.join("Prefabs/Bronze.prefab.json");
    let mut bytes = fs::read(&path).unwrap();
    bytes.push(b' ');
    fs::write(&path, &bytes).unwrap();
    assert!(ui
        .app
        .state
        .commit_prefab(plan)
        .unwrap_err()
        .contains("外部修改"));
    assert!(fs::read(root.join(ASSET)).unwrap() == asset && fs::read(path).unwrap() == bytes);
    assert!(ui.app.state.is_dirty());
}

fn add_variant(
    project: &Path,
    state: &mut EditorState,
    variant: &str,
    component: xgc_world::ComponentData,
) -> EntityId {
    let file = project.join(ASSET);
    let mut data = xgc_store::load_prefab(&file).unwrap().into_flat().unwrap();
    data.entities[0].components.push(component);
    xgc_store::save_prefab(&file, &xgc_store::PrefabDefinition::Flat { world: data }).unwrap();
    let path = project.join(variant);
    xgc_store::save_prefab(
        &path,
        &xgc_store::PrefabDefinition::Variant {
            base: "guid://3444c856a89c3140a1b95ceed99f4989".into(),
            overrides: vec![],
            structure: vec![],
        },
    )
    .unwrap();
    fs::write(
        path.with_extension("json.meta"),
        r#"(guid: "00000000000000000000000000000063", kind: Prefab)"#,
    )
    .unwrap();
    state.revert_selected_prefab().unwrap();
    let id = state
        .instantiate_prefab_file(Path::new(variant), None)
        .unwrap();
    state.save().unwrap();
    id
}
