//! 原生播放器。模拟、输入和暂停状态独立于设备生命周期。
use std::time::{Duration, Instant};
use winit::window::Icon;
use xgc_host::window::{self, WindowInput};
use xgc_host::{FixedStepClock, ScriptedRunner, WindowAudio};
use xgc_render::{RenderQuality, RenderSettings, Renderer};
use xgc_sim::InputMap;

use crate::{player_stats, replay::Replay, Launch, NativePluginTrust, PlayerStats, PlayingScene};

#[cfg(test)]
mod localized_hud;
#[cfg(test)]
mod playable_input;
#[cfg(test)]
mod settings_tests;

mod display;
mod menu;
use menu::Menu;

struct WindowReplay {
    state: Replay,
    started: Instant,
    renders: u64,
}

struct PlayerApp {
    diagnostics: bool,
    menu: Menu,
    runner: Option<ScriptedRunner>,
    clock: Option<FixedStepClock>,
    last_update: Option<Instant>,
    failed: bool,
    renderer: Option<Renderer>,
    render_settings: (RenderSettings, RenderQuality),
    input_map: Option<InputMap>,
    settings: xgc_host::window::SettingsMenu,
    saved_at: Option<Instant>,
    #[cfg(all(test, windows))]
    save_samples: Vec<xgc_host::SaveTimes>,
    retry_failed: bool,
    quit_after_save: bool,
    project_quality: RenderQuality,
    input: WindowInput,
    audio: WindowAudio,
    quality_changed: bool,
    error: Option<String>,
    pending_steps: u32,
    frames: u64,
    replay: Option<WindowReplay>,
}

impl PlayerApp {
    fn new(launch: Launch<'_>, trust: NativePluginTrust<'_>, replay: Option<WindowReplay>) -> Self {
        let mut app = Self {
            diagnostics: true,
            menu: Menu::default(),
            runner: None,
            clock: None,
            last_update: None,
            failed: false,
            renderer: None,
            render_settings: Default::default(),
            input_map: None,
            settings: Default::default(),
            saved_at: None,
            #[cfg(all(test, windows))]
            save_samples: Vec::new(),
            retry_failed: false,
            quit_after_save: false,
            project_quality: Default::default(),
            input: WindowInput::default(),
            audio: WindowAudio::default(),
            quality_changed: true,
            error: None,
            pending_steps: 0,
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
            threads,
        } = loaded.runner(trust, true, scope)?;
        self.render_settings = loaded.source.render_settings();
        self.project_quality = self.render_settings.1;
        self.render_settings.1 = runner.preferences().render_quality(self.project_quality);
        self.settings = xgc_host::window::SettingsMenu::new(&runner, &mut input);
        self.input_map = input;
        let mut renderer = Renderer::for_game(meshes, runner.world(), self.render_settings);
        renderer.set_parallel_threads(threads)?;
        self.renderer = Some(renderer);
        self.clock = Some(FixedStepClock::new(runner.fixed_dt()));
        self.runner = Some(runner);
        Ok(())
    }

    fn step(&mut self) -> Result<bool, String> {
        let Some(runner) = self.runner.as_mut() else {
            return Ok(false);
        };
        if let Some(replay) = &mut self.replay {
            replay.state.feed(self.frames + 1, &mut self.input);
        }
        let generation = runner.scene_generation();
        let pending = runner.save_pending();
        runner.submit_window_step(self.input_map.as_ref(), &mut self.input)?;
        let submitted = if pending {
            runner.save_queue_full()
        } else {
            runner.save_pending()
        };
        self.frames += 1;
        if runner.scene_generation() != generation {
            self.audio.clear();
            if let Some(renderer) = &mut self.renderer {
                renderer.reset_taa_history();
            }
        }
        self.audio.submit(runner.audio_samples());
        if let Some(replay) = &mut self.replay {
            runner.wait_for_save();
            replay.state.record(self.frames, runner)?;
        } else if runner.save_pending() {
            // 不能用上一次成功提示代替正在进行的保存。
            self.saved_at = None;
        } else {
            self.apply_save_result();
        }
        Ok(submitted)
    }

    fn settle_save(&mut self, wait: bool) {
        let Some(runner) = self.runner.as_mut().filter(|r| r.save_pending()) else {
            return;
        };
        while runner.settle_next_save(wait) {
            #[cfg(all(test, windows))]
            if let Some(times) = runner.last_save_times() {
                self.save_samples.push(times);
            }
        }
        if runner.save_pending() {
            return;
        }
        self.apply_save_result();
    }

    fn apply_save_result(&mut self) {
        let Some(runner) = &mut self.runner else {
            return;
        };
        if let Some(saved) = runner.last_save_succeeded() {
            self.saved_at = saved.then(Instant::now);
            if !saved {
                self.retry_failed = false;
                self.pending_steps = 0;
                self.last_update = None;
                self.audio.clear();
                runner.clear_input();
                self.input.lose_focus();
                self.menu.reset();
            }
        }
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

    fn can_close(&mut self) -> bool {
        self.settle_save(true);
        if !self.awaiting_save_choice() {
            return true;
        }
        self.quit_after_save = true;
        self.menu.reset();
        false
    }

    fn should_exit(&self) -> bool {
        self.quit_after_save && !self.awaiting_save_choice()
    }

    fn tick(&mut self, elapsed: Duration) -> Option<Duration> {
        self.settle_save(false);
        if self.awaiting_save_choice() || self.settings.is_open() || self.should_exit() {
            self.last_update = None;
            return None;
        }
        let clock = self.clock.as_mut().filter(|_| !self.failed)?;
        let (steps, wait) = clock.advance(elapsed);
        self.pending_steps = (self.pending_steps + steps).min(4);
        while self.pending_steps > 0 {
            // 有一份快照在途时，普通模拟照常推进。队列满时才保留追帧额度和输入。
            if self
                .runner
                .as_ref()
                .is_some_and(ScriptedRunner::save_queue_full)
            {
                return Some(wait);
            }
            self.pending_steps -= 1;
            let submitted = match self.step() {
                Ok(value) => value,
                Err(err) => {
                    self.fail(err);
                    return None;
                }
            };
            // 先把指定步呈现并取证。追帧跨过多个截图点时，剩余步留到下次绘制。
            if self.awaiting_save_choice() || self.replay_finished() {
                self.pending_steps = 0;
                return None;
            }
            if submitted
                || self
                    .replay
                    .as_ref()
                    .is_some_and(|r| r.state.captures(self.frames))
            {
                return Some(if self.pending_steps == 0 {
                    wait
                } else {
                    Duration::ZERO
                });
            }
        }
        Some(wait)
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
}

pub fn run_scene(launch: Launch<'_>, trust: NativePluginTrust<'_>) -> Result<(), String> {
    display::open(&mut PlayerApp::new(launch, trust, None), "XGC Player", None)
}

pub fn run_game(
    launch: Launch<'_>,
    trust: NativePluginTrust<'_>,
    app: &xgc_asset::game::GameLaunch,
    icon: Option<Icon>,
) -> Result<(), String> {
    let mut player = PlayerApp::new(launch, trust, None);
    player.diagnostics = app.diagnostics;
    display::open(&mut player, &app.name, icon)
}

pub fn run_replay(
    launch: Launch<'_>,
    state: Replay,
    trust: NativePluginTrust<'_>,
) -> Result<PlayerStats, String> {
    let replay = WindowReplay {
        state,
        started: Instant::now(),
        renders: 0,
    };
    let mut player = PlayerApp::new(launch, trust, Some(replay));
    player.diagnostics = false;
    display::open(&mut player, "XGC Player", None)?;
    if !player.replay_finished() {
        return Err("窗口在回放结束前关闭".into());
    }
    let replay = player.replay.take().unwrap();
    replay.state.finish()?;
    let runner = player.runner.as_ref().ok_or("窗口没有运行世界")?;
    eprintln!(
        "replay window: elapsed_s={:.3} renders={} audio_active={}",
        replay.started.elapsed().as_secs_f64(),
        replay.renders,
        player.audio.is_active()
    );
    Ok(player_stats(runner, player.frames))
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
            app.hardware_key(winit::keyboard::KeyCode::Space, true, false);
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
                    shaders: manifest.content.shaders.clone(),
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
                |_, _, _| Ok(["move.lua".into()].into()),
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
