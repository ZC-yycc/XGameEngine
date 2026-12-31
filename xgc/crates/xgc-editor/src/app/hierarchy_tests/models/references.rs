//! 真实的来源标记、变体和场景覆盖不能仅凭命中同一路径推断。
use super::super::gpu::{frames_at, press};
use super::*;
use crate::resource_ops::Binding;
use std::{
    path::{Path, PathBuf},
    time::Instant,
};
use xgc_reflect::{Component, Value};
use xgc_store::{NestedPrefab, PrefabDefinition, PrefabOp};

fn references(ui: &mut HierarchyUi<'_>, file: &str) {
    ui.app
        .open_resources(Binding::Model, None, Some(file.into()));
    ui.frame(vec![]);
}

#[test]
fn reference_group_variant_base_mount_and_override_are_distinct() {
    let tmp = model_project();
    let base = "Resources/base.prefab.json";
    let layer = "Resources/layer.prefab.json";
    let mut data = xgc_store::load_world(&tmp.0.join("showcase.json")).unwrap();
    set_reference(&mut data, BOX);
    xgc_store::save_prefab(&tmp.0.join(base), &PrefabDefinition::Flat { world: data }).unwrap();
    for (path, guid) in [(base, "a".repeat(32)), (layer, "b".repeat(32))] {
        fs::write(
            tmp.0.join(format!("{path}.meta")),
            format!("(guid: \"{guid}\", kind: Prefab)"),
        )
        .unwrap();
    }
    let guid = format!("guid://{}", "a".repeat(32));
    let variant = PrefabDefinition::Variant {
        base: guid.clone(),
        structure: vec![PrefabOp::Mount {
            nested: NestedPrefab {
                guid,
                parent: SPINNER,
                members: vec![(SPINNER, EntityId::from_raw(55))],
            },
        }],
        overrides: vec![xgc_world::PrefabFieldOverride {
            component: MeshRenderer::ID,
            source_id: SPINNER,
            field_path: "model".into(),
            value: Value::String(FOX.into()),
        }],
    };
    xgc_store::save_prefab(&tmp.0.join(layer), &variant).unwrap();
    let mut ui = workspace(&tmp);
    let root = ui
        .app
        .state
        .instantiate_prefab_file(Path::new(layer), None)
        .unwrap();
    let before = ui.app.state.world().world_data();
    references(&mut ui, "Resources/Box.glb");
    let out = ui.frame(vec![]);
    text(&out, "Scenes 1");
    text(&out, "Prefabs 2");
    text(&out, "Inherited");
    text(&out, "Direct");
    click(&mut ui, "Inherited");
    let out = ui.frame(vec![]);
    text(&out, "Instance    Resources/layer.prefab.json    #55");
    text(&out, "Mount    Resources/base.prefab.json    #16");
    click(&mut ui, "Back to list");
    click(&mut ui, "Fox.gltf");
    click(&mut ui, "Prefabs 1");
    let out = ui.frame(vec![]);
    assert!(visible_text(&out, "Inherited").is_none());
    click(&mut ui, "Override");
    let out = ui.frame(vec![]);
    text(&out, "Base    Resources/base.prefab.json    #16");
    text(&out, BOX);
    assert_eq!(before, ui.app.state.world().world_data());
    assert_eq!(ui.app.state.selected(), Some(root));
    fs::remove_file(tmp.0.join(base)).unwrap();
    click(&mut ui, "Refresh");
    click(&mut ui, "Scenes 1");
    text(&ui.frame(vec![]), "Unknown");
    assert_eq!(before, ui.app.state.world().world_data());
}

#[test]
#[ignore = "需要 GPU、XGC_SAVE_PROJECT 和 XGC_WINDOWS_OUTPUT，只读检查 XGame"]
fn reference_group_three_widths() {
    let project = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let state = EditorState::load(&project, false).unwrap();
        let before = state.world().world_data();
        let mut app = EditorApp::new(state, Default::default());
        let mut frame = frames_at(width, height, Instant::now);
        let shot = |tag: &str| out.join(format!("groups-{tag}-{width}.png"));
        app.open_resources(Binding::Model, None, Some("Resources/Box.glb".into()));
        press(width, &mut frame, &mut app, "Search Model paths", None);
        frame(&mut app, vec![egui::Event::Text("box".into())], None);
        let view = frame(&mut app, vec![], Some(&shot("box"))).0;
        text(&view, "References 6");
        text(&view, "Scenes 3");
        text(&view, "Prefabs 3");
        press(width, &mut frame, &mut app, "Inherited", None);
        let view = frame(&mut app, vec![], Some(&shot("chain"))).0;
        text(&view, "Instance    Prefabs/Pillar.prefab.json    #36");
        press(width, &mut frame, &mut app, "Back to list", None);
        press(width, &mut frame, &mut app, "Scenes 3", None);
        press(
            width,
            &mut frame,
            &mut app,
            "scenes/showcase.json    #23 Middle",
            Some(&shot("scenes")),
        );
        assert_eq!(app.state.selected(), Some(EntityId::from_raw(23)));
        press(
            width,
            &mut frame,
            &mut app,
            "Back to references",
            Some(&shot("inspector")),
        );
        let view = frame(&mut app, vec![], Some(&shot("return"))).0;
        text(&view, "box");
        text(&view, "Read-only");
        assert!(visible_text(&view, "Direct").is_none());
        press(width, &mut frame, &mut app, "Prefabs 3", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Dock Right",
            Some(&shot("prefabs")),
        );
        press(width, &mut frame, &mut app, "Maximize", Some(&shot("side")));
        press(width, &mut frame, &mut app, "Restore", Some(&shot("max")));
        app.open_resources(
            Binding::Audio,
            None,
            Some("Resources/Audio/Beep.wav".into()),
        );
        press(width, &mut frame, &mut app, "Dock Bottom", None);
        press(
            width,
            &mut frame,
            &mut app,
            "Find Broken",
            Some(&shot("audio")),
        );
        app.open_resources(
            Binding::Script(None),
            None,
            Some("Scripts/Jumper.lua".into()),
        );
        press(
            width,
            &mut frame,
            &mut app,
            "Find Broken",
            Some(&shot("script")),
        );
        assert_eq!(before, app.state.world().world_data());
        assert!(!app.state.can_undo() && !app.state.is_dirty());
    }
}
