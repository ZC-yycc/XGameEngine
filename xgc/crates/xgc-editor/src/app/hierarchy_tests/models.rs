//! 从展示关卡的 Spinner 出发，测试内建、二进制和外链模型的实际属性操作。
use super::{
    egui, materials::drag, text, unsaved::click, visible_text, EditorApp, EditorState, EntityId,
    HierarchyUi,
};
use crate::{
    fixtures::{model_project, SPINNER},
    scratch::Scratch,
};
use std::fs;
use xgc_world::{Material, MeshRenderer};

mod clips;
mod references;

const BOX: &str = "guid://43b41a2008432f77ca7fbca93854f890";
const FOX: &str = "guid://247e6655b676415d6c77cb91ceb3281b";

fn workspace(tmp: &Scratch) -> HierarchyUi<'static> {
    let mut state = EditorState::open(&tmp.0).unwrap();
    state.select(Some(SPINNER));
    let mut ui = HierarchyUi::with_state(state, 1280);
    ui.app.field_query = "render.mesh".into();
    ui
}

fn model(state: &EditorState) -> &str {
    let w = state.world();
    &w.get::<MeshRenderer>(w.key(SPINNER).unwrap())
        .unwrap()
        .model
}

#[test]
fn bind_and_reopen_without_editing_material_or_model_files() {
    let tmp = model_project();
    let mut ui = workspace(&tmp);
    let original = ui.app.state.world().world_data();
    let w = ui.app.state.world();
    let material = w.get::<Material>(w.key(SPINNER).unwrap()).unwrap().clone();
    let scene = tmp.0.join("showcase.json");
    let bytes = fs::read(&scene).unwrap();
    click(&mut ui, "Built-in cube");
    let out = ui.frame(vec![]);
    text(&out, "Select Model");
    assert!(visible_text(&out, "bad.mat").is_none());
    click(&mut ui, "Search Model paths");
    ui.frame(vec![egui::Event::Text("foX".into())]);
    let out = ui.frame(vec![]);
    assert!(visible_text(&out, "Box.glb").is_none());
    click(&mut ui, "Fox.gltf");
    text(&ui.frame(vec![]), "Resources/Fox.gltf");
    click(&mut ui, "Cancel");
    assert_eq!(ui.app.state.world().world_data(), original);
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Built-in cube");
    click(&mut ui, "Box.glb");
    click(&mut ui, "Apply Model");
    assert_eq!(model(&ui.app.state), BOX);
    ui.app.state.undo().unwrap();
    assert_eq!(model(&ui.app.state), "builtin://cube");
    assert!(!ui.app.state.can_undo());
    ui.app.state.redo().unwrap();
    assert_eq!(fs::read(&scene).unwrap(), bytes);
    click(&mut ui, "Save");
    let mut ui = workspace(&tmp);
    assert_eq!(model(&ui.app.state), BOX);
    let w = ui.app.state.world();
    assert_eq!(
        w.get::<Material>(w.key(SPINNER).unwrap()).unwrap(),
        &material
    );
    click(&mut ui, "Box.glb");
    text(&ui.frame(vec![]), "showcase.json    #16 Spinner");
    click(&mut ui, "Built-in cube");
    click(&mut ui, "Apply Model");
    click(&mut ui, "Save");
    assert_eq!(model(&EditorState::open(&tmp.0).unwrap()), "builtin://cube");
}

#[test]
fn drag_only_accepts_decodable_models_and_preserves_undo() {
    let tmp = model_project();
    let mut ui = workspace(&tmp);
    drag(&mut ui, "bad.mat", "Built-in cube");
    assert!(ui.app.status.as_deref().unwrap_or("").contains(".glb"));
    assert!(!ui.app.state.can_undo());
    drag(&mut ui, "Fox.gltf", "Built-in cube");
    assert_eq!(model(&ui.app.state), FOX);
    ui.app.state.undo().unwrap();
    fs::write(tmp.0.join("Resources/Box.glb"), "bad").unwrap();
    drag(&mut ui, "Box.glb", "Built-in cube");
    assert!(ui.app.state.can_redo() && !ui.app.state.can_undo());
    assert_eq!(model(&ui.app.state), "builtin://cube");
}

#[test]
fn preview_rechecks_gltf_buffer_texture_and_metadata() {
    for name in ["Fox.bin", "Texture.png", "Fox.gltf.meta"] {
        let tmp = model_project();
        let mut ui = workspace(&tmp);
        click(&mut ui, "Built-in cube");
        click(&mut ui, "Fox.gltf");
        let file = tmp.0.join("Resources").join(name);
        fs::remove_file(&file).unwrap();
        click(&mut ui, "Apply Model");
        assert!(!ui.app.state.is_dirty() && ui.app.windows.picker.is_some());
        assert_eq!(model(&ui.app.state), "builtin://cube");
        assert!(!file.exists());
        click(&mut ui, "Cancel");
    }
}

#[test]
fn find_missing_model_from_browser_without_writing() {
    let tmp = model_project();
    let scene = tmp.0.join("showcase.json");
    let original = fs::read_to_string(&scene).unwrap();
    fs::write(&scene, original.replace("builtin://cube", "missing.glb")).unwrap();
    let mut ui = workspace(&tmp);
    ui.app.state.select(None);
    let snapshot = || {
        xgc_asset::find_files(&tmp.0, |_| true)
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
    click(&mut ui, "Content Browser");
    click(&mut ui, "Models");
    text(&ui.frame(vec![]), "Broken references 1");
    click(&mut ui, "showcase.json    #16 Spinner");
    assert_eq!(ui.app.state.selected(), Some(SPINNER));
    assert_eq!(ui.app.field_query, "render.mesh");
    click(&mut ui, "Content Browser");
    click(&mut ui, "Broken reference");
    text(&ui.frame(vec![]), "#16 Spinner    render.mesh.model");
    click(&mut ui, "Fox.gltf");
    click(&mut ui, "Cancel");
    assert_eq!(before, snapshot());
    assert!(!ui.app.state.is_dirty());
}

fn set_reference(data: &mut xgc_world::WorldData, reference: &str) {
    use xgc_reflect::Component;
    let mesh = data.entities[0]
        .components
        .iter_mut()
        .find(|c| c.component == MeshRenderer::ID)
        .unwrap();
    mesh.fields
        .iter_mut()
        .find(|(name, _)| name == "model")
        .unwrap()
        .1 = xgc_reflect::Value::String(reference.into());
}

#[test]
fn short_paths_obey_search_order_and_share_references_with_guid_and_project_path() {
    let tmp = model_project();
    let path = tmp.0.join("project.xgc");
    let mut manifest = xgc_store::load_project(&path).unwrap();
    manifest.search_paths = vec!["Library".into(), "Resources".into()];
    xgc_store::save_project(&path, &manifest).unwrap();
    let scene = tmp.0.join("showcase.json");
    let mut data = xgc_store::load_world(&scene).unwrap();
    set_reference(&mut data, "Box.glb");
    xgc_store::save_world(&scene, &data).unwrap();
    data.entities[0].id = EntityId::from_raw(23);
    set_reference(&mut data, "Resources/Box.glb");
    xgc_store::save_world(&tmp.0.join("empty.json"), &data).unwrap();
    set_reference(&mut data, BOX);
    xgc_store::save_prefab(
        &tmp.0.join("Resources/test.prefab.json"),
        &xgc_store::PrefabDefinition::Flat { world: data },
    )
    .unwrap();
    let mut ui = workspace(&tmp);
    click(&mut ui, "Box.glb");
    let out = ui.frame(vec![]);
    text(&out, "Resources/Box.glb");
    text(&out, "References 3");
    text(&out, "Resources/test.prefab.json    #23 Spinner");
    click(&mut ui, "Apply Model");
    assert_eq!(model(&ui.app.state), "Box.glb");
    assert!(!ui.app.state.is_dirty());
    // 提前出现的搜索根里有同名模型。刷新后短路径应跟随新命中，直接路径与 GUID 保持不变。
    fs::create_dir(tmp.0.join("Library")).unwrap();
    fs::copy(
        tmp.0.join("Resources/Box.glb"),
        tmp.0.join("Library/Box.glb"),
    )
    .unwrap();
    click(&mut ui, "Box.glb");
    click(&mut ui, "Refresh");
    text(&ui.frame(vec![]), "References 2");
    click(&mut ui, "Cancel");
    click(&mut ui, "Box.glb");
    let out = ui.frame(vec![]);
    text(&out, "Library/Box.glb");
    text(&out, "References 1");
    click(&mut ui, "Apply Model");
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Box.glb");
    click(&mut ui, "Built-in plane");
    click(&mut ui, "Apply Model");
    assert_eq!(model(&ui.app.state), "builtin://plane");
    click(&mut ui, "Built-in plane");
    click(&mut ui, "Search Model paths");
    ui.frame(vec![egui::Event::Text("resources/box".into())]);
    click(&mut ui, "Box.glb");
    click(&mut ui, "Apply Model");
    assert_eq!(model(&ui.app.state), BOX);
}

#[test]
fn gltf_rejects_unavailable_or_outside_dependencies_and_duplicate_identity() {
    let tmp = model_project();
    let dir = tmp.0.join("Resources");
    let path = dir.join("Fox.gltf");
    let fox = fs::read_to_string(&path).unwrap();
    fs::write(&path, fox.replace("Fox.bin", "../../external.bin")).unwrap();
    fs::copy(dir.join("Box.glb.meta"), dir.join("z.glb.meta")).unwrap();
    let mut ui = workspace(&tmp);
    click(&mut ui, "Built-in cube");
    for item in ["Fox.gltf", "Box.glb"] {
        click(&mut ui, item);
        click(&mut ui, "Apply Model");
        assert!(ui.app.windows.picker.is_some() && !ui.app.state.is_dirty());
        assert!(!ui.app.state.can_undo());
    }
    click(&mut ui, "Cancel");
}

#[test]
fn use_unnumbered_model_and_reject_change_after_preview() {
    let tmp = model_project();
    let path = tmp.0.join("Resources/local.glb");
    let src = tmp.0.join("Resources/Box.glb");
    fs::copy(&src, &path).unwrap();
    let mut ui = workspace(&tmp);
    click(&mut ui, "Built-in cube");
    click(&mut ui, "local.glb");
    fs::copy(
        tmp.0.join("Resources/Box.glb.meta"),
        tmp.0.join("Resources/local.glb.meta"),
    )
    .unwrap();
    click(&mut ui, "Apply Model");
    assert!(ui.app.windows.picker.is_some());
    assert!(!ui.app.state.is_dirty());
    fs::remove_file(tmp.0.join("Resources/local.glb.meta")).unwrap();
    click(&mut ui, "Refresh");
    click(&mut ui, "Apply Model");
    assert_eq!(model(&ui.app.state), "Resources/local.glb");
    click(&mut ui, "Save");
    assert_eq!(model(&workspace(&tmp).app.state), "Resources/local.glb");
    assert!(!tmp.0.join("Resources/local.glb.meta").exists());
}

use super::gpu::{pointer, press};

#[test]
#[ignore = "需要 GPU 和已准备的 XGC_SAVE_PROJECT。使用全新的 XGC_MODEL_OUTPUT 目录"]
fn xgame_model_picker_at_three_widths() {
    use super::key;
    use crate::gizmo::project;
    let root = std::path::PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = std::path::PathBuf::from(std::env::var_os("XGC_MODEL_OUTPUT").unwrap());
    let id = EntityId::from_raw(17);
    for width in [1280, 1440, 1920] {
        let target = out.join(format!("模型 试作 {width}"));
        let mut state = EditorState::load(&root, false).unwrap();
        state.save_project_as(&target).unwrap();
        let object = |state: &EditorState| {
            let w = state.world();
            w.get::<MeshRenderer>(w.key(id).unwrap())
                .unwrap()
                .model
                .clone()
        };
        assert_eq!(object(&state), "builtin://sphere");
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = super::gpu::frames(width);
        let shot = |step: &str| out.join(format!("{step}-{width}.png"));
        press(width, &mut frame, &mut app, "#17", None);
        assert_eq!(app.state.selected(), Some(id));
        press(
            width,
            &mut frame,
            &mut app,
            "Built-in sphere",
            Some(&shot("sphere")),
        );
        press(width, &mut frame, &mut app, "Fox.gltf", None);
        press(width, &mut frame, &mut app, "Box.glb", Some(&shot("fox")));
        press(
            width,
            &mut frame,
            &mut app,
            "Apply Model",
            Some(&shot("box")),
        );
        assert_eq!(object(&app.state), BOX);
        press(width, &mut frame, &mut app, "Undo", Some(&shot("bound")));
        assert_eq!(object(&app.state), "builtin://sphere");
        // 在同一视角寻找球体轮廓外、盒体角落内的一条射线，排除只按 AABB 或旧网格拾取。
        let size = app.viewport.as_ref().unwrap().size;
        let view = app.orbit.view(size);
        let corners = app
            .viewport
            .as_mut()
            .unwrap()
            .renderer
            .selection_bounds(app.state.world(), &[id])
            .unwrap()
            .unwrap()
            .corners();
        let center = app.state.entity_position(id).unwrap();
        let rays: Vec<_> = corners
            .into_iter()
            .map(|p| {
                let inside = std::array::from_fn(|i| center[i] + 0.9 * (p[i] - center[i]));
                let xy = project(view.0, inside, [1., 1.]).unwrap();
                [2. * xy[0] - 1., 1. - 2. * xy[1]]
            })
            // 窄视口只能点到盒子的一部分。边缘外的射线也可能与几何相交。
            .filter(|p| p.iter().all(|n| n.abs() < 0.99))
            .filter(|&p| {
                app.viewport
                    .as_mut()
                    .unwrap()
                    .renderer
                    .pick(app.state.world(), view, p, |_| true)
                    .unwrap()
                    .map(|v| v.entity)
                    != Some(id)
            })
            .collect();
        assert!(!rays.is_empty());
        press(width, &mut frame, &mut app, "Redo", None);
        let ray = rays
            .into_iter()
            .find(|&p| {
                app.viewport
                    .as_mut()
                    .unwrap()
                    .renderer
                    .pick(app.state.world(), view, p, |_| true)
                    .unwrap()
                    .map(|v| v.entity)
                    == Some(id)
            })
            .expect("换模后未命中盒角");
        press(width, &mut frame, &mut app, "Save", None);
        app.state = EditorState::open(&target).unwrap();
        assert_eq!(object(&app.state), BOX);
        let (_, rect) = frame(&mut app, vec![], None);
        let pixel = rect.min
            + egui::vec2(
                (1. + ray[0]) * 0.5 * rect.width(),
                (1. - ray[1]) * 0.5 * rect.height(),
            );
        assert!(
            rect.contains(pixel),
            "拾取点 {pixel:?} 不在场景视口 {rect:?} 内，射线 {ray:?}"
        );
        frame(&mut app, vec![egui::Event::PointerMoved(pixel)], None);
        for down in [true, false] {
            frame(&mut app, vec![pointer(pixel, down)], None);
        }
        assert_eq!(app.state.selected(), Some(id), "实际视口拾取失败 {width}");
        frame(&mut app, vec![key(egui::Key::F)], Some(&shot("focused")));
        let focused = app.orbit.view(size);
        assert_ne!(focused, view);
        let bounds = app
            .viewport
            .as_mut()
            .unwrap()
            .renderer
            .selection_bounds(app.state.world(), &[id])
            .unwrap()
            .unwrap();
        for corner in bounds.corners() {
            let p = project(focused.0, corner, [1., 1.]).unwrap();
            assert!(p.iter().all(|v| (0.02..0.98).contains(v)));
        }
        press(width, &mut frame, &mut app, "Box.glb", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Built-in sphere",
            Some(&shot("references")),
        );
        press(width, &mut frame, &mut app, "Apply Model", None);
        assert_eq!(object(&app.state), "builtin://sphere");
        frame(&mut app, vec![], Some(&shot("restored")));
        assert_ne!(
            app.viewport
                .as_mut()
                .unwrap()
                .renderer
                .pick(app.state.world(), view, ray, |_| true)
                .unwrap()
                .map(|v| v.entity),
            Some(id)
        );
        assert_eq!(object(&EditorState::open(&target).unwrap()), BOX);
    }
}

#[test]
fn missing_world_transform_is_explained_and_repaired_in_one_undoable_step() {
    use xgc_reflect::Component;
    use xgc_world::{GlobalTransform, Transform};

    let tmp = model_project();
    let scene = tmp.0.join("showcase.json");
    let mut data = xgc_store::load_world(&scene).unwrap();
    data.entities[0]
        .components
        .retain(|c| c.component != GlobalTransform::ID);
    set_reference(&mut data, BOX);
    xgc_store::save_world(&scene, &data).unwrap();
    let mut ui = workspace(&tmp);
    let global = |state: &EditorState| {
        let w = state.world();
        w.get::<GlobalTransform>(w.key(SPINNER).unwrap()).cloned()
    };
    let expected = {
        let w = ui.app.state.world();
        GlobalTransform::from_local(w.get::<Transform>(w.key(SPINNER).unwrap()).unwrap())
    };
    assert_ne!(expected.position, [0.; 3]);
    assert!(global(&ui.app.state).is_none());
    let output = ui.frame(vec![]);
    text(&output, "Mesh hidden");
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Add World Transform");
    assert_eq!(global(&ui.app.state).as_ref(), Some(&expected));
    assert_eq!(model(&ui.app.state), BOX);
    assert!(visible_text(&ui.frame(vec![]), "Add World Transform").is_none());
    ui.app.state.undo().unwrap();
    assert!(global(&ui.app.state).is_none() && !ui.app.state.is_dirty());
    ui.app.state.redo().unwrap();
    assert_eq!(global(&ui.app.state).as_ref(), Some(&expected));
    click(&mut ui, "Save");
    assert_eq!(
        global(&EditorState::open(&tmp.0).unwrap()).as_ref(),
        Some(&expected)
    );
}

#[test]
fn resource_session_cannot_apply_to_the_same_entity_in_a_reopened_project() {
    let tmp = model_project();
    let mut ui = workspace(&tmp);
    click(&mut ui, "Built-in cube");
    click(&mut ui, "Box.glb");
    ui.app.state = EditorState::open(&tmp.0).unwrap();
    ui.app.state.select(Some(SPINNER));
    click(&mut ui, "Apply Model");
    assert_eq!(model(&ui.app.state), "builtin://cube");
    assert!(!ui.app.state.can_undo() && !ui.app.state.is_dirty());
}

#[test]
fn resource_session_cannot_substitute_a_new_guid_during_browser_refresh() {
    let tmp = model_project();
    let mut ui = workspace(&tmp);
    click(&mut ui, "Built-in cube");
    click(&mut ui, "Box.glb");
    let meta = tmp.0.join("Resources/Box.glb.meta");
    let old = fs::read_to_string(&meta).unwrap();
    let new = "11111111111111111111111111111111";
    fs::write(&meta, old.replace(&BOX[7..], new)).unwrap();
    ui.app.refresh_assets();
    ui.app.ensure_resources();
    assert_eq!(
        ui.app
            .resources
            .as_ref()
            .unwrap()
            .reference("Resources/Box.glb")
            .unwrap(),
        format!("guid://{new}")
    );
    click(&mut ui, "Apply Model");
    assert_eq!(model(&ui.app.state), "builtin://cube");
    assert!(!ui.app.state.can_undo());
    click(&mut ui, "Refresh");
    click(&mut ui, "Apply Model");
    assert_eq!(model(&ui.app.state), format!("guid://{new}"));
}
