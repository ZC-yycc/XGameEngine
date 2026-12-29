//! 从项目文件到资产点选的回归；确认浏览不会生成元数据或修改场景。

use std::path::Path;
use std::time::SystemTime;

use eframe::egui::{self, epaint::Shape};
use xgc_store::{save_prefab, save_project, PrefabDefinition, ProjectContent, ProjectManifest};
use xgc_world::{Name, Parent, PrefabInstance, Transform, World};

use super::super::EditorApp;
use crate::{assets_ops::MAX_ASSETS, AssetKind, EditorState};

mod views;

struct Project {
    scratch: crate::scratch::Scratch,
}

impl Project {
    fn new() -> Self {
        Self::at(SystemTime::now())
    }

    fn at(now: SystemTime) -> Self {
        let scratch = crate::scratch::Scratch::at(now);
        let root = &scratch.0;
        std::fs::create_dir_all(root.join("Assets/nested")).unwrap();
        xgc_store::save_world(
            &root.join("main.json"),
            &xgc_world::World::new().world_data(),
        )
        .unwrap();
        save_project(
            &root.join("project.xgc"),
            &ProjectManifest {
                format_version: xgc_store::PROJECT_FORMAT_VERSION,
                game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
                native_plugins: Vec::new(),
                next_entity_id: 1,
                name: "assets".into(),
                scene_catalog: xgc_store::SceneCatalog::from_world_paths(
                    "main.json",
                    ["main.json"],
                ),
                content: ProjectContent {
                    models: "./Assets//".into(),
                    textures: "Assets/nested".into(),
                    audio: "Assets".into(),
                    shaders: None,
                    prefabs: "Assets".into(),
                    scripts: "Assets".into(),
                },
                search_paths: Vec::new(),
                input: None,
                render: Default::default(),
                quality: Default::default(),
                layers: Default::default(),
            },
        )
        .unwrap();
        Self { scratch }
    }

    fn root(&self) -> &Path {
        &self.scratch.0
    }

    fn write(&self, path: &str) {
        std::fs::write(self.root().join(path), b"fixture").unwrap();
    }

    fn app(&self) -> EditorApp<'static> {
        EditorApp::new(EditorState::open(self.root()).unwrap(), Default::default())
    }
}

#[test]
fn inspection_does_not_create_a_project_lock() {
    let project = Project::new();
    let lock = project.root().join(".xgc-project.lock");
    std::fs::remove_file(&lock).unwrap();
    for path in [project.root().to_owned(), project.root().join("main.json")] {
        crate::headless_check(Some(path)).unwrap();
        assert!(!lock.exists(), "只读检查不应取得作者锁");
    }
}

#[test]
fn viewport_resolves_guid_models_from_the_open_project() {
    let project = Project::new();
    let resources = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame/Resources");
    std::fs::copy(
        resources.join("box.glb"),
        project.root().join("Assets/box.glb"),
    )
    .unwrap();
    std::fs::copy(
        resources.join("box.glb.meta"),
        project.root().join("Assets/box.glb.meta"),
    )
    .unwrap();

    let mut meshes = project.app().viewport_meshes();
    assert!(meshes
        .get("guid://43b41a2008432f77ca7fbca93854f890")
        .unwrap()
        .is_some());
    assert_eq!(meshes.root(), project.root());
}

fn render(app: &mut EditorApp, ctx: &egui::Context, events: Vec<egui::Event>) -> egui::FullOutput {
    ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                egui::vec2(1280.0, 720.0),
            )),
            events,
            ..Default::default()
        },
        |ctx| {
            app.workspace(ctx, |_, _| {});
        },
    )
}

fn text_position(output: &egui::FullOutput, text: &str) -> egui::Pos2 {
    output
        .shapes
        .iter()
        .find_map(|shape| match &shape.shape {
            Shape::Text(shape) if shape.galley.text().starts_with(text) => {
                Some(shape.pos + shape.galley.size() * 0.5)
            }
            _ => None,
        })
        .unwrap_or_else(|| panic!("缺少可点击文本：{text}"))
}

fn click(app: &mut EditorApp, ctx: &egui::Context, pos: egui::Pos2) {
    for pressed in [true, false] {
        render(
            app,
            ctx,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
}

#[test]
fn english_browser_header_keeps_the_search_hint_and_actions_inside_their_clips() {
    let project = Project::new();
    let mut app = project.app();
    app.content_open = Some(true);
    let ctx = egui::Context::default();
    super::super::install_fonts(&ctx);
    for width in [1280., 1440., 1920.] {
        let output = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(width, 720.),
                )),
                ..Default::default()
            },
            |ctx| app.workspace(ctx, |_, _| {}),
        );
        for name in [
            "Search assets",
            "Refresh",
            "References",
            "Materials",
            "Models",
            "Scripts",
            "Audio",
        ] {
            let item = output
                .shapes
                .iter()
                .find(|item| matches!(&item.shape,Shape::Text(t) if t.galley.text()==name))
                .unwrap_or_else(|| panic!("{width} 缺少 {name}"));
            let r = item.shape.visual_bounding_rect();
            assert!(
                item.clip_rect.expand(1.).contains_rect(r),
                "{width} {name} {r:?} {:?}",
                item.clip_rect
            );
        }
    }
}

#[test]
fn content_search_combines_path_and_kind_without_writing_the_project() {
    let project = Project::new();
    for name in ["Assets/wood.mat", "Assets/wood.png", "Assets/gold.mat"] {
        project.write(name);
    }
    let mut app = project.app();
    let ctx = egui::Context::default();
    app.content_open = Some(true);
    app.browser.kinds.insert(AssetKind::Material);
    let output = render(&mut app, &ctx, Vec::new());
    click(&mut app, &ctx, text_position(&output, "Search assets"));
    render(&mut app, &ctx, vec![egui::Event::Text("WOOD".into())]);
    let output = render(&mut app, &ctx, vec![]);
    text_position(&output, "wood.mat");
    for name in ["wood.png", "gold.mat"] {
        assert!(!output
            .shapes
            .iter()
            .any(|item| matches!(&item.shape,Shape::Text(t) if t.galley.text()==name)));
    }
    assert!(!project.root().join("Assets/wood.mat.meta").exists());
    assert!(app.state.world().is_empty() && !app.state.is_dirty());
}

#[test]
fn assets_scan_is_bounded_deterministic_and_read_only() {
    let project = Project::new();
    project.write("Assets/.hidden.lua");
    project.write("Assets/model.GLB.META");
    std::fs::create_dir(project.root().join("Assets/.cache")).unwrap();
    project.write("Assets/.cache/hidden.glb");
    // 倒序创建让文件系统枚举顺序不能冒充排序；最后两条必须被截断。
    for index in (0..MAX_ASSETS + 2).rev() {
        project.write(&format!("Assets/model-{index:04}.GLB"));
    }
    let sample = project.root().join("Assets/model-0000.GLB");
    let modified = sample.metadata().unwrap().modified().unwrap();
    let app = project.app();
    let assets = app.state.assets();
    assert_eq!(assets.len(), MAX_ASSETS);
    assert_eq!(assets[0].path, "Assets/model-0000.GLB");
    assert_eq!(assets[MAX_ASSETS - 1].path, "Assets/model-1999.GLB");
    assert!(assets.iter().all(|asset| asset.kind == AssetKind::Model));
    assert_eq!(assets, app.state.assets());
    assert_eq!(sample.metadata().unwrap().modified().unwrap(), modified);
    assert!(!sample.with_extension("GLB.meta").exists());
    assert_eq!(std::fs::read(sample).unwrap(), b"fixture");
}

#[cfg(unix)]
#[test]
fn asset_names_cannot_normalize_into_a_different_file() {
    let project = Project::new();
    project.write("Assets/nested\\fake.prefab.json");
    project.write("Assets/nested/fake.prefab.json");
    project.write("Assets/NUL.lua");
    let assets = project.app().state.assets();
    assert_eq!(assets.len(), 1);
    assert_eq!(assets[0].path, "Assets/nested/fake.prefab.json");
}

#[cfg(windows)]
#[test]
fn assets_skip_windows_hidden_files_directories_and_content_roots() {
    let project = Project::new();
    project.write("Assets/visible.lua");
    project.write("Assets/hidden.lua");
    project.write("Assets/nested/model.glb");
    let hide = |path: &Path| {
        assert!(std::process::Command::new("attrib")
            .arg("+H")
            .arg(path)
            .status()
            .unwrap()
            .success());
    };
    hide(&project.root().join("Assets/hidden.lua"));
    hide(&project.root().join("Assets/nested"));
    let app = project.app();
    let assets = app.state.assets();
    assert_eq!(assets.len(), 1, "Windows 隐藏属性也必须排除");
    assert_eq!(assets[0].path, "Assets/visible.lua");
    hide(&project.root().join("Assets"));
    assert!(app.state.assets().is_empty(), "内容根不能绕过隐藏检查");
}

#[test]
fn assets_expand_cache_refresh_and_prefab_selection_do_not_edit_the_scene() {
    let project = Project::new();
    let prefab = "Assets/Pillar.prefab.json";
    let mut asset = World::new();
    asset.spawn((Transform::default(),));
    save_prefab(
        &project.root().join(prefab),
        &PrefabDefinition::Flat {
            world: asset.world_data(),
        },
    )
    .unwrap();
    let mut probe = project.app();
    let root = probe
        .state
        .instantiate_prefab_file(Path::new("./Assets//Pillar.prefab.json"), None)
        .unwrap();
    let world = probe.state.world();
    let instance = world
        .get::<PrefabInstance>(world.key(root).unwrap())
        .unwrap();
    assert_eq!(instance.source, prefab);
    assert_eq!(probe.state.revert_selected_prefab().unwrap(), 1);
    let mut app = project.app();
    let ctx = egui::Context::default();
    ctx.style_mut(|style| style.animation_time = 0.0);

    render(&mut app, &ctx, Vec::new());
    let output = render(&mut app, &ctx, Vec::new());
    assert!(app.assets.is_none(), "折叠的资产面板不能扫盘");
    click(&mut app, &ctx, text_position(&output, "Content Browser"));
    let output = render(&mut app, &ctx, Vec::new());
    assert_eq!(app.assets.as_ref().unwrap().len(), 1);
    click(&mut app, &ctx, text_position(&output, "Pillar.prefab.json"));
    assert_eq!(app.selected_asset.as_deref(), Some(prefab));
    assert_eq!(app.precise.path, prefab);
    let selected = render(&mut app, &ctx, Vec::new());
    let place = text_position(&selected, "Place");
    assert!(place.y > 540., "放置入口必须在资源旁");
    assert!(!app.precise_open(), "点选卡片不应改变视口矩形");
    assert_eq!(app.state.world().len(), 0, "选择预制体不能自动实例化");
    assert!(!app.state.is_dirty());

    std::fs::remove_file(project.root().join(prefab)).unwrap();
    project.write("Assets/move.lua");
    let output = render(&mut app, &ctx, Vec::new());
    assert_eq!(app.assets.as_ref().unwrap()[0].path, prefab, "重绘使用缓存");
    click(&mut app, &ctx, text_position(&output, "Refresh"));
    assert_eq!(app.assets.as_ref().unwrap()[0].path, "Assets/move.lua");
    assert_eq!(app.selected_asset, None);
    assert!(!app.state.is_dirty());
}

#[test]
fn prefab_revert_resolves_guid_and_targets_only_the_selected_instance() {
    let project = Project::new();
    let path = "Assets/Pillar.prefab.json";
    let moved = "Assets/nested/Renamed.prefab.json";
    let guid = "0123456789abcdef0123456789abcdef";
    let mut asset = World::new();
    let asset_root = asset.spawn((
        Name {
            value: "Pillar".into(),
        },
        Transform::default(),
    ));
    let asset_child = asset.spawn((
        Name {
            value: "Child".into(),
        },
        Parent {
            entity: asset.entity(asset_root).unwrap(),
        },
    ));
    let mut app = project.app();
    save_prefab(
        &project.root().join(path),
        &PrefabDefinition::Flat {
            world: asset.world_data(),
        },
    )
    .unwrap();
    let source = |state: &EditorState, id| {
        let world = state.world();
        world
            .get::<PrefabInstance>(world.key(id).unwrap())
            .unwrap()
            .source
            .clone()
    };
    std::fs::write(
        project.root().join(format!("{path}.meta")),
        format!("(guid: \"{guid}\")"),
    )
    .unwrap();
    let first = app
        .state
        .instantiate_prefab_file(Path::new(path), None)
        .unwrap();
    let second = app
        .state
        .instantiate_prefab_file(&project.root().join(path), None)
        .unwrap();
    assert_eq!(source(&app.state, first), format!("guid://{guid}"));
    assert_eq!(source(&app.state, first), source(&app.state, second));
    let child = |state: &EditorState, root| {
        let world = state.world();
        let mut child = None;
        world.for_each::<Parent>(|key, parent| {
            if parent.entity == root {
                child = world.entity(key);
            }
        });
        child.unwrap()
    };
    let first_child = child(&app.state, first);
    let second_child = child(&app.state, second);
    app.state
        .set_entity_position(second, [7.0, 8.0, 9.0])
        .unwrap();
    app.state.save().unwrap();
    app = project.app();
    std::fs::rename(project.root().join(path), project.root().join(moved)).unwrap();
    std::fs::rename(
        project.root().join(format!("{path}.meta")),
        project.root().join(format!("{moved}.meta")),
    )
    .unwrap();
    asset.get_mut::<Name>(asset_child).unwrap().value = "Renamed Child".into();
    save_prefab(
        &project.root().join(moved),
        &PrefabDefinition::Flat {
            world: asset.world_data(),
        },
    )
    .unwrap();

    app.state.select(Some(second_child));
    assert!(app.precise.path.is_empty());
    let ctx = egui::Context::default();
    let render_toolbar = |app: &mut EditorApp, events| {
        ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(1280.0, 720.0),
                )),
                events,
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.toolbar(ui));
            },
        )
    };
    let output = render_toolbar(&mut app, Vec::new());
    let pos = text_position(&output, "Revert");
    for pressed in [true, false] {
        render_toolbar(
            &mut app,
            vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ],
        );
    }
    assert_eq!(app.status.as_deref(), Some("Reverted 2 entities"));
    assert_eq!(app.state.selected(), Some(second_child));
    let name = |state: &EditorState, child| {
        let world = state.world();
        world
            .get::<Name>(world.key(child).unwrap())
            .unwrap()
            .value
            .clone()
    };
    assert_eq!(name(&app.state, second_child), "Renamed Child");
    assert_eq!(name(&app.state, first_child), "Child");
    assert_eq!(app.state.entity_position(second), Some([7.0, 8.0, 9.0]));
    assert!(app.state.is_dirty());
    assert!(app.state.undo().unwrap());
    assert_eq!(name(&app.state, second_child), "Child");
    assert!(app.state.redo().unwrap());
    assert_eq!(name(&app.state, second_child), "Renamed Child");
}

#[test]
fn projects_opened_on_one_clock_tick_do_not_mix_assets() {
    let now = SystemTime::now();
    let first = Project::at(now);
    first.write("Assets/private.lua");
    let second = Project::at(now);
    assert!(
        !second.root().join("Assets/private.lua").exists(),
        "两个并发资产面板看见了同一份脚本"
    );
    drop(second);
    assert!(first.root().join("Assets/private.lua").is_file());
}
