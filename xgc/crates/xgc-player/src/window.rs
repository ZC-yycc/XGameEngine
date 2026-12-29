//! 图形播放器窗口：每帧仿真 + 脚本 + wgpu 视口。

use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Duration, Instant};

use eframe::egui;
use eframe::egui_wgpu::RenderState;
use xgc_host::window::{self, fit_viewport, WindowInput};
use xgc_host::{FixedStepClock, ScriptedRunner, WindowAudio};
use xgc_render::{GpuContext, RenderQuality, RenderSettings, Renderer};
use xgc_sim::{InputMap, DEFAULT_UI_VIEWPORT};

use crate::{
    player_stats, replay::Replay, view::SceneView, Launch, NativePluginTrust, PlayerStats,
    PlayingScene,
};

#[cfg(test)]
mod localized_hud;
#[cfg(test)]
mod playable_input;
#[cfg(test)]
mod settings_tests;

struct Viewport {
    view: SceneView,
    id: egui::TextureId,
}

type ReplayResult = Rc<RefCell<Option<Result<PlayerStats, String>>>>;

struct WindowReplay {
    state: Replay,
    result: ReplayResult,
    started: Instant,
    renders: u64,
}

struct PlayerApp {
    diagnostics: bool,
    dir: PathBuf,
    runner: Option<ScriptedRunner>,
    clock: Option<FixedStepClock>,
    last_update: Option<Instant>,
    failed: bool,
    renderer: Option<Renderer>,
    render_settings: (RenderSettings, RenderQuality),
    input_map: Option<InputMap>,
    settings: xgc_host::window::SettingsMenu,
    saved_at: Option<Instant>,
    retry_failed: bool,
    quit_after_save: bool,
    project_quality: RenderQuality,
    input: WindowInput,
    audio: WindowAudio,
    scene: Option<String>,
    error: Option<String>,
    viewport: Option<Viewport>,
    frames: u64,
    replay: Option<WindowReplay>,
}

impl PlayerApp {
    fn new(launch: Launch<'_>, trust: NativePluginTrust<'_>, replay: Option<WindowReplay>) -> Self {
        let mut app = Self {
            diagnostics: true,
            dir: launch.path.to_path_buf(),
            runner: None,
            clock: None,
            last_update: None,
            failed: false,
            renderer: None,
            render_settings: Default::default(),
            input_map: None,
            settings: Default::default(),
            saved_at: None,
            retry_failed: false,
            quit_after_save: false,
            project_quality: Default::default(),
            input: WindowInput::default(),
            audio: WindowAudio::default(),
            scene: launch.scene.map(str::to_string),
            error: None,
            viewport: None,
            frames: 0,
            replay,
        };
        if let Err(err) = app.load(launch, trust) {
            app.error = Some(err);
        }
        app
    }

    fn load(&mut self, launch: Launch<'_>, trust: NativePluginTrust<'_>) -> Result<(), String> {
        let loaded = launch.load()?;
        let scope = if self.replay.is_some() {
            xgc_store::DataScope::Automation
        } else {
            xgc_store::DataScope::Player
        };
        let PlayingScene {
            runner,
            meshes,
            mut input,
        } = loaded.runner(trust, true, scope)?;
        self.dir = loaded.source.root().to_path_buf();
        self.render_settings = loaded.source.render_settings();
        self.project_quality = self.render_settings.1;
        self.render_settings.1 = runner.preferences().render_quality(self.project_quality);
        self.settings = xgc_host::window::SettingsMenu::new(&runner, &mut input);
        self.input_map = input;
        self.renderer = Some(Renderer::for_game(
            meshes,
            runner.world(),
            self.render_settings,
        ));
        self.clock = Some(FixedStepClock::new(runner.fixed_dt()));
        self.runner = Some(runner);
        Ok(())
    }

    fn ensure_viewport(&mut self, render_state: &RenderState) {
        let Some(renderer) = self.renderer.take() else {
            return;
        };
        let context = GpuContext::from_arc(
            render_state.device.clone(),
            render_state.queue.clone(),
            render_state.adapter.get_info(),
            xgc_render::preferred_sample_count(&render_state.adapter),
        );
        let mut capture = false;
        if let Some(replay) = &self.replay {
            if let Err(err) = replay.state.record_gpu(&context) {
                self.fail(err);
                return;
            }
            capture = replay.state.has_captures();
        }
        let view = SceneView::new(context, renderer, self.render_settings, capture);
        let texture_view = view.texture.create_view(&Default::default());
        let id = render_state.renderer.write().register_native_texture(
            view.context.device(),
            &texture_view,
            eframe::wgpu::FilterMode::Linear,
        );
        self.viewport = Some(Viewport { view, id });
    }

    fn step(&mut self) -> Result<(), String> {
        let Some(runner) = self.runner.as_mut() else {
            return Ok(());
        };
        if let Some(replay) = &mut self.replay {
            replay.state.feed(self.frames + 1, &mut self.input);
        }
        let generation = runner.scene_generation();
        runner.step_window(self.input_map.as_ref(), &mut self.input)?;
        self.frames += 1;
        if runner.scene_generation() != generation {
            self.audio.clear();
            if let Some(viewport) = &mut self.viewport {
                viewport.view.reset_history();
            }
        }
        self.audio.submit(runner.audio_samples());
        if let Some(replay) = &mut self.replay {
            replay.state.record(self.frames, runner)?;
        } else if let Some(saved) = runner.last_save_succeeded() {
            self.saved_at = saved.then(Instant::now);
            if !saved {
                self.retry_failed = false;
                self.last_update = None;
                self.audio.clear();
                runner.clear_input();
                self.input = WindowInput::default();
            }
        }
        Ok(())
    }

    fn awaiting_save_choice(&self) -> bool {
        self.replay.is_none()
            && self
                .runner
                .as_ref()
                .and_then(ScriptedRunner::last_save_succeeded)
                == Some(false)
    }

    fn resolve_save(&mut self, choice: window::SaveChoice) {
        let Some(runner) = &mut self.runner else {
            return;
        };
        match choice {
            window::SaveChoice::Retry => {
                self.retry_failed = !runner.retry_failed_save();
                self.saved_at = (!self.retry_failed).then(Instant::now);
            }
            window::SaveChoice::Discard => runner.discard_failed_save(),
            window::SaveChoice::CancelQuit => self.quit_after_save = false,
        }
    }

    fn save_prompt(&mut self, ctx: &egui::Context, language: xgc_host::Language) {
        if !self.awaiting_save_choice() {
            return;
        }
        self.last_update = None;
        // 必须在本帧最后一步之后检查。关闭请求可能和写盘失败同帧，也可能重复到达。
        let closing = ctx.input(|i| i.viewport().close_requested());
        if closing {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            self.quit_after_save = true;
        }
        let choice = window::save_prompt(ctx, language, self.retry_failed, self.quit_after_save);
        if let Some(choice) = choice.filter(|_| !closing) {
            self.resolve_save(choice);
            if self.quit_after_save && !self.awaiting_save_choice() {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
            ctx.request_repaint();
        }
    }

    fn tick(&mut self, elapsed: Duration) -> Option<Duration> {
        if self.awaiting_save_choice() {
            return None;
        }
        let clock = self.clock.as_mut().filter(|_| !self.failed)?;
        let (steps, wait) = clock.advance(elapsed);
        for _ in 0..steps {
            if let Err(err) = self.step().and_then(|()| self.capture_replay_step()) {
                self.fail(err);
                return None;
            }
            // 每个固定步都会刷新存档结果，不能再追一帧把未保存的快照覆盖。
            if self.awaiting_save_choice() || self.replay_finished() {
                return None;
            }
        }
        Some(wait)
    }

    fn render_viewport(&mut self) -> Result<(), String> {
        if let (Some(runner), Some(viewport)) = (&self.runner, &mut self.viewport) {
            viewport.view.render(runner)?;
            if let Some(replay) = &mut self.replay {
                replay.renders += 1;
            }
        }
        Ok(())
    }

    fn capture_replay_step(&mut self) -> Result<(), String> {
        if !self.replay_captures_current_step() {
            return Ok(());
        }
        // 追帧可能跨过截图步，先画这个世界再执行下一个固定步。
        self.render_viewport()?;
        let replay = self.replay.as_ref().unwrap();
        let viewport = self.viewport.as_ref().ok_or("窗口没有游戏视口")?;
        let runner = self.runner.as_ref().ok_or("窗口没有运行世界")?;
        replay.state.capture(self.frames, &viewport.view, runner)
    }

    fn replay_captures_current_step(&self) -> bool {
        self.replay
            .as_ref()
            .is_some_and(|replay| replay.state.captures(self.frames))
    }

    fn replay_finished(&self) -> bool {
        self.replay
            .as_ref()
            .is_some_and(|replay| self.failed || self.frames == replay.state.frames())
    }

    fn fail(&mut self, err: String) {
        self.audio.clear();
        self.failed = true;
        self.error = Some(err);
    }

    fn finish_replay(&mut self, ctx: &egui::Context) {
        let replay = self.replay.take().unwrap();
        let result = if let Some(error) = self.error.take() {
            Err(error)
        } else {
            replay.state.finish().and_then(|()| {
                let runner = self.runner.as_ref().ok_or("窗口没有运行世界")?;
                eprintln!(
                    "replay window: elapsed_s={:.3} renders={} audio_active={}",
                    replay.started.elapsed().as_secs_f64(),
                    replay.renders,
                    self.audio.is_active(),
                );
                Ok(player_stats(runner, self.frames))
            })
        };
        *replay.result.borrow_mut() = Some(result);
        self.failed = true;
        ctx.send_viewport_cmd(egui::ViewportCommand::Close);
    }
}

impl eframe::App for PlayerApp {
    fn update(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let now = Instant::now();
        let elapsed = self
            .last_update
            .replace(now)
            .map_or(Duration::ZERO, |previous| {
                now.saturating_duration_since(previous)
            });
        if let Some(render_state) = frame.wgpu_render_state() {
            self.ensure_viewport(render_state);
        }
        if self.replay.is_some() && self.viewport.is_none() {
            let err = self
                .error
                .take()
                .unwrap_or_else(|| "窗口没有可用的 wgpu 视口".into());
            self.fail(err);
        }
        let language = self
            .runner
            .as_ref()
            .map(|r| r.preferences().language)
            .unwrap_or_default();
        let pending = self.awaiting_save_choice();
        egui::TopBottomPanel::top("xgc-player-status").show(ctx, |ui| {
            if let Some(runner) = &mut self.runner {
                ui.horizontal(|ui| {
                    if self.replay.is_none()
                        && ui
                            .add_enabled(
                                !pending,
                                egui::Button::new(window::settings_title(language)),
                            )
                            .clicked()
                    {
                        self.settings.open(runner);
                        self.audio.clear();
                        self.input = WindowInput::default();
                    }
                    if self.saved_at.is_some_and(|at| {
                        now.saturating_duration_since(at) < Duration::from_secs(2)
                    }) {
                        ui.strong(window::saved_label(language));
                    }
                    if self.diagnostics {
                        let scene = runner.current_scene();
                        let status = window::player_status(
                            language,
                            scene.as_deref().or(self.scene.as_deref()),
                            self.frames,
                            runner.world().len(),
                        );
                        ui.add(egui::Label::new(status).truncate())
                            .on_hover_text(self.dir.display().to_string());
                    }
                });
                if runner.preferences_error().is_some() {
                    ui.colored_label(egui::Color32::YELLOW, window::settings_warning(language));
                }
            }
            if let Some(error) = &self.error {
                let message = if self.diagnostics {
                    error.as_str()
                } else {
                    language.select([
                        "游戏运行出错，请重新启动。",
                        "遊戲執行錯誤，請重新啟動。",
                        "A game error occurred. Please restart.",
                        "エラーが発生しました。再起動してください。",
                        "오류가 발생했습니다. 게임을 다시 시작하세요.",
                        "Ошибка игры. Перезапустите игру.",
                    ])
                };
                ui.colored_label(egui::Color32::RED, message);
            }
        });
        let blocked = pending || self.quit_after_save || self.settings.is_open();
        if self.settings.is_open() {
            self.last_update = None;
            if let Some(runner) = &mut self.runner {
                if self.settings.show(ctx, runner, &mut self.input_map) {
                    self.render_settings.1 =
                        runner.preferences().render_quality(self.project_quality);
                    if let Some(viewport) = &mut self.viewport {
                        viewport.view.apply_settings(self.render_settings);
                    }
                }
            }
            if !self.settings.is_open() {
                ctx.request_repaint();
            }
        }
        let wait = egui::CentralPanel::default()
            .show(ctx, |ui| {
                let image_rect = fit_viewport(ui.available_rect_before_wrap(), DEFAULT_UI_VIEWPORT)
                    .filter(|_| self.viewport.is_some());
                if self.replay.is_none() && !blocked {
                    self.input.sample(ctx, image_rect);
                }
                let was_running = !self.failed;
                let previous_step = self.frames;
                let wait = if blocked { None } else { self.tick(elapsed) };
                let already_rendered =
                    previous_step != self.frames && self.replay_captures_current_step();
                if !already_rendered {
                    if let Err(err) = self.render_viewport() {
                        if self.replay.is_some() {
                            self.fail(err);
                        } else {
                            self.error = Some(err);
                        }
                    }
                }
                if was_running && self.failed {
                    ctx.request_repaint();
                }
                if let (Some(viewport), Some(rect)) = (&self.viewport, image_rect) {
                    ui.put(rect, egui::Image::new((viewport.id, rect.size())));
                } else if self.viewport.is_none() {
                    ui.label(window::waiting_label(language));
                }
                wait
            })
            .inner;
        self.save_prompt(ctx, language);
        if self.replay_finished() {
            self.finish_replay(ctx);
        } else if let Some(wait) = wait {
            ctx.request_repaint_after(wait.saturating_sub(now.elapsed()));
        }
    }
}

/// 打开窗口并加载指定场景；`None` 走项目入口。
pub fn run_scene(launch: Launch<'_>, trust: NativePluginTrust<'_>) -> eframe::Result {
    run_window(launch, trust, None, "XGC Player", true, None)
}

pub fn run_game(
    launch: Launch<'_>,
    trust: NativePluginTrust<'_>,
    app: &xgc_asset::game::GameLaunch,
    icon: Option<egui::IconData>,
) -> eframe::Result {
    run_window(launch, trust, None, &app.name, app.diagnostics, icon)
}

pub fn run_replay(
    launch: Launch<'_>,
    state: Replay,
    trust: NativePluginTrust<'_>,
) -> Result<PlayerStats, String> {
    let result = ReplayResult::default();
    let replay = WindowReplay {
        state,
        result: result.clone(),
        started: Instant::now(),
        renders: 0,
    };
    run_window(launch, trust, Some(replay), "XGC Player", true, None)
        .map_err(|err| format!("播放器窗口失败：{err}"))?;
    let replay_result = result.borrow_mut().take();
    replay_result.ok_or_else(|| "窗口在回放结束前关闭".to_string())?
}

fn run_window(
    launch: Launch<'_>,
    trust: NativePluginTrust<'_>,
    replay: Option<WindowReplay>,
    title: &str,
    diagnostics: bool,
    icon: Option<egui::IconData>,
) -> eframe::Result {
    let mut viewport = egui::ViewportBuilder::default().with_inner_size([1280.0, 720.0]);
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    let options = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };
    // 原生设备由 eframe 创建。在这之前交出首批读盘任务，首个回调只接管同一世界。
    let mut app = PlayerApp::new(launch, trust, replay);
    app.diagnostics = diagnostics;
    eframe::run_native(
        title,
        options,
        Box::new(move |cc| {
            cc.egui_ctx.set_visuals(egui::Visuals::dark());
            window::install_fonts(&cc.egui_ctx);
            Ok(Box::new(app))
        }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use xgc_asset::publisher::{generate_key, sign_package, PublisherProof};
    use xgc_store::{save_project, save_world, ProjectContent, ProjectManifest};
    use xgc_world::{Script, Transform, World};

    #[test]
    fn window_uses_only_the_manifest_input_map() {
        let root = std::env::temp_dir().join(format!(
            "xgc_player_manifest_input_{}_{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(root.join("Config")).unwrap();
        std::fs::write(
            root.join("move.lua"),
            "function update(ctx) if action_pressed(ctx, 'Jump') then set_pos(ctx, 2, 0, 0) end end",
        )
        .unwrap();
        std::fs::write(
            root.join("Config/controls.ron"),
            r#"InputMap(actions: {"Jump": [Key(Space)]})"#,
        )
        .unwrap();
        std::fs::write(root.join("input.ron"), "InputMap(actions: {})").unwrap();
        let mut world = World::new();
        let key = world.spawn((
            Transform::default(),
            Script {
                paths: vec!["move.lua".into()],
            },
        ));
        let id = world.entity(key).unwrap();
        save_world(&root.join("scene.json"), &world.world_data()).unwrap();
        let manifest_path = root.join("project.xgc");
        let mut manifest = ProjectManifest {
            format_version: xgc_store::PROJECT_FORMAT_VERSION,
            game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
            native_plugins: Vec::new(),
            next_entity_id: world.next_entity_id().raw(),
            name: "controls".into(),
            scene_catalog: xgc_store::SceneCatalog::from_world_paths("scene.json", ["scene.json"]),
            content: ProjectContent {
                models: "Assets".into(),
                textures: "Assets".into(),
                audio: "Assets".into(),
                shaders: None,
                prefabs: "Assets".into(),
                scripts: "Scripts".into(),
            },
            search_paths: Vec::new(),
            layers: Default::default(),
            input: Some("./Config\\controls.ron".into()),
            render: RenderSettings {
                exposure: 2.25,
                ..Default::default()
            },
            quality: RenderQuality {
                msaa: Some(1),
                shadow_resolution: Some(1024),
                ..Default::default()
            },
        };
        let render_settings = (manifest.render, manifest.quality);
        let play_one_frame = |launch: Launch<'_>| {
            let mut app = PlayerApp::new(launch, NativePluginTrust::default(), None);
            assert!(app.error.is_none(), "{:?}", app.error);
            assert_eq!(app.render_settings, render_settings);
            let ctx = egui::Context::default();
            let _ = ctx.run(
                egui::RawInput {
                    events: vec![egui::Event::Key {
                        key: egui::Key::Space,
                        physical_key: None,
                        pressed: true,
                        repeat: false,
                        modifiers: egui::Modifiers::NONE,
                    }],
                    ..Default::default()
                },
                |ctx| app.input.sample(ctx, None),
            );
            let step = Duration::from_secs_f32(app.runner.as_ref().unwrap().fixed_dt());
            let short_redraw = Duration::from_millis(2);
            app.tick(Duration::ZERO);
            app.tick(short_redraw);
            assert_eq!(app.frames, 0, "重绘频率不能推进固定步");
            app.tick(step - short_redraw);
            assert_eq!(app.frames, 1);
            let world = app.runner.as_ref().unwrap().world();
            world
                .get::<Transform>(world.key(id).unwrap())
                .unwrap()
                .position[0]
        };
        let cooked = root.join("cooked");
        let pack = |manifest: &ProjectManifest| {
            let target = xgc_asset::PackTarget::prepare(&root, &[&manifest_path], &cooked).unwrap();
            let mut catalog = manifest.scene_catalog.clone();
            catalog.files[0].world = xgc_asset::cooked_world_path("scene.json").unwrap();
            xgc_asset::pack_project(
                &target,
                xgc_asset::CookRuntime {
                    game_id: Some(manifest.game_id.clone()),
                    search_paths: manifest.search_paths.clone(),
                    input: manifest.input.clone(),
                    render: manifest.render,
                    quality: manifest.quality,
                    layers: manifest.layers.clone(),
                },
                xgc_asset::CookContent::Playable {
                    next_entity_id: manifest.next_entity_id,
                    scene_catalog: catalog,
                    native_plugins: Vec::new(),
                },
                Default::default(),
                |_, _| Ok(["move.lua".into()].into()),
                |_, _, _| panic!("夹具不引用预制体"),
                |_, path| {
                    xgc_store::save_world_binary(path, &world.world_data())
                        .map_err(|err| err.to_string())
                },
            )
            .unwrap();
        };
        save_project(&manifest_path, &manifest).unwrap();
        assert_eq!(play_one_frame(Launch::new(&root, None, None).unwrap()), 2.0);
        assert_eq!(
            play_one_frame(Launch::new(&manifest_path, None, None).unwrap()),
            2.0
        );
        pack(&manifest);
        assert_eq!(
            play_one_frame(Launch::new(&cooked, None, None).unwrap()),
            2.0
        );

        // 验签后出现同名项目文件不能让窗口重选来源。直接跑输入与固定步，不创建设备。
        let key = root.join("publisher.pk8");
        let signature = root.join("release.sig");
        let public = generate_key(&key).unwrap();
        let signer = sign_package(&cooked, &key, &signature);
        std::fs::remove_file(key).unwrap();
        assert_eq!(signer.unwrap(), public);
        let proof = PublisherProof::read(&public, &signature).unwrap();
        let verified = Launch::new(&cooked, None, Some(&proof)).unwrap();
        let unexpected = cooked.join("project.xgc");
        std::fs::write(&unexpected, "invalid").unwrap();
        assert_eq!(play_one_frame(verified), 2.0);
        std::fs::remove_file(unexpected).unwrap();

        std::fs::copy(root.join("Config/controls.ron"), root.join("input.ron")).unwrap();
        std::fs::remove_file(root.join("Config/controls.ron")).unwrap();
        let missing = PlayerApp::new(
            Launch::new(&root, None, None).unwrap(),
            NativePluginTrust::default(),
            None,
        );
        assert!(missing.error.as_deref().unwrap().contains("项目输入映射"));
        assert!(missing.runner.is_none());

        manifest.input = None;
        save_project(&manifest_path, &manifest).unwrap();
        assert_eq!(play_one_frame(Launch::new(&root, None, None).unwrap()), 0.0);
        pack(&manifest);
        assert_eq!(
            play_one_frame(Launch::new(&cooked, None, None).unwrap()),
            0.0
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
