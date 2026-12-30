use std::path::Path;

use eframe::{egui, egui_wgpu, wgpu};
use egui::epaint::Shape;
use xgc_base::EntityId;
use xgc_host::native::NativePluginTrust;
use xgc_render::GpuContext;
use xgc_world::{Name, Parent, World};

use super::{EditorApp, EditorState};

mod apply;
mod audio;
mod camera;
mod changes;
mod components;
mod console;
mod creation;
mod cutscene;
mod edges;
mod focus;
mod game;
mod game_display;
mod gpu;
mod grouping;
mod handles;
mod hud;
mod hud_buttons;
mod inspector_target;
mod instances;
mod lighting;
mod loading;
mod locate;
mod marquee;
mod material_plan;
mod materials;
mod mixed;
mod models;
mod naming;
#[cfg(windows)]
mod native_host;
#[cfg(windows)]
mod native_play;
mod navigation;
mod parenting;
mod particles;
mod personal;
mod physics;
mod placement;
mod play_controls;
mod play_diagnostics;
mod presentation;
mod preview_boundary;
mod profile_gpu;
mod project_copy;
mod projects;
mod properties;
#[cfg(windows)]
mod registry;
mod removal;
mod replay_report;
mod runtime_fields;
mod scripts;
mod search;
mod shading;
mod source_jump;
mod stats;
mod unsaved;
mod visibility;

/// 临时目录可能经过短路径或使用另一种大小写。先取得磁盘上的实际位置，
/// 再核对供人阅读的完整路径确实能独立打开同一目录。
fn expected_project_path(root: &Path) -> std::path::PathBuf {
    let real = root.canonicalize().unwrap();
    let shown = super::project::display_path(&real);
    assert!(!shown.starts_with(r"\\?\"));
    let path = std::path::PathBuf::from(shown);
    assert!(path.is_absolute());
    assert_eq!(path.canonicalize().unwrap(), real);
    path
}

struct HierarchyUi<'a> {
    app: EditorApp<'a>,
    ctx: egui::Context,
    width: u32,
}

impl HierarchyUi<'static> {
    fn new(world: World, width: u32) -> Self {
        Self::with_state(EditorState::new(world), width)
    }

    fn with_state(state: EditorState, width: u32) -> Self {
        Self::with_trust(state, width, NativePluginTrust::default())
    }
}

impl<'a> HierarchyUi<'a> {
    fn with_trust(state: EditorState, width: u32, trust: NativePluginTrust<'a>) -> Self {
        let ctx = egui::Context::default();
        super::install_fonts(&ctx);
        ctx.style_mut(|style| style.animation_time = 0.0);
        Self {
            app: EditorApp::new(state, trust),
            ctx,
            width,
        }
    }

    fn frame(&mut self, events: Vec<egui::Event>) -> egui::FullOutput {
        self.input(egui::RawInput {
            events,
            ..Default::default()
        })
    }

    fn input(&mut self, mut input: egui::RawInput) -> egui::FullOutput {
        eframe::App::raw_input_hook(&mut self.app, &self.ctx, &mut input);
        self.ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(self.width as f32, 720.0),
                )),
                ..input
            },
            |ctx| {
                self.app.workspace(ctx, |_, _| {});
            },
        )
    }

    fn button(&mut self, pos: egui::Pos2, pressed: bool) -> egui::FullOutput {
        self.frame(vec![
            egui::Event::PointerMoved(pos),
            egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed,
                modifiers: egui::Modifiers::NONE,
            },
        ])
    }

    fn click(&mut self, pos: egui::Pos2) -> egui::FullOutput {
        self.button(pos, true);
        let output = self.button(pos, false);
        // 单击文件要等系统双击间隔结束。双击和中途换选测试直接使用原始按下与松开。
        if self.app.pending_pick.is_some() {
            let time = self.ctx.input(|i| i.time)
                + self.ctx.options(|o| o.input_options.max_double_click_delay)
                + 0.01;
            self.input(egui::RawInput {
                time: Some(time),
                ..Default::default()
            });
        }
        output
    }

    fn scroll_to(&mut self, target: &str, delta: f32) -> egui::FullOutput {
        for _ in 0..12 {
            let output = self.frame(vec![
                egui::Event::PointerMoved(egui::pos2(100.0, 350.0)),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(0.0, delta),
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            if visible_text(&output, target).is_some() {
                return output;
            }
        }
        panic!("Hierarchy 滚动后未显示：{target}");
    }
}

fn visible_text(output: &egui::FullOutput, text: &str) -> Option<egui::Pos2> {
    output.shapes.iter().find_map(|item| match &item.shape {
        Shape::Text(shape) if shape.galley.text() == text => {
            // 右对齐文字的原点在右端，不能总向右加半个宽度。
            let pos = shape.pos + shape.galley.rect.center().to_vec2();
            item.clip_rect.contains(pos).then_some(pos)
        }
        _ => None,
    })
}

fn text(output: &egui::FullOutput, label: &str) -> egui::Pos2 {
    visible_text(output, label).unwrap_or_else(|| panic!("缺少可见文本：{label}"))
}

fn name(value: &str) -> Name {
    Name {
        value: value.into(),
    }
}

fn seed() -> (World, EntityId, EntityId) {
    let mut world = World::new();
    let root = world.spawn(());
    let root = world.entity(root).unwrap();
    let first = world.spawn((name("first child"), Parent { entity: root }));
    let first = world.entity(first).unwrap();
    world.spawn((name(&"long hierarchy name ".repeat(12)),));
    for index in 3..200 {
        world.spawn((name(&format!("row {index}")),));
    }
    let parent = world.spawn((name("last group"),));
    let last = world.spawn((
        name("last child"),
        Parent {
            entity: world.entity(parent).unwrap(),
        },
    ));
    let last = world.entity(last).unwrap();
    (world, first, last)
}

fn first_label(first: EntityId) -> String {
    format!("#{first}")
}

fn last_label(last: EntityId) -> String {
    format!("#{last}")
}

fn key(key: egui::Key) -> egui::Event {
    egui::Event::Key {
        key,
        physical_key: None,
        pressed: true,
        repeat: false,
        modifiers: egui::Modifiers::NONE,
    }
}

#[test]
fn workspace_hotkeys_respect_text_focus_and_play() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    let id = ui.app.state.entities()[1].id;
    ui.app.state.select(Some(id));
    ui.frame(vec![key(egui::Key::E)]);
    assert_eq!(ui.app.gizmo_mode, super::GizmoMode::Rotate);
    let output = ui.frame(vec![key(egui::Key::R)]);
    assert_eq!(ui.app.gizmo_mode, super::GizmoMode::Scale);
    ui.click(text(&output, "Search objects"));
    ui.frame(vec![key(egui::Key::W), key(egui::Key::Delete)]);
    assert_eq!(ui.app.gizmo_mode, super::GizmoMode::Scale);
    assert_eq!(ui.app.state.selected(), Some(id));
    let output = ui.frame(vec![]);
    ui.click(text(&output, "Play"));
    assert!(ui.app.state.is_playing());
    ui.frame(vec![key(egui::Key::W), key(egui::Key::Delete)]);
    assert_eq!(ui.app.gizmo_mode, super::GizmoMode::Scale);
    assert_eq!(ui.app.state.world().len(), 2);
}

#[test]
fn collapsed_tree_reveals_external_selection_and_maximize_round_trips() {
    let (world, first, _) = seed();
    let mut ui = HierarchyUi::new(world, 1280);
    let output = ui.frame(vec![]);
    let root = text(&output, "#0");
    ui.click(egui::pos2(16., root.y));
    let output = ui.frame(vec![]);
    assert!(visible_text(&output, &first_label(first)).is_none());
    ui.app.state.select(Some(first));
    text(&ui.frame(vec![]), &first_label(first));
    let output = ui.frame(vec![key(egui::Key::F11)]);
    assert!(visible_text(&output, "Inspector").is_none());
    let output = ui.frame(vec![key(egui::Key::Escape)]);
    text(&output, "Inspector");
    assert_eq!(ui.app.state.selected(), Some(first));
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn property_search_and_folding_preserve_the_editable_values() {
    let mut ui = HierarchyUi::with_state(EditorState::demo(), 1280);
    let id = ui.app.state.entities()[1].id;
    ui.app.state.select(Some(id));
    let hash = ui.app.state.world().state_hash();
    let output = ui.frame(vec![]);
    ui.click(text(&output, "render.mesh"));
    let output = ui.frame(vec![]);
    assert!(visible_text(&output, "builtin://quad").is_none());
    ui.click(text(&output, "Search properties"));
    ui.frame(vec![egui::Event::Text("MODEL".into())]);
    let output = ui.frame(vec![]);
    text(&output, "builtin://quad");
    assert!(visible_text(&output, "core.transform").is_none());
    assert_eq!(ui.app.state.world().state_hash(), hash);
    assert!(!ui.app.state.can_undo());
}

#[test]
fn hierarchy_search_can_select_an_offscreen_child_without_editing() {
    let (world, _, last) = seed();
    let mut ui = HierarchyUi::new(world, 1280);
    let hash = ui.app.state.world().state_hash();
    let output = ui.frame(Vec::new());
    ui.click(text(&output, "Search objects"));
    ui.frame(vec![egui::Event::Text("LAST child".into())]);
    let output = ui.frame(vec![]);
    assert!(visible_text(&output, "row 4").is_none());
    ui.click(text(&output, &last_label(last)));
    assert_eq!(ui.app.state.selected(), Some(last));
    assert_eq!(ui.app.state.world().state_hash(), hash);
    assert!(!ui.app.state.is_dirty());
}

#[test]
fn hierarchy_click_keeps_the_target_under_the_pointer_for_double_click() {
    let (world, _, _) = seed();
    let mut ui = HierarchyUi::new(world, 1280);
    let label = "#17";
    let pos = text(&ui.frame(vec![]), label);
    ui.click(pos);
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(17)));
    assert_eq!(text(&ui.frame(vec![]), label), pos);
    ui.click(pos);
    assert_eq!(ui.app.state.selected(), Some(EntityId::from_raw(17)));
}

#[test]
fn hierarchy_release_does_not_select_a_replacement_row() {
    let (world, _, last) = seed();
    let mut ui = HierarchyUi::new(world, 1280);
    ui.frame(Vec::new());
    let label = last_label(last);
    let output = ui.scroll_to(&label, -10_000.0);
    let pos = text(&output, &label);
    ui.button(pos, true);
    let world = ui.app.state.world_mut().unwrap();
    let key = world.key(last).unwrap();
    assert!(world.despawn(key));
    let replacement = world.spawn((
        name("new child"),
        Parent {
            entity: EntityId::from_raw(last.raw() - 1),
        },
    ));
    assert_eq!(replacement.index(), key.index());
    let replacement = world.entity(replacement).unwrap();
    let label = format!("#{replacement}");
    let output = ui.button(pos, false);
    assert_eq!(ui.app.state.selected(), None, "松手不能选择复用行的实体");
    ui.click(text(&output, &label));
    assert_eq!(ui.app.state.selected(), Some(replacement));
}

#[test]
fn hierarchy_scrolls_and_selects_in_edit_and_play() {
    let (world, first, last) = seed();
    let mut ui = HierarchyUi::new(world, 1280);
    let output = ui.frame(Vec::new());
    let unnamed = text(&output, "#0");
    let first_label = first_label(first);
    let first_pos = text(&output, &first_label);
    assert!(unnamed.y < first_pos.y);
    assert!(visible_text(&output, &last_label(last)).is_none());
    ui.click(first_pos);
    assert_eq!(ui.app.state.selected(), Some(first));
    let output = ui.frame(Vec::new());
    text(&output, &format!("Entity {}", first.raw()));
    ui.click(text(&output, "Play"));
    assert!(ui.app.state.is_playing());

    let last_label = last_label(last);
    let output = ui.scroll_to(&last_label, -10_000.0);
    assert!(visible_text(&output, &first_label).is_none());
    ui.click(text(&output, &last_label));
    assert_eq!(ui.app.state.selected(), Some(last));
    let output = ui.frame(Vec::new());
    text(&output, &format!("Entity {}", last.raw()));
    ui.click(text(&output, "Stop"));
    assert!(!ui.app.state.is_playing());
    assert_eq!(ui.app.state.selected(), Some(first));

    let hash = ui.app.state.world().state_hash();
    let output = ui.scroll_to(&first_label, 10_000.0);
    assert!(visible_text(&output, &last_label).is_none());
    assert_eq!(ui.app.state.world().state_hash(), hash);
    assert!(!ui.app.state.can_undo());
}

#[test]
#[ignore = "用实际 egui GPU 合成输出 1280 / 1440 / 1920 的面板截图"]
fn hierarchy_panel_screenshots() {
    let root = std::env::temp_dir().join("xgc-s6-hierarchy");
    std::fs::create_dir_all(&root).unwrap();
    let gpu = GpuContext::headless().unwrap();
    for width in [1280, 1440, 1920] {
        let (world, first, _) = seed();
        let mut ui = HierarchyUi::new(world, width);
        ui.app.state.select(Some(first));
        let output = ui.frame(Vec::new());
        text(&output, "Hierarchy");
        text(&output, &first_label(first));
        text(&output, "Inspector");
        text(&output, &format!("Entity {}", first.raw()));
        let path = root.join(format!("hierarchy-{width}x720.png"));
        write_panel_screenshot(&gpu, &ui.ctx, output, [width, 720], &path);
        println!("Hierarchy 面板截图：{}", path.display());
    }
}

#[cfg(windows)]
pub(super) fn plugin_panel_screenshots(scene: &Path, root: &Path, spinner: EntityId) {
    let gpu = GpuContext::headless().unwrap();
    for width in [1280, 1440, 1920] {
        let mut ui = HierarchyUi::with_state(EditorState::open(scene).unwrap(), width);
        ui.app.state.select(Some(spinner));
        let output = ui.frame(Vec::new());
        text(&output, "Inspector");
        text(&output, "behaviors.spinner");
        text(&output, "speed (°/s)");
        let path = root.join(format!("plugin-inspector-{width}x720.png"));
        write_panel_screenshot(&gpu, &ui.ctx, output, [width, 720], &path);
        println!("Plugin Inspector 面板截图：{}", path.display());
    }
}

fn write_panel_screenshot(
    gpu: &GpuContext,
    ctx: &egui::Context,
    output: egui::FullOutput,
    [width, height]: [u32; 2],
    path: &Path,
) {
    let mut renderer = egui_wgpu::Renderer::new(
        gpu.device(),
        wgpu::TextureFormat::Rgba8Unorm,
        None,
        1,
        false,
    );
    super::write_ui_shot(gpu, ctx, &mut renderer, output, [width, height], path).unwrap();
}
