//! 用非模态选择器跨帧测试。即使点了刷新，也不能把原来的写入意图放到新对象或新挂载上。
use super::{click, egui, group, id, static_project, text, visible_text, EditorState, HierarchyUi};
use crate::{resource_ops::Binding, scratch::Scratch};
use std::{fs, path::Path};
use xgc_reflect::{Component, Value};
use xgc_world::{Material, Script};

const BLUE: &str = "guid://17e23593a51c476c2f1047b0ca0c4389";
const BEEP: &str = "guid://9b1f53440712e1c691708b1f952e9208";
const SPIN: &str = "guid://3f3d4e9022e87bbfb39cb545d47fafa5";

fn fixture(q: &str) -> (Scratch, HierarchyUi<'static>) {
    let tmp = static_project();
    let src = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let mut data = xgc_store::load_world(&src.join("scenes/showcase.json")).unwrap();
    let spinner = data
        .entities
        .iter()
        .find(|e| e.id == id(16))
        .unwrap()
        .clone();
    data.entities.retain(|e| matches!(e.id.raw(), 12..=15));
    for e in &mut data.entities[..2] {
        for mut c in spinner.components.clone() {
            if c.component == Script::ID {
                let mut paths = vec![Value::String("Scripts/a.lua".into())];
                if e.id == id(13) {
                    paths.push(Value::String("Scripts/b.lua".into()));
                }
                c.fields[0].1 = Value::List(paths);
            } else if c.component == xgc_world::AudioSource::ID {
                c.fields[0].1 = Value::String(String::new());
            } else {
                continue;
            }
            e.components.push(c);
        }
    }
    xgc_store::save_world(&tmp.0.join("showcase.json"), &data).unwrap();
    for path in [
        "Resources/Materials/BlueGloss.mat",
        "Resources/Materials/Concrete.mat",
        "Resources/Audio/Beep.wav",
        "Scripts/Spinner.lua",
    ] {
        for suffix in ["", ".meta"] {
            let file = format!("{path}{suffix}");
            let dest = tmp.0.join(&file);
            fs::create_dir_all(dest.parent().unwrap()).unwrap();
            fs::copy(src.join(file), dest).unwrap();
        }
    }
    for path in ["a.lua", "b.lua", "c.lua"] {
        fs::write(tmp.0.join("Scripts").join(path), "return {}").unwrap();
    }
    let mut ui = HierarchyUi::with_state(EditorState::open(&tmp.0).unwrap(), 1280);
    group(&mut ui, 12, 13);
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text(q.into())]);
    (tmp, ui)
}

fn check(state: &EditorState, slot: Binding, expected: &str) {
    for n in [12, 13] {
        assert_eq!(slot.current(state, id(n)), Some(expected));
    }
}
fn materials(state: &EditorState) -> [Material; 3] {
    let w = state.world();
    [12, 13, 14].map(|n| w.get::<Material>(w.key(id(n)).unwrap()).unwrap().clone())
}
fn mounts(state: &EditorState, n: u64) -> &[String] {
    let w = state.world();
    &w.get::<Script>(w.key(id(n)).unwrap()).unwrap().paths
}

#[test]
fn inspector_mixed_resource_reselect_refresh_clear_undo_and_reopen() {
    let (tmp, mut ui) = fixture("asset");
    let original = ui.app.state.world().world_data();
    let mut expected = materials(&ui.app.state);
    for label in ["Material", "Select Material", "BlueGloss.mat"] {
        click(&mut ui, label);
    }
    ui.app.state.select_many(vec![id(12), id(14)]);
    for label in ["Refresh", "Clear Reference", "Apply Material"] {
        click(&mut ui, label);
    }
    text(
        &ui.frame(vec![]),
        "Select the original 2 objects in Inspector.",
    );
    assert!(ui.app.state.world().world_data() == original && !ui.app.state.can_undo());
    click(&mut ui, "Reselect");
    assert_eq!(ui.app.state.group(), [id(12), id(13)]);
    assert!(!ui.app.state.can_undo());
    ui.app.state.select_many(vec![id(13), id(12)]);
    let file = tmp.0.join("Resources/Materials/BlueGloss.mat");
    let bytes = fs::read(&file).unwrap();
    fs::write(&file, "(metallic: 0.9, roughness: 0.8)").unwrap();
    click(&mut ui, "Apply Material");
    assert!(!ui.app.state.can_undo());
    text(
        &ui.frame(vec![]),
        "Material changed. Refresh and select it again.",
    );
    fs::write(&file, &bytes).unwrap();
    click(&mut ui, "Refresh");
    click(&mut ui, "Apply Material");
    for m in &mut expected[..2] {
        m.asset = BLUE.into();
    }
    assert_eq!(materials(&ui.app.state), expected);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == original && !ui.app.state.can_undo());
    click(&mut ui, "Redo");
    click(&mut ui, "Save");
    assert_eq!(materials(&EditorState::open(&tmp.0).unwrap()), expected);
    // 换序后搜索和展开状态按新的基准对象重新开始。
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("asset".into())]);
    for label in ["Material", "Select Material", "Apply Material"] {
        click(&mut ui, label);
    }
    assert!(!ui.app.state.is_dirty());
    click(&mut ui, "Select Material");
    click(&mut ui, "Clear Reference");
    check(&ui.app.state, Binding::Material, "");
    click(&mut ui, "Undo");
    assert!(!ui.app.state.is_dirty());
    assert_eq!(materials(&ui.app.state), expected);
    assert_eq!(fs::read(file).unwrap(), bytes);
}

#[test]
fn inspector_mixed_resource_drag_does_not_write_before_review_or_after_identity_change() {
    use super::super::materials::drag;
    let (tmp, mut ui) = fixture("asset");
    let original = ui.app.state.world().world_data();
    click(&mut ui, "Material");
    drag(&mut ui, "Beep.wav", "Select Material");
    assert!(ui.app.status.as_deref().is_some_and(|s| s.contains(".mat")));
    drag(&mut ui, "BlueGloss.mat", "Select Material");
    text(&ui.frame(vec![]), "Resources/Materials/BlueGloss.mat");
    click(&mut ui, "2 objects");
    let out = ui.frame(vec![]);
    text(&out, "#12  Ground");
    text(&out, "#13  Platform");
    click(&mut ui, "2 objects");
    assert!(!ui.app.state.can_undo());
    let meta = tmp.0.join("Resources/Materials/BlueGloss.mat.meta");
    let saved = fs::read(&meta).unwrap();
    fs::copy(tmp.0.join("Resources/Materials/Concrete.mat.meta"), &meta).unwrap();
    click(&mut ui, "Apply Material");
    assert!(ui.app.state.world().world_data() == original && !ui.app.state.can_undo());
    fs::write(meta, saved).unwrap();
    click(&mut ui, "Refresh");
    click(&mut ui, "Apply Material");
    check(&ui.app.state, Binding::Material, BLUE);
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == original && !ui.app.state.can_undo());
}

#[test]
fn inspector_mixed_resource_incomplete_group_never_commits_part_of_an_edit() {
    let (_tmp, mut ui) = fixture("paths");
    let state = &mut ui.app.state;
    let original = state.world().world_data();
    for (slot, targets) in [
        (Binding::Script(Some(1)), [id(13), id(12)]),
        (Binding::Material, [id(12), id(12)]),
        (Binding::Material, [id(12), id(999)]),
    ] {
        assert!(state.bind_resources(slot, &targets, None).is_err());
        assert!(state.world().world_data() == original && !state.can_undo());
    }
}

#[test]
fn inspector_mixed_resource_scripts_never_copy_or_retarget_a_list() {
    let (tmp, mut ui) = fixture("paths");
    click(&mut ui, "Scripts");
    assert!(visible_text(&ui.frame(vec![]), "Script 2").is_none());
    for label in ["Script 1", "Scripts/Spinner.lua"] {
        click(&mut ui, label);
    }
    let paths = ["Scripts/a.lua", "Scripts/c.lua"].map(|s| Value::String(s.into()));
    ui.app
        .state
        .edit_field(id(13), Script::ID.0, "paths", Value::List(paths.into()))
        .unwrap();
    for label in ["Refresh", "Apply Script", "Remove Script"] {
        click(&mut ui, label);
    }
    text(
        &ui.frame(vec![]),
        "Target #13 changed. Reopen the field in Inspector.",
    );
    assert!(visible_text(&ui.frame(vec![]), "Reselect").is_none());
    check(&ui.app.state, Binding::Script(Some(0)), "Scripts/a.lua");
    click(&mut ui, "Cancel");
    click(&mut ui, "Undo");
    assert!(!ui.app.state.can_undo());
    for label in [
        "Script 1",
        "Scripts/Spinner.lua",
        "Apply Script",
        "Add Script",
        "Scripts/c.lua",
        "Apply Script",
    ] {
        click(&mut ui, label);
    }
    assert_eq!(mounts(&ui.app.state, 12), [SPIN, "Scripts/c.lua"]);
    assert_eq!(
        mounts(&ui.app.state, 13),
        [SPIN, "Scripts/b.lua", "Scripts/c.lua"]
    );
    click(&mut ui, "Script 1");
    click(&mut ui, "Remove Script");
    assert_eq!(mounts(&ui.app.state, 12), ["Scripts/c.lua"]);
    assert_eq!(
        mounts(&ui.app.state, 13),
        ["Scripts/b.lua", "Scripts/c.lua"]
    );
    click(&mut ui, "Undo");
    click(&mut ui, "Save");
    let state = EditorState::open(&tmp.0).unwrap();
    assert_eq!(mounts(&state, 13), [SPIN, "Scripts/b.lua", "Scripts/c.lua"]);
    assert_eq!(mounts(&state, 12), [SPIN, "Scripts/c.lua"]);
}

#[test]
fn inspector_mixed_resource_model_and_audio_require_confirmation() {
    for (q, label, select, file, apply, slot, result) in [
        (
            "model",
            "Model",
            "Select Model",
            "Built-in sphere",
            "Apply Model",
            Binding::Model,
            "builtin://sphere",
        ),
        (
            "clip",
            "Audio clip",
            "Select Audio",
            "Resources/Audio/Beep.wav",
            "Apply Audio",
            Binding::Audio,
            BEEP,
        ),
    ] {
        let (_tmp, mut ui) = fixture(q);
        let before = ui.app.state.world().world_data();
        click(&mut ui, label);
        for action in ["Cancel", apply] {
            click(&mut ui, select);
            click(&mut ui, file);
            assert!(!ui.app.state.can_undo());
            click(&mut ui, action);
        }
        check(&ui.app.state, slot, result);
        click(&mut ui, "Undo");
        assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    }
}

#[test]
#[ignore = "实际 GPU 与只读 XGame，需要 XGC_SAVE_PROJECT、XGC_WINDOWS_OUTPUT"]
fn inspector_mixed_resource_three_widths() {
    use super::super::{
        gpu::{frames_at, pointer, press},
        EditorApp,
    };
    use std::{path::PathBuf, time::Instant};
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("group-{name}-{w}.png"));
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let original = app.state.world().world_data();
        let mut frame = frames_at(w, h, Instant::now);
        frame(&mut app, vec![], None);
        press(w, &mut frame, &mut app, "Ground", None);
        let pos = text(&frame(&mut app, vec![], None).0, "#13");
        frame(&mut app, vec![egui::Event::PointerMoved(pos)], None);
        for down in [true, false] {
            let mut e = pointer(pos, down);
            if let egui::Event::PointerButton { modifiers, .. } = &mut e {
                *modifiers = egui::Modifiers {
                    ctrl: true,
                    command: true,
                    ..Default::default()
                };
            }
            frame(&mut app, vec![e], None);
        }
        assert_eq!(app.state.group(), [id(12), id(13)]);
        press(w, &mut frame, &mut app, "Search common properties", None);
        frame(&mut app, vec![egui::Event::Text("asset".into())], None);
        press(w, &mut frame, &mut app, "Mixed", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Select Material",
            Some(&shot("field")),
        );
        press(w, &mut frame, &mut app, "BlueGloss.mat", None);
        press(w, &mut frame, &mut app, "Dock Left", None);
        press(w, &mut frame, &mut app, "2 objects", None);
        let mut screen = frame(&mut app, vec![], None).0;
        text(&screen, "#12  Ground");
        press(w, &mut frame, &mut app, "2 objects", Some(&shot("targets")));
        screen = frame(&mut app, vec![], Some(&shot("left"))).0;
        for name in ["Clear Reference", "Apply Material", "Find Broken"] {
            for item in &screen.shapes {
                if let egui::Shape::Text(t) = &item.shape {
                    if t.galley.text() == name {
                        assert!(
                            item.clip_rect
                                .contains_rect(t.galley.rect.translate(t.pos.to_vec2())),
                            "{w} {name} {:?} {:?}",
                            item.clip_rect,
                            t.galley.rect.translate(t.pos.to_vec2())
                        );
                    }
                }
            }
            text(&screen, name);
        }
        press(w, &mut frame, &mut app, "Dock Bottom", None);
        press(w, &mut frame, &mut app, "Platform", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Clear Reference",
            Some(&shot("blocked")),
        );
        press(w, &mut frame, &mut app, "Apply Material", None);
        assert!(!app.state.can_undo());
        press(w, &mut frame, &mut app, "Reselect", None);
        assert_eq!(app.state.group(), [id(12), id(13)]);
        assert!(!app.state.can_undo());
        press(w, &mut frame, &mut app, "Refresh", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Apply Material",
            Some(&shot("preview")),
        );
        check(&app.state, Binding::Material, BLUE);
        press(w, &mut frame, &mut app, "Undo", Some(&shot("result")));
        assert!(app.state.world().world_data() == original && !app.state.is_dirty());
        frame(&mut app, vec![], Some(&shot("undo")));
    }
}
