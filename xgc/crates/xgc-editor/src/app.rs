//! eframe 编辑器窗口：工具栏、层级、Inspector 和 3D 视口。

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod apply_review;
mod asset_import;
mod assets_panel;
mod camera_preview;
mod clicks;
mod clip_graph;
mod component_picker;
mod dependencies;
mod diagnostics;
#[cfg(windows)]
mod export_game;
mod game;
mod gizmos;
mod handles;
mod hud;
mod inspector;
mod marquee;
#[cfg(windows)]
mod native_plugins;
mod navigation;
mod occlusion;
mod outliner;
mod particles;
mod personal;
mod placement;
mod precise;
mod project;
mod project_copy;
mod project_manager;
mod resource_picker;
mod scene_changes;
mod scene_manager;
mod scene_prompt;
mod script_editor;
mod stats;
mod theme;
mod toolbar;
mod windows;
mod wire;
mod workspace;

#[cfg(test)]
mod editor_city_tests;
#[cfg(test)]
mod first_frame_tests;
#[cfg(test)]
mod gizmo_tests;
#[cfg(test)]
mod hierarchy_tests;
#[cfg(test)]
mod hud_tests;
#[cfg(test)]
mod reload_tests;

use eframe::egui;
use eframe::egui_wgpu;
use eframe::icon_data::IconDataExt;
use eframe::wgpu;
use xgc_host::native::NativePluginTrust;
use xgc_host::window::{fit_viewport, WindowInput};
use xgc_host::WindowAudio;
use xgc_reflect::Component;
use xgc_sim::DEFAULT_UI_VIEWPORT;
use xgc_world::MeshRenderer;

use xgc_render::{GpuContext, MeshCache, Renderer};

use crate::gizmo::project;
use crate::transform_ops::snap;
use crate::{AssetEntry, EditorState};
use xgc_base::EntityId;

struct Viewport {
    quality: Option<xgc_render::RenderQuality>,
    size: [u32; 2],
    texture: wgpu::Texture,
    id: egui::TextureId,
    renderer: Renderer,
    context: GpuContext,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum GizmoMode {
    Translate,
    Rotate,
    Scale,
}

pub struct EditorApp<'a> {
    state: EditorState,
    location: Option<project::Location>,
    recent: xgc_store::project::RecentProjects,
    play_trust: NativePluginTrust<'a>,
    status: Option<String>,
    prompt: Option<scene_prompt::Prompt>,
    pending_pick: Option<resource_picker::Pending>,
    after_drop: Option<egui::Event>,
    windows: windows::Windows,
    occlusion: occlusion::Occlusion,
    stats: stats::Stats,
    importer: asset_import::Panel,
    dependencies: dependencies::Panel,
    gizmos: gizmos::Gizmos,
    close_confirmed: bool,
    fonts_installed: bool,
    viewport: Option<Viewport>,
    game: game::Game,
    camera_preview: camera_preview::Preview,
    material_targets: Option<resource_picker::lighting::Targets>,
    show_collision: bool,
    particle_preview: Option<particles::Preview>,
    hud: Option<hud::Canvas>,
    orbit: navigation::Orbit,
    scene_views: scene_prompt::Views,
    object_query: String,
    field_query: String,
    inspector_text: Option<egui::Id>,
    field_details: Option<inspector::Details>,
    prefab_comparison: Option<inspector::PrefabComparison>,
    comparison: Option<inspector::Comparison>,
    plugin_details: Option<inspector::PluginDetails>,
    reveal_component: Option<(EntityId, String)>,
    reveal_field: Option<crate::resource_ops::Binding>,
    original_color: Option<EntityId>,
    asset_query: String,
    browser: assets_panel::Browser,
    content_open: Option<bool>,
    immersive: bool,
    precise: precise::Precise,
    placement: Option<placement::Placement>,
    last_selection: Option<EntityId>,
    marquee: Option<marquee::Marquee>,
    gizmo: Option<handles::Drag>,
    coordinates: handles::Coordinates,
    gizmo_mode: GizmoMode,
    tools: personal::Tools,
    tools_path: Option<PathBuf>,
    script_editor: script_editor::ScriptEditor,
    last_play_update: Option<Instant>,
    diagnostics: diagnostics::Panel,
    next_script_scan: Option<Instant>,
    play_input: WindowInput,
    play_audio: WindowAudio,
    source_audition: resource_picker::SourceAudition,
    assets: Option<Vec<AssetEntry>>,
    resources: Option<crate::resource_ops::Library>,
    material_snapshot: Option<inspector::MaterialSnapshot>,
    source_visit: Option<assets_panel::SourceVisit>,
    selected_asset: Option<String>,
    tree: outliner::Tree,
}

/// 在不创建原生窗口的情况下合成编辑器视口截图。
///
/// 这个入口复用编辑器自己的工具栏、层级和 Inspector 绘制函数，便于 CI 和验收机
/// 对真实项目做三档宽度的只读截图检查。中央区域使用生产 Renderer 绘制实际场景，
/// 面板仍由编辑器自己的 egui 绘制函数负责，不触碰项目文件或编辑器偏好。
pub(crate) fn render_ui_shot(
    state: EditorState,
    width: u32,
    height: u32,
    path: &Path,
) -> Result<(), String> {
    if width == 0 || height == 0 {
        return Err("--ui-size requires positive integers".to_string());
    }
    let gpu = GpuContext::headless()
        .map_err(|err| format!("Could not create a headless GPU device. {err}"))?;
    let ctx = egui::Context::default();
    install_fonts(&ctx);
    ctx.style_mut(|style| style.animation_time = 0.0);
    let mut app = EditorApp::new(state, NativePluginTrust::default());
    app.browser.capture = true;
    let first_entity = { app.state.world().entity_ids(Some(MeshRenderer::ID)).next() };
    if let Some(entity) = first_entity {
        app.state.select(Some(entity));
    }
    let format = wgpu::TextureFormat::Rgba8Unorm;
    let mut renderer = egui_wgpu::Renderer::new(gpu.device(), format, None, 1, false);
    let mut context = Some(gpu);
    let mut error = None;
    let screen_rect = Some(egui::Rect::from_min_size(
        egui::Pos2::ZERO,
        egui::vec2(width as f32, height as f32),
    ));
    let output = ctx.run(
        egui::RawInput {
            screen_rect,
            ..Default::default()
        },
        |ctx| {
            // 滚动区和停靠面板首遍只测量，第二遍使用已经确定的裁剪矩形。
            if ctx.cumulative_pass_nr() == 0 {
                ctx.request_discard("Measure editor layout");
            }
            app.workspace(ctx, |app, ui| {
                let size = app.render_size(ui);
                app.ensure_viewport(size, &mut renderer, || {
                    context.take().expect("Create the initial viewport")
                });
                if let Err(err) = app.canvas(ui, Instant::now(), None) {
                    error = Some(err);
                }
            });
        },
    );
    if let Some(err) = error {
        return Err(err);
    }
    let gpu = &app
        .viewport
        .as_ref()
        .ok_or("Viewport initialization failed")?
        .context;
    write_ui_shot(gpu, &ctx, &mut renderer, output, [width, height], path)
}

fn write_ui_shot(
    gpu: &GpuContext,
    ctx: &egui::Context,
    renderer: &mut egui_wgpu::Renderer,
    output: egui::FullOutput,
    [width, height]: [u32; 2],
    path: &Path,
) -> Result<(), String> {
    let (device, queue) = (gpu.device(), gpu.queue());
    let dimensions = egui_wgpu::ScreenDescriptor {
        size_in_pixels: [width, height],
        pixels_per_point: output.pixels_per_point,
    };
    for (id, delta) in &output.textures_delta.set {
        renderer.update_texture(device, queue, *id, delta);
    }
    let primitives = ctx.tessellate(output.shapes, output.pixels_per_point);
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("xgc-editor-ui-shot"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&wgpu::TextureViewDescriptor::default());
    let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
        label: Some("xgc-editor-ui-shot-encoder"),
    });
    let cmd = renderer.update_buffers(device, queue, &mut encoder, &primitives, &dimensions);
    {
        let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("xgc-editor-ui-shot-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        renderer.render(&mut pass.forget_lifetime(), &primitives, &dimensions);
    }
    queue.submit(cmd.into_iter().chain([encoder.finish()]));
    let rgba = gpu
        .read_texture_rgba8(&target, width, height)
        .map_err(|err| format!("Could not read the screenshot. {err}"))?;
    let png = egui::IconData {
        rgba,
        width,
        height,
    }
    .to_png_bytes()
    .map_err(|err| format!("Could not encode the screenshot. {err}"))?;
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)
            .map_err(|err| format!("Could not create the screenshot directory. {err}"))?;
    }
    std::fs::write(path, png).map_err(|err| format!("Could not save the screenshot. {err}"))
}

impl<'a> EditorApp<'a> {
    pub fn new(state: EditorState, play_trust: NativePluginTrust<'a>) -> Self {
        Self {
            orbit: navigation::Orbit::from_world(state.world()),
            scene_views: Default::default(),
            location: project::Location::read(&state),
            recent: Default::default(),
            state,
            play_trust,
            status: None,
            prompt: None,
            pending_pick: None,
            after_drop: None,
            windows: Default::default(),
            occlusion: Default::default(),
            stats: Default::default(),
            importer: Default::default(),
            dependencies: Default::default(),
            gizmos: Default::default(),
            close_confirmed: false,
            fonts_installed: false,
            viewport: None,
            game: Default::default(),
            camera_preview: Default::default(),
            material_targets: None,
            show_collision: false,
            particle_preview: None,
            hud: None,
            object_query: String::new(),
            field_query: String::new(),
            inspector_text: None,
            field_details: None,
            prefab_comparison: None,
            comparison: None,
            plugin_details: None,
            reveal_component: None,
            reveal_field: None,
            original_color: None,
            asset_query: String::new(),
            browser: Default::default(),
            content_open: None,
            immersive: false,
            precise: Default::default(),
            placement: None,
            last_selection: None,
            marquee: None,
            gizmo: None,
            coordinates: Default::default(),
            gizmo_mode: GizmoMode::Translate,
            tools: Default::default(),
            tools_path: None,
            script_editor: Default::default(),
            last_play_update: None,
            diagnostics: Default::default(),
            next_script_scan: None,
            play_input: WindowInput::default(),
            play_audio: WindowAudio::default(),
            source_audition: Default::default(),
            assets: None,
            resources: None,
            material_snapshot: None,
            source_visit: None,
            selected_asset: None,
            tree: outliner::Tree::default(),
        }
    }

    fn viewport_meshes(&self) -> MeshCache {
        MeshCache::with_assets(self.state.asset_paths())
    }

    fn project_renderer(&self, context: &GpuContext) -> Renderer {
        let mut renderer = Renderer::new(self.viewport_meshes());
        if let Some(project) = &self.state.project {
            let manifest = project.manifest();
            renderer.apply_project_settings(context, manifest.render, manifest.quality);
        }
        renderer
    }

    fn ensure_viewport(
        &mut self,
        size: [u32; 2],
        painter: &mut egui_wgpu::Renderer,
        make_context: impl FnOnce() -> GpuContext,
    ) {
        if self
            .viewport
            .as_ref()
            .is_some_and(|viewport| viewport.size == size)
        {
            self.prepare_template(painter);
            self.prepare_camera_preview(painter);
            self.prepare_material_preview(painter);
            self.prepare_game(painter);
            return;
        }
        let (renderer, context) = match self.viewport.take() {
            Some(old) => {
                painter.free_texture(&old.id);
                (old.renderer, old.context)
            }
            None => {
                let context = make_context();
                let renderer = self.project_renderer(&context);
                (renderer, context)
            }
        };
        let (texture, id) = Self::viewport_texture(&context, painter, size);
        self.viewport = Some(Viewport {
            quality: None,
            size,
            texture,
            id,
            renderer,
            context,
        });
        self.prepare_template(painter);
        self.prepare_camera_preview(painter);
        self.prepare_material_preview(painter);
        self.prepare_game(painter);
    }

    fn viewport_texture(
        context: &GpuContext,
        painter: &mut egui_wgpu::Renderer,
        size: [u32; 2],
    ) -> (wgpu::Texture, egui::TextureId) {
        let texture = context.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("xgc-editor-viewport"),
            size: wgpu::Extent3d {
                width: size[0],
                height: size[1],
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8UnormSrgb,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | if cfg!(test) {
                    wgpu::TextureUsages::COPY_SRC
                } else {
                    wgpu::TextureUsages::empty()
                },
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let id = painter.register_native_texture(context.device(), &view, wgpu::FilterMode::Linear);
        (texture, id)
    }

    fn render_viewport(&mut self) -> Result<(), String> {
        let highlighted = self.highlighted_entity().filter(|_| self.gizmos.tint);
        let preview_particles = self
            .particle_preview
            .as_ref()
            .filter(|p| p.is_selected(&self.state))
            .map(particles::Preview::quads);
        let viewport = self
            .viewport
            .as_mut()
            .ok_or("No wgpu backend. Viewport unavailable.")?;
        viewport
            .renderer
            .set_particles(self.state.particle_quads().to_vec());
        // 预览画质只影响当前会话。Stop 后沿用同一设备恢复完整的工程设置。
        let (render, base) = self
            .state
            .project
            .as_ref()
            .map(|p| (p.manifest().render, p.manifest().quality))
            .unwrap_or_default();
        let quality = self
            .state
            .play
            .as_ref()
            .map_or(base, |play| play.runner.preferences().render_quality(base));
        if viewport.quality != Some(quality) {
            viewport
                .renderer
                .apply_project_settings(&viewport.context, render, quality);
            viewport.renderer.reset_taa_history();
            if let Some(pic) = &mut self.game.picture {
                pic.targets = Default::default();
            }
            viewport.quality = Some(quality);
        }
        if let Err(err) = self.orbit.apply_focus(
            &self.state,
            &mut self.tree,
            &mut viewport.renderer,
            viewport.size,
        ) {
            self.status = Some(format!("Cannot frame selection. {err}"));
        }
        let world = self
            .gizmo
            .as_ref()
            .map_or_else(|| self.state.world(), |drag| &drag.world);
        let clip = self
            .windows
            .timeline_image(&self.state)
            .and_then(|(id, particles)| {
                let key = world.key(id)?;
                let [w, h] = viewport.size;
                Some((
                    xgc_render::camera_projection(world.get(key)?, world.get(key)?, w, h),
                    particles,
                ))
            });
        if clip.is_some() {
            viewport.renderer.reset_taa_history();
        }
        let scene = || {
            if let Some((camera, particles)) = clip {
                xgc_render::SceneView {
                    preview_particles: Some(particles),
                    ..xgc_render::SceneView::new(&viewport.texture, camera)
                }
            } else {
                xgc_render::SceneView {
                    texture: &viewport.texture,
                    camera: self.orbit.view(viewport.size),
                    selected: highlighted,
                    shading: self.orbit.shading,
                    hidden: Some(self.tree.hidden()),
                    preview_particles,
                }
            }
        };
        let capture = self.occlusion.request && self.windows.visible(windows::Tab::Occlusion);
        if capture {
            viewport.renderer.begin_visibility_capture();
        }
        let sample = self
            .stats
            .begin(
                &self.state,
                self.windows.visible(windows::Tab::Stats)
                    || self.windows.visible(windows::Tab::Profiler),
                self.hud.is_some(),
            )
            .then(|| {
                self.stats.device_capture(
                    &mut viewport.context,
                    &mut viewport.renderer,
                    self.windows.visible(windows::Tab::Profiler),
                )
            });
        let result = (|| {
            let result = if let Some(pic) = self
                .game
                .picture
                .as_mut()
                .filter(|_| !matches!(self.game.text, Some(Err(_))))
            {
                let text = match &self.state.play {
                    Some(play) => play.runner.game_text(),
                    None => self
                        .game
                        .text
                        .as_ref()
                        .ok_or("No preview text")?
                        .as_ref()
                        .map_err(|err| format!("Cannot load Game text. {err}"))?,
                };
                let scene = self.game.scene_visible.then(scene);
                viewport
                    .renderer
                    .render_preview(
                        &viewport.context,
                        &pic.texture,
                        world,
                        text,
                        &mut pic.targets,
                        scene,
                    )
                    .map(|(game, scene)| {
                        (
                            Some(stats::Camera {
                                stats: game,
                                size: [pic.texture.width(), pic.texture.height()],
                            }),
                            scene,
                        )
                    })
            } else if let Some(canvas) = &self.hud {
                viewport
                    .renderer
                    .render_game(
                        &viewport.context,
                        &viewport.texture,
                        canvas.world(&self.state),
                        &canvas.text,
                    )
                    .map(|_| (None, None))
            } else {
                viewport
                    .renderer
                    .render_view(&viewport.context, world, scene())
                    .map(|s| (None, Some(s)))
            };
            result.map_err(|err| format!("Viewport render failed. {err}"))
        })();
        if let Some(capture) = sample {
            let sample = capture.finish(&mut viewport.context, &mut viewport.renderer);
            match &result {
                Ok((None, _)) if !self.game.scene_visible => self
                    .stats
                    .unavailable("Game preview unavailable. Check the Game view and retry."),
                Ok((game, scene)) => self.stats.finish(
                    &mut self.state,
                    &viewport.renderer,
                    sample,
                    *game,
                    scene.map(|stats| stats::Camera {
                        stats,
                        size: viewport.size,
                    }),
                ),
                Err(_) => self
                    .stats
                    .unavailable("Render failed. Waiting for a valid frame."),
            }
        }
        if capture {
            let sample = viewport
                .renderer
                .end_visibility_capture()
                .filter(|_| result.is_ok() && self.hud.is_none());
            self.occlusion.finish(&self.state, sample);
        }
        result.map(|_| ())
    }

    fn render_size(&self, ui: &egui::Ui) -> [u32; 2] {
        if let Some(canvas) = &self.hud {
            return canvas.size;
        }
        if self.windows.timeline_image(&self.state).is_some() {
            return self.game.size;
        }
        if !self.game.scene_visible {
            return self.viewport.as_ref().map_or([1, 1], |v| v.size);
        }
        let size = ui.available_size() * ui.ctx().pixels_per_point();
        let factor = (4096. / size.max_elem()).min(1.);
        [size.x, size.y].map(|d| (d * factor).round().max(1.) as u32)
    }

    fn canvas(
        &mut self,
        ui: &mut egui::Ui,
        now: Instant,
        play_scene: Option<u64>,
    ) -> Result<(), String> {
        let viewport = self.viewport.as_ref().ok_or("No rendering device")?;
        let (id, size) = (viewport.id, viewport.size);
        let available = ui.available_rect_before_wrap();
        let rect = fit_viewport(available, size);
        // egui 会为布局重复执行同一帧。设备边沿和模拟时钟只交给首遍。
        if ui.ctx().output(|o| o.num_completed_passes == 0) {
            self.tick_play(ui.ctx(), now, self.game.image);
        }
        // 最大化工具仍可单步切关。退出绘制前交接缓存，避免恢复后复用旧世界。
        let meshes = self
            .state
            .play
            .as_mut()
            .and_then(|p| p.runner.take_scene_meshes());
        if meshes.is_some() || play_scene != self.state.play_scene_generation() {
            if let Some(viewport) = &mut self.viewport {
                if meshes.is_some() || play_scene.is_some() {
                    viewport.renderer.replace_scene_models(meshes);
                } else {
                    viewport.renderer.reset_taa_history();
                }
            }
            if let Some(pic) = &mut self.game.picture {
                pic.targets = Default::default();
            }
        }
        // 工具最大化时维持唯一游戏时钟，跳过不可见的视口与 HUD 操作。
        if self.placement.is_some()
            && (self.state.is_playing()
                || self.hud.is_some()
                || self.windows.maximized()
                || !self.game.scene_visible
                || self.prompt.is_some()
                || self.windows.exporting()
                || self.pending_name())
        {
            self.placement = None;
        }
        if self.windows.maximized()
            || self.hud.is_some()
            || !self.game.scene_visible
            || self.state.is_playing()
            || rect.is_none()
        {
            self.marquee = None;
        }
        if self.windows.maximized() {
            self.gizmo = None;
            return Ok(());
        }
        if self.hud.is_some() && !self.state.is_playing() {
            return self.hud_canvas(ui, available, id);
        }
        let uv = egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.));
        if !self.game.scene_visible {
            self.gizmo = None;
            return self.draw_views(ui);
        }
        let Some(rect) = rect.filter(|r| r.is_positive()) else {
            return Ok(());
        };
        let response = ui.allocate_rect(rect, egui::Sense::click_and_drag());
        if let Some((camera, _)) = self.windows.timeline_image(&self.state) {
            self.gizmo = None;
            self.marquee = None;
            self.draw_views(ui)?;
            let painter = ui.painter_at(rect);
            painter.image(id, rect, uv, egui::Color32::WHITE);
            let label =
                egui::Rect::from_min_size(rect.min + egui::vec2(8., 8.), egui::vec2(188., 25.));
            painter.rect_filled(label, 3., theme::FIELD);
            painter.text(
                label.center(),
                egui::Align2::CENTER_CENTER,
                format!("Timeline   Camera #{}", camera.raw()),
                egui::FontId::proportional(13.),
                theme::GOLD,
            );
            return Ok(());
        }
        self.tree.sync_flags(&self.state);
        let overlay = self.camera_preview.bounds(rect).filter(|_| {
            !self
                .state
                .selected()
                .is_some_and(|id| self.tree.hidden().contains(&id))
        });
        let over_preview = overlay.is_some_and(|panel| {
            ui.input(|i| {
                i.pointer.press_origin().is_some_and(|p| panel.contains(p))
                    || clicks::primary_pos(i).is_some_and(|p| panel.contains(p))
            })
        });
        let over_compass = !over_preview
            && self.gizmo.is_none()
            && self.placement.is_none()
            && !self.state.is_playing()
            && self.orbit.compass_input(&response);
        if !over_compass
            && self.marquee.is_none()
            && !over_preview
            && self.gizmo.is_none()
            && !self.pick_marker(&response, size)
        {
            self.navigate(&response, size);
        }
        self.draw_views(ui)?;
        let painter = ui.painter_at(rect);
        painter.image(id, rect, uv, egui::Color32::WHITE);
        let view = self.orbit.view(size).0;
        self.paint_overlays(&painter, &response, size);
        if self.state.is_playing() {
            self.gizmo = None;
            if self.state.is_paused() {
                self.draw_collider(&painter, rect, view);
            }
        } else {
            self.orbit.draw_grid(&painter, rect, view, self.tools.grid);
            let drag_started = !over_compass
                && !over_preview
                && self.placement.is_none()
                && clicks::canvas_drag_started(&response);
            if self.placement.is_some() {
                self.gizmo = None;
                self.placement_overlay(&painter, &response, size, over_preview);
            } else if self.paint_precise_preview(&painter, rect, view) {
                self.gizmo = None;
            } else if let Some(id) = self.state.selected() {
                if !self.tree.hidden().contains(&id) {
                    if self.gizmos.show_frustum() {
                        self.camera_preview.frustum(&painter, rect, view);
                    }
                    self.draw_collider(&painter, rect, view);
                }
                if self.gizmos.handles
                    && self.tree.pickable(id)
                    && !over_compass
                    && (!over_preview || self.gizmo.is_some())
                {
                    self.paint_gizmo(&painter, rect, &response, size, drag_started);
                } else {
                    self.gizmo = None;
                }
            } else if !self.state.group().is_empty() {
                self.draw_collider(&painter, rect, view);
            }
            self.box_select(&painter, &response, size, drag_started);
            self.orbit.draw_compass(&painter, rect);
            if let Some(panel) = overlay {
                self.paint_camera_preview(ui, panel);
            }
        }
        Ok(())
    }
    fn poll_play_scripts(&mut self, ctx: &egui::Context, now: Instant) {
        const INTERVAL: Duration = Duration::from_secs(1);
        if !self.state.is_playing() {
            self.next_script_scan = None;
            return;
        }
        let next = *self.next_script_scan.get_or_insert(now + INTERVAL);
        if now < next {
            ctx.request_repaint_after(next - now);
            return;
        }
        self.next_script_scan = Some(now + INTERVAL);
        match self.state.poll_script_reload() {
            Ok(0) => {}
            Ok(count) => {
                self.status = Some(format!("Reloaded {count} script instances"));
                ctx.request_repaint();
            }
            Err(err) => {
                self.status = Some(format!(
                    "Script reload failed. {}",
                    self.state.play_log.feedback(err)
                ));
                ctx.request_repaint();
            }
        }
        ctx.request_repaint_after(INTERVAL);
    }

    fn tick_play(&mut self, ctx: &egui::Context, now: Instant, viewport: Option<egui::Rect>) {
        if !self.state.is_playing() {
            if self.last_play_update.take().is_some() {
                self.play_audio.clear();
            }
            self.play_input = WindowInput::default();
            return;
        }
        self.play_input
            .set_display(self.game.size, self.game.visible_image());
        if self.game.focused {
            self.play_input.sample(ctx, viewport);
        } else {
            self.play_input.release(ctx);
        }
        if self.state.is_paused() {
            if self.last_play_update.take().is_some() {
                self.play_audio.clear();
            }
            self.play_input.discard_edges();
            self.play_input.clear_pad_context();
            return;
        }
        let elapsed = self
            .last_play_update
            .replace(now)
            .map_or(Duration::ZERO, |previous| {
                now.saturating_duration_since(previous)
            });
        match self.state.advance_play_with_io(
            elapsed,
            Some(&mut self.play_input),
            |samples, switched| {
                if switched {
                    self.play_audio.clear();
                }
                if !self.game.muted {
                    self.play_audio.submit(samples);
                }
            },
        ) {
            Ok(Some(wait)) => ctx.request_repaint_after(wait.saturating_sub(now.elapsed())),
            Ok(None) => self.last_play_update = None,
            Err(err) => {
                self.last_play_update = None;
                self.play_input.discard_edges();
                self.play_audio.clear();
                self.status = Some(self.state.play_log.feedback(err));
                ctx.request_repaint();
            }
        }
    }
}

impl eframe::App for EditorApp<'_> {
    fn raw_input_hook(&mut self, ctx: &egui::Context, input: &mut egui::RawInput) {
        clicks::drop_input(ctx, input, &mut self.after_drop);
    }

    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        if !self.fonts_installed {
            install_fonts(ctx);
            self.fonts_installed = true;
        }
        let now = Instant::now();
        let play_scene = self.state.play_scene_generation();
        // 工具栏可以执行暂停单步，先处理到期的脚本修改再画按钮。
        self.poll_play_scripts(ctx, now);
        self.workspace(ctx, |app, ui| {
            let Some(rs) = frame.wgpu_render_state() else {
                ui.label("No wgpu backend. Viewport unavailable.");
                return;
            };
            app.ensure_viewport(app.render_size(ui), &mut rs.renderer.write(), || {
                GpuContext::from_arc(
                    rs.device.clone(),
                    rs.queue.clone(),
                    rs.adapter.get_info(),
                    xgc_render::preferred_sample_count(&rs.adapter),
                )
            });
            if let Err(err) = app.canvas(ui, now, play_scene) {
                app.status = Some(err);
            }
        });
    }
}

fn install_fonts(ctx: &egui::Context) {
    theme::install(ctx);
    xgc_host::window::install_fonts(ctx);
}

fn native_options() -> eframe::NativeOptions {
    let mut options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1440., 900.])
            .with_min_inner_size([960., 600.]),
        // 取交换链图像也会阻塞事件循环。编辑器优先响应下一次输入，平台按能力回退。
        wgpu_options: eframe::egui_wgpu::WgpuConfiguration {
            present_mode: wgpu::PresentMode::AutoNoVsync,
            desired_maximum_frame_latency: Some(1),
            ..Default::default()
        },
        ..Default::default()
    };
    stats::device::setup(&mut options.wgpu_options.wgpu_setup);
    options
}

#[test]
fn native_editor_requests_one_frame_without_vsync() {
    let options = native_options();
    assert_eq!(
        options.wgpu_options.present_mode,
        wgpu::PresentMode::AutoNoVsync
    );
    assert_eq!(options.wgpu_options.desired_maximum_frame_latency, Some(1));
}

pub fn run(path: Option<PathBuf>, trust: NativePluginTrust<'_>) -> eframe::Result {
    let state = match path {
        Some(path) => match EditorState::open(&path) {
            Ok(state) => state,
            Err(err) => {
                eprintln!("{err}");
                return Ok(());
            }
        },
        None => EditorState::demo(),
    };
    let mut app = EditorApp::new(state, trust);
    if let Some(dir) = personal::directory() {
        app.recent = xgc_store::project::RecentProjects::at(dir.join("recent-projects.txt"));
        app.enable_tools(dir.join("tools.json"));
        app.enable_layouts(dir.join("layout.json"));
    }
    app.remember_project(None);
    let mut options = native_options();
    options.viewport = options.viewport.with_title(app.window_title());
    eframe::run_native(
        "XGC Editor",
        options,
        Box::new(move |_cc| Ok(Box::new(app))),
    )
}
