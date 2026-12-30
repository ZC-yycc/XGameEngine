//! 用实际 Ground 和材质文件驱动工程属性面板，每个用例只编辑临时工程。
use super::{egui, text, unsaved::click, visible_text, EditorState, EntityId, HierarchyUi};
use crate::{app::first_frame_tests::static_project, scratch::Scratch};
use std::{fs, path::Path};
use xgc_world::Material;

mod lighting;

const BLUE: &str = "guid://17e23593a51c476c2f1047b0ca0c4389";
const GROUND: EntityId = EntityId::from_raw(12);

fn fixture() -> (Scratch, HierarchyUi<'static>) {
    let tmp = static_project();
    let root = &tmp.0;
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let mut data = xgc_store::load_world(&src.join("scenes/showcase.json")).unwrap();
    data.entities.retain(|e| e.id == GROUND);
    xgc_store::save_world(&root.join("showcase.json"), &data).unwrap();
    fs::create_dir_all(root.join("Resources")).unwrap();
    for file in [
        "Concrete.mat",
        "Concrete.mat.meta",
        "BlueGloss.mat",
        "BlueGloss.mat.meta",
    ] {
        fs::copy(
            src.join("Resources/Materials").join(file),
            root.join("Resources").join(file),
        )
        .unwrap();
    }
    fs::write(root.join("Resources/wrong.lua"), "return {}").unwrap();
    let mut state = EditorState::open(root).unwrap();
    state.select(Some(GROUND));
    let mut ui = HierarchyUi::with_state(state, 1280);
    ui.app.field_query = "render.material".into();
    (tmp, ui)
}

fn ground(state: &EditorState) -> &Material {
    let world = state.world();
    world.get::<Material>(world.key(GROUND).unwrap()).unwrap()
}

#[test]
fn inherited_roughness_tracks_binding_toggle_and_history() {
    let (tmp, mut ui) = fixture();
    let file = tmp.0.join("Resources/BlueGloss.mat");
    let before = fs::read(&file).unwrap();
    click(&mut ui, "Concrete.mat");
    click(&mut ui, "BlueGloss.mat");
    click(&mut ui, "Apply Material");
    let bound = ground(&ui.app.state).clone();
    ui.app.field_query = "roughness_override".into();
    let out = ui.frame(vec![]);
    let row = text(&out, "Roughness");
    assert!((row.y - text(&out, "Override").y).abs() < 2.);
    assert!((row.y - text(&out, "Local").y).abs() < 2.);
    assert!(visible_text(&out, "Metallic").is_none());
    click(&mut ui, "Override");
    let off = ground(&ui.app.state).clone();
    assert!(!off.roughness_override && !off.metallic_override);
    assert_eq!(off.roughness, bound.roughness);
    let out = ui.frame(vec![]);
    assert_eq!(text(&out, "Roughness"), row);
    assert!((row.y - text(&out, "Material").y).abs() < 2.);
    click(&mut ui, "0.35");
    assert_eq!(ground(&ui.app.state), &off);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ground(&ui.app.state), &bound);
    assert!(ui.app.state.redo().unwrap());
    text(&ui.frame(vec![]), "0.35");
    click(&mut ui, "Override");
    assert_eq!(ground(&ui.app.state), &bound);
    assert_eq!(fs::read(file).unwrap(), before);
}

#[test]
fn metallic_search_read_only_play_and_broken_material_use_the_model() {
    let (tmp, mut ui) = fixture();
    let file = tmp.0.join("Resources/Concrete.mat");
    fs::write(&file, "(metallic: 0.72, roughness: 0.27)").unwrap();
    ui.app.field_query = "Metallic".into();
    let view = ui.frame(vec![]);
    text(&view, "Metallic");
    text(&view, "0.72");
    assert!(visible_text(&view, "Roughness").is_none());
    click(&mut ui, "Override");
    assert!(ground(&ui.app.state).metallic_override);
    assert!(ground(&ui.app.state).roughness_override);
    assert!(ui.app.state.undo().unwrap());
    ui.app.state.play(Default::default()).unwrap();
    ui.app.state.select(Some(GROUND));
    click(&mut ui, "Override");
    assert!(!ground(&ui.app.state).metallic_override);
    ui.app.state.stop();
    assert!(!ui.app.state.can_undo());
    fs::write(&file, "bad material").unwrap();
    ui.app.refresh_assets();
    ui.app.field_query = "roughness".into();
    click(&mut ui, "Override");
    let view = ui.frame(vec![]);
    text(&view, "Model");
    text(&view, "0.45");
    click(&mut ui, "Roughness");
    let details = ui.frame(vec![]);
    text(&details, "render.material.roughness");
    text(&details, "Stored on entity");
    assert_eq!(fs::read_to_string(file).unwrap(), "bad material");
}

#[test]
fn editing_metallic_at_zero_does_not_write_a_negative_value() {
    let (_tmp, mut ui) = fixture();
    ui.app.field_query = "metallic".into();
    click(&mut ui, "Override");
    click(&mut ui, "0.00");
    ui.frame(vec![super::key(egui::Key::ArrowDown)]);
    assert_eq!(ground(&ui.app.state).metallic, 0.);
    ui.frame(vec![super::key(egui::Key::ArrowUp)]);
    assert_eq!(ground(&ui.app.state).metallic, 0.01);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ground(&ui.app.state).metallic, 0.);
    assert!(ground(&ui.app.state).metallic_override);
    assert!(ui.app.state.undo().unwrap());
    assert!(!ground(&ui.app.state).metallic_override && !ui.app.state.can_undo());
}

#[test]
fn pick_preview_cancel_and_preserve_overrides_through_history_and_reload() {
    let (tmp, mut ui) = fixture();
    let original = ground(&ui.app.state).clone();
    let before = fs::read(tmp.0.join("showcase.json")).unwrap();
    click(&mut ui, "Concrete.mat");
    let out = ui.frame(vec![]);
    text(&out, "Select Material");
    assert!(visible_text(&out, "wrong.lua").is_none());
    click(&mut ui, "BlueGloss.mat");
    let out = ui.frame(vec![]);
    text(&out, "Resources/BlueGloss.mat");
    text(&out, "Roughness 0.35");
    text(&out, "Entity override 0.90");
    click(&mut ui, "Cancel");
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
    click(&mut ui, "Concrete.mat");
    click(&mut ui, "BlueGloss.mat");
    click(&mut ui, "Apply Material");
    let expected = Material {
        asset: BLUE.into(),
        ..original.clone()
    };
    assert_eq!(ground(&ui.app.state), &expected);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ground(&ui.app.state), &original);
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
    assert!(ui.app.state.redo().unwrap());
    assert_eq!(fs::read(tmp.0.join("showcase.json")).unwrap(), before);
    click(&mut ui, "Save");
    assert_eq!(ground(&EditorState::open(&tmp.0).unwrap()), &expected);
}

pub(super) fn drag(ui: &mut HierarchyUi<'_>, from: &str, to: &str) {
    ui.app.content_open = Some(true);
    ui.frame(vec![]);
    let frame = ui.frame(vec![]);
    let src = text(&frame, from);
    let dst = text(&frame, to);
    assert!(src.y > 500. && dst.x > 920., "{src:?} → {dst:?}");
    ui.button(src, true);
    for pos in [src - egui::vec2(0., 18.), dst, dst] {
        ui.frame(vec![egui::Event::PointerMoved(pos)]);
    }
    ui.button(dst, false);
}

#[test]
fn dragging_a_script_is_rejected_and_material_drag_is_one_edit() {
    let (_tmp, mut ui) = fixture();
    drag(&mut ui, "wrong.lua", "Concrete.mat");
    assert!(ui
        .app
        .status
        .as_deref()
        .unwrap_or_default()
        .contains(".mat"));
    assert!(!ui.app.state.can_undo());
    drag(&mut ui, "BlueGloss.mat", "Concrete.mat");
    assert_eq!(ground(&ui.app.state).asset, BLUE);
    assert!(ui.app.state.undo().unwrap() && !ui.app.state.can_undo());
}

#[test]
fn picker_rechecks_file_and_identity_before_committing() {
    for file in ["BlueGloss.mat", "BlueGloss.mat.meta"] {
        let (tmp, mut ui) = fixture();
        click(&mut ui, "Concrete.mat");
        click(&mut ui, "BlueGloss.mat");
        fs::remove_file(tmp.0.join("Resources").join(file)).unwrap();
        click(&mut ui, "Apply Material");
        assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
        text(&ui.frame(vec![]), "Select Material");
        click(&mut ui, "Cancel");
    }
}

#[test]
fn missing_material_shows_entity_and_field_without_repairing_files() {
    let (tmp, mut ui) = fixture();
    let path = tmp.0.join("Resources/Concrete.mat");
    fs::remove_file(&path).unwrap();
    click(&mut ui, "Broken reference");
    text(&ui.frame(vec![]), "#12 Ground    render.material.asset");
    click(&mut ui, "BlueGloss.mat");
    click(&mut ui, "Apply Material");
    assert_eq!(ground(&ui.app.state).asset, BLUE);
    assert!(!path.exists());
}

#[test]
#[ignore = "只读打开 XGC_COMPONENT_PROJECT 指向的 XGame，需 wgpu 串行运行"]
fn material_override_at_three_widths() {
    use super::gpu;
    let root = std::path::PathBuf::from(std::env::var_os("XGC_COMPONENT_PROJECT").unwrap());
    let out = std::env::temp_dir().join("xgc-material-override");
    fs::create_dir_all(&out).unwrap();
    for width in [1280, 1440, 1920] {
        let mut state = EditorState::load(&root, false).unwrap();
        state.select(Some(GROUND));
        let original = ground(&state).clone();
        let mut app = super::EditorApp::new(state, Default::default());
        let mut frame = gpu::frames(width);
        let path = |tag: &str| out.join(format!("{tag}-{width}.png"));
        gpu::press(
            width,
            &mut frame,
            &mut app,
            "Concrete.mat",
            Some(&path("start")),
        );
        gpu::press(width, &mut frame, &mut app, "BlueGloss.mat", None);
        gpu::press(width, &mut frame, &mut app, "Apply Material", None);
        app.field_query = "roughness_override".into();
        gpu::press(width, &mut frame, &mut app, "Override", None);
        let current = ground(&app.state);
        assert_eq!(current.asset, BLUE);
        assert!(!current.roughness_override);
        assert_eq!(current.roughness, original.roughness);
        app.field_query = "render.material".into();
        let (first, _) = frame(&mut app, vec![], None);
        for _ in 0..8 {
            let (view, _) = frame(&mut app, vec![], None);
            for label in ["Inspector", "Metallic", "Roughness", "0.35"] {
                assert_eq!(text(&view, label), text(&first, label));
            }
        }
        gpu::press(
            width,
            &mut frame,
            &mut app,
            "BlueGloss.mat",
            Some(&path("asset")),
        );
        gpu::press(width, &mut frame, &mut app, "Clear Reference", None);
        frame(&mut app, vec![], None);
        let (model, _) = frame(&mut app, vec![], Some(&path("model")));
        text(&model, "Model");
        text(&model, "0.45");
        for _ in 0..3 {
            assert!(app.state.undo().unwrap());
        }
        assert_eq!(ground(&app.state), &original);
        assert!(!app.state.can_undo() && !app.state.is_dirty());
    }
}

#[test]
#[ignore = "需要 GPU 和已准备的 XGC_SAVE_PROJECT，输出到 XGC_MATERIAL_OUTPUT 下的新目录"]
fn xgame_picker_at_three_widths() {
    let source = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_MATERIAL_OUTPUT").unwrap());
    for width in [1280, 1440, 1920] {
        let target = out.join(format!("材质 试作 {width}"));
        let mut state = EditorState::load(&source, false).unwrap();
        state.save_project_as(&target).unwrap();
        state.select(Some(GROUND));
        let original = ground(&state).clone();
        let expected = Material {
            asset: BLUE.into(),
            ..original.clone()
        };
        let mut app = super::EditorApp::new(state, Default::default());
        let mut frame = super::gpu::frames(width);
        let mut press =
            |app: &mut super::EditorApp<'_>, label: &str, shot: Option<&str>, filter: bool| {
                if filter {
                    frame(app, vec![egui::Event::Text("render.material".into())], None);
                }
                let path = shot.map(|step| out.join(format!("{step}-{width}.png")));
                // 与其他选择器共用实际双击判定窗口，单击到期后再找列表项。
                super::gpu::press(width, &mut frame, app, label, path.as_deref());
            };
        press(&mut app, "Search properties", None, false);
        press(&mut app, "Concrete.mat", Some("original"), true);
        press(&mut app, "BlueGloss.mat", None, false);
        press(&mut app, "Apply Material", Some("preview"), false);
        assert_eq!(ground(&app.state), &expected);
        press(&mut app, "Undo", Some("bound"), false);
        assert_eq!(ground(&app.state), &original);
        press(&mut app, "Redo", None, false);
        assert_eq!(ground(&app.state), &expected);
        press(&mut app, "Save", None, false);
        assert!(!app.state.is_dirty());
        app.state = EditorState::open(&target).unwrap();
        assert_eq!(ground(&app.state), &expected);
        app.state.select(Some(GROUND));
        press(&mut app, "BlueGloss.mat", None, false);
        press(
            &mut app,
            "scenes/showcase.json    #12 Ground",
            Some("references"),
            false,
        );
        assert!(app.prompt.is_none() && app.windows.picker.is_none());
        assert_eq!(app.state.selected(), Some(GROUND));
    }
}

#[test]
fn filtering_material_does_not_push_the_inspector_into_the_viewport() {
    let (_tmp, mut ui) = fixture();
    ui.frame(vec![]);
    let first = text(&ui.frame(vec![]), "Inspector");
    for _ in 0..24 {
        ui.frame(vec![]);
    }
    let last = text(&ui.frame(vec![]), "Inspector");
    assert!(
        (first.x - last.x).abs() < 1.,
        "Inspector 随帧漂移 {first:?} → {last:?}"
    );
}

#[test]
fn real_color_can_be_checked_without_deselecting_or_editing() {
    let (_tmp, mut ui) = fixture();
    click(&mut ui, "Original");
    assert_eq!(ui.app.highlighted_entity(), None);
    assert_eq!(ui.app.state.selected(), Some(GROUND));
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Original");
    assert_eq!(ui.app.highlighted_entity(), Some(GROUND));
    click(&mut ui, "Concrete.mat");
    click(&mut ui, "BlueGloss.mat");
    click(&mut ui, "Apply Material");
    assert_eq!(ui.app.state.selected(), Some(GROUND));
    assert_eq!(ui.app.highlighted_entity(), None);
    click(&mut ui, "Original");
    ui.app.state.undo().unwrap();
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn references_follow_drafts_prefabs_and_confirm_before_switching_scenes() {
    let (tmp, mut ui) = fixture();
    let mut data = ui.app.state.world().world_data();
    data.entities[0].id = EntityId::from_raw(23);
    xgc_store::save_world(&tmp.0.join("empty.json"), &data).unwrap();
    xgc_store::save_prefab(
        &tmp.0.join("Resources/plate.prefab.json"),
        &xgc_store::PrefabDefinition::Flat { world: data },
    )
    .unwrap();
    click(&mut ui, "Concrete.mat");
    let out = ui.frame(vec![]);
    text(&out, "References 3");
    text(&out, "Resources/plate.prefab.json    #23 Ground");
    click(&mut ui, "BlueGloss.mat");
    click(&mut ui, "Apply Material");
    click(&mut ui, "Content Browser");
    let out = ui.frame(vec![]);
    let pos = text(&out, "Concrete.mat");
    ui.click(pos);
    click(&mut ui, "Materials");
    text(&ui.frame(vec![]), "References 2");
    click(&mut ui, "empty.json    #23 Ground");
    click(&mut ui, "Cancel");
    assert!(ui.app.state.is_dirty());
    assert_eq!(ui.app.state.selected(), Some(GROUND));
    click(&mut ui, "Materials");
    click(&mut ui, "empty.json    #23 Ground");
    click(&mut ui, "Save and Open");
    assert_eq!(ui.app.state.current_scene(), Some("empty.json"));
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(23)));
    assert_eq!(ui.app.field_query, "render.material");
    assert_eq!(ground(&EditorState::open(&tmp.0).unwrap()).asset, BLUE);
}

#[test]
fn find_missing_material_without_prior_selection_or_project_writes() {
    let (tmp, mut ui) = fixture();
    let root = &tmp.0;
    fs::remove_file(root.join("Resources/Concrete.mat")).unwrap();
    let lock = root.join(".xgc-project.lock");
    if lock.exists() {
        fs::remove_file(&lock).unwrap();
    }
    let snapshot = || {
        xgc_asset::find_files(root, |_| true)
            .unwrap()
            .into_iter()
            .map(|p| {
                (
                    fs::metadata(&p).unwrap().modified().unwrap(),
                    fs::read(&p).unwrap(),
                    p,
                )
            })
            .collect::<Vec<_>>()
    };
    let before = snapshot();
    ui.app.state.select(None);
    ui.app.field_query.clear();
    click(&mut ui, "Content Browser");
    click(&mut ui, "Materials");
    text(&ui.frame(vec![]), "Broken references 1");
    click(&mut ui, "showcase.json    #12 Ground");
    assert_eq!(ui.app.state.selected(), Some(GROUND));
    click(&mut ui, "Broken reference");
    click(&mut ui, "Search Material paths");
    ui.frame(vec![egui::Event::Text("bluegloss".into())]);
    let out = ui.frame(vec![]);
    text(&out, "BlueGloss.mat");
    click(&mut ui, "Cancel");
    assert!(visible_text(&ui.frame(vec![]), "wrong.lua").is_some()); // 关闭后回到原来的完整清单
    assert_eq!(snapshot(), before);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn malformed_asset_and_duplicate_guid_cannot_be_applied() {
    for duplicate in [true, false] {
        let (tmp, mut ui) = fixture();
        let files = tmp.0.join("Resources");
        if duplicate {
            fs::copy(files.join("BlueGloss.mat.meta"), files.join("z.mat.meta")).unwrap();
        } else {
            fs::write(files.join("BlueGloss.mat"), "not a material").unwrap();
        }
        click(&mut ui, "Concrete.mat");
        click(&mut ui, "BlueGloss.mat");
        click(&mut ui, "Apply Material");
        assert!(!ui.app.state.can_undo() && ui.app.windows.picker.is_some());
        click(&mut ui, "Cancel");
        drag(&mut ui, "BlueGloss.mat", "Concrete.mat");
        assert!(!ui.app.state.can_undo() && ui.app.status.is_some());
    }
}

#[test]
fn clearing_and_using_a_relative_material_without_creating_metadata() {
    let (tmp, mut ui) = fixture();
    let path = tmp.0.join("Resources/BlueGloss.mat.meta");
    fs::remove_file(&path).unwrap();
    click(&mut ui, "Concrete.mat");
    click(&mut ui, "Clear Reference");
    assert!(ground(&ui.app.state).asset.is_empty());
    click(&mut ui, "Select Material");
    click(&mut ui, "Search Material paths");
    ui.frame(vec![egui::Event::Text("eGlOs".into())]);
    let frame = ui.frame(vec![]);
    assert!(visible_text(&frame, "Concrete.mat").is_none());
    click(&mut ui, "BlueGloss.mat");
    click(&mut ui, "Apply Material");
    assert_eq!(ground(&ui.app.state).asset, "Resources/BlueGloss.mat");
    assert!(!path.exists());
    ui.app.state.undo().unwrap();
    assert!(ground(&ui.app.state).asset.is_empty());
    ui.app.state.undo().unwrap();
    assert!(!ui.app.state.is_dirty());
    ui.app.state.play(Default::default()).unwrap();
    assert!(ui
        .app
        .state
        .bind_resources(crate::resource_ops::Binding::Material, &[GROUND], None)
        .is_err());
    ui.app.state.stop();
    assert!(!ui.app.state.can_undo());
}

#[test]
fn material_binding_is_visible_on_ground_before_filtering() {
    let (_tmp, mut ui) = fixture();
    ui.app.field_query.clear();
    for width in [1280, 1440, 1920] {
        ui.width = width;
        ui.frame(vec![]);
        let out = ui.frame(vec![]);
        let pos = text(&out, "Concrete.mat");
        assert!(
            pos.y < 678. && pos.x < width as f32 - 40.,
            "{width} {pos:?}"
        );
    }
}

#[test]
fn resource_window_dock_hide_recover_and_bind_only_the_inspected_target() {
    let (_tmp, mut ui) = fixture();
    let original = ground(&ui.app.state).clone();
    click(&mut ui, "Concrete.mat");
    assert!(ui.app.prompt.is_none(), "资源选择仍会阻断工作区");
    click(&mut ui, "BlueGloss.mat");
    click(&mut ui, "Dock Right");
    text(&ui.frame(vec![]), "Resources/BlueGloss.mat");
    click(&mut ui, "Maximize");
    click(&mut ui, "Restore");
    click(&mut ui, "Dock Bottom");
    click(&mut ui, "Hide");
    assert!(visible_text(&ui.frame(vec![]), "Select Material").is_none());
    click(&mut ui, "Window");
    click(&mut ui, "Resource Picker");
    text(&ui.frame(vec![]), "Resources/BlueGloss.mat");
    click(&mut ui, "Entity");
    assert_ne!(ui.app.state.selected(), Some(GROUND));
    click(&mut ui, "Apply Material");
    assert_eq!(ground(&ui.app.state), &original);
    click(&mut ui, "#12");
    click(&mut ui, "Apply Material");
    assert_eq!(ground(&ui.app.state).asset, BLUE);
    assert!(ui.app.state.undo().unwrap());
    assert_eq!(ground(&ui.app.state), &original);
    assert!(ui.app.state.undo().unwrap());
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Window");
    click(&mut ui, "Resource Picker");
    text(&ui.frame(vec![]), "Material References");
    click(&mut ui, "Close");
    assert!(visible_text(&ui.frame(vec![]), "Resource Picker").is_none());
}

#[test]
#[ignore = "需要 GPU 与 XGC_SAVE_PROJECT，在只读工程检查停靠、搜索、草稿与返回"]
fn resource_window_workflow_at_three_widths() {
    use super::{
        gpu::{frames_at, press},
        EditorApp,
    };
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let mut state = EditorState::load(&root, false).unwrap();
        state.select(Some(GROUND));
        let original = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        app.field_query = "render.material".into();
        let mut frame = frames_at(w, h, std::time::Instant::now);
        let path = |label: &str| out.join(format!("{label}-{w}.png"));
        press(w, &mut frame, &mut app, "Concrete.mat", None);
        press(w, &mut frame, &mut app, "BlueGloss.mat", None);
        press(w, &mut frame, &mut app, "Dock Right", Some(&path("bottom")));
        press(w, &mut frame, &mut app, "Maximize", Some(&path("side")));
        press(w, &mut frame, &mut app, "Restore", Some(&path("max")));
        press(w, &mut frame, &mut app, "Dock Bottom", None);
        press(w, &mut frame, &mut app, "#13", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Apply Material",
            Some(&path("blocked")),
        );
        assert_eq!(app.state.world().world_data(), original);
        assert!(!app.state.can_undo());
        press(w, &mut frame, &mut app, "Cancel", None);
        assert!(app.windows.picker.is_none());
        press(w, &mut frame, &mut app, "Window", None);
        press(w, &mut frame, &mut app, "Resource Picker", None);
        press(w, &mut frame, &mut app, "Close", Some(&path("browse")));
        app.add_model(Some("Resources/Box.glb".into()));
        press(w, &mut frame, &mut app, "Box", None);
        frame(&mut app, vec![egui::Event::Text("桥墩・교각".into())], None);
        press(w, &mut frame, &mut app, "Hide", Some(&path("draft")));
        press(w, &mut frame, &mut app, "Model draft", None);
        text(&frame(&mut app, vec![], None).0, "桥墩・교각");
        press(w, &mut frame, &mut app, "Cancel", None);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
        assert_eq!(app.state.world().world_data(), original);
    }
}

#[test]
fn scene_tabs_locating_reference_keeps_picking_protection_without_restoring_old_filters() {
    let (tmp, mut ui) = fixture();
    let mut data = ui.app.state.world().world_data();
    let id = EntityId::from_raw(23);
    data.entities[0].id = id;
    xgc_store::save_world(&tmp.0.join("empty.json"), &data).unwrap();
    let bytes = fs::read(tmp.0.join("empty.json")).unwrap();
    click(&mut ui, "empty");
    super::visibility::toggle(&mut ui, "#23", true);
    assert!(!ui.app.tree.pickable(id));
    click(&mut ui, "Search objects");
    ui.frame(vec![egui::Event::Paste("No such object".into())]);
    text(&ui.frame(vec![]), "No matching objects");
    click(&mut ui, "showcase");
    click(&mut ui, "Concrete.mat");
    click(&mut ui, "empty.json    #23 Ground");
    ui.frame(vec![]);
    assert_eq!(ui.app.state.current_scene(), Some("empty.json"));
    assert_eq!(ui.app.state.selected(), Some(id));
    assert_eq!(ui.app.field_query, "render.material");
    assert!(ui.app.object_query.is_empty());
    assert!(!ui.app.tree.pickable(id), "跨场景定位解除了拾取保护");
    assert_eq!(fs::read(tmp.0.join("empty.json")).unwrap(), bytes);
    assert!(!ui.app.state.is_dirty());
}
