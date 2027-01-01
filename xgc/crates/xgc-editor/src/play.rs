//! 编辑器的 Play 会话与固定步进。

use std::path::Path;
use std::time::{Duration, Instant};

use xgc_host::{asset_paths, project_input_map, FixedStepClock, ScriptedRunner};
use xgc_host::{native::NativePluginTrust, window::WindowInput};
use xgc_sim::{FrameRecord, InputMap, InputState};
use xgc_world::{PhysicsBody, Transform, World};

use crate::{
    play_log::{Kind, PlayLog},
    EditorState, PlaySession,
};

/// 真实时间属于当前试玩会话。窗口只采集输入，视口重绘不另起时钟。
#[derive(Debug, PartialEq, Eq)]
pub enum PlayFrame {
    Stopped,
    Paused,
    First,
    Elapsed(Duration),
    Late,
}

impl EditorState {
    /// 暂停、停止和恢复可能发生在两帧之间，不能依靠某次重绘来清除旧时间。
    pub fn begin_play_frame(&mut self, now: Instant) -> PlayFrame {
        let Some(session) = &mut self.play else {
            return PlayFrame::Stopped;
        };
        if session.paused {
            return PlayFrame::Paused;
        }
        let Some(previous) = session.last_frame else {
            session.last_frame = Some(now);
            return PlayFrame::First;
        };
        let Some(elapsed) = now.checked_duration_since(previous) else {
            return PlayFrame::Late;
        };
        session.last_frame = Some(now);
        PlayFrame::Elapsed(elapsed)
    }

    pub(crate) fn asset_root(&self) -> Option<&Path> {
        self.project_root().or_else(|| {
            self.path().and_then(Path::parent).map(|parent| {
                if parent.as_os_str().is_empty() {
                    Path::new(".")
                } else {
                    parent
                }
            })
        })
    }

    pub fn asset_paths(&self) -> xgc_asset::AssetPaths {
        let search_paths = self.project.as_ref().map_or(&[][..], |project| {
            project.manifest().search_paths.as_slice()
        });
        asset_paths(self.asset_root(), search_paths)
    }

    /// 画布只取工程声明的键名。Play 还会在宿主中叠加本地用户设置。
    pub(crate) fn authored_input_map(&self) -> Result<Option<InputMap>, String> {
        if let Some(project) = &self.project {
            return project_input_map(project);
        }
        let path = self
            .asset_root()
            .unwrap_or_else(|| Path::new("."))
            .join("input.ron");
        if path
            .try_exists()
            .map_err(|err| format!("{}   Cannot read input mapping. {err}", path.display()))?
        {
            Ok(Some(InputMap::load(&path)?))
        } else {
            Ok(None)
        }
    }

    pub fn play(&mut self, trust: NativePluginTrust<'_>) -> Result<(), String> {
        self.ensure_can_leave()?;
        if self.is_playing() {
            return Ok(());
        }
        self.play_log = PlayLog {
            scene: self.diagnostic_scene().to_owned(),
            ..Default::default()
        };
        let result = self.begin_play(trust);
        if let Err(err) = &result {
            if self.play_log.entries.is_empty() {
                self.play_log.failure(Kind::Startup, err);
            }
        }
        result
    }

    fn begin_play(&mut self, trust: NativePluginTrust<'_>) -> Result<(), String> {
        // 例如负半径的圆柱会在后端构造时触发断言。只拦截本场景实际要建的形状。
        let mut invalid = None;
        self.world.for_each::<PhysicsBody>(|key, body| {
            if invalid.is_none() && self.world.has::<Transform>(key) {
                if let (Some(id), Err(reason)) =
                    (self.world.entity(key), body.validate_dimensions())
                {
                    invalid = Some(format!("#{id} physics.body {reason}"));
                }
            }
        });
        if let Some(error) = invalid {
            return Err(error);
        }
        let declarations = self.project.as_ref().map_or(&[][..], |project| {
            project.manifest().native_plugins.as_slice()
        });
        // 另存的独立世界仍可借用资产根，但不能继承登记场景的执行入口。
        if self.scene.is_none() && !declarations.is_empty() {
            let err = "Unregistered scenes cannot run native plugins in Play";
            self.play_log
                .blocked(self.project.as_ref(), &[], err.into());
            return Err(err.into());
        }
        crate::play_log::plugins::startup(trust, declarations).map_err(|denial| {
            self.play_log
                .blocked(self.project.as_ref(), &denial.missing, denial.reason);
            format!("Native plugin trust check failed in Play. {}", denial.raw)
        })?;
        self.check_scene_binding(None)?;
        let input = self.authored_input_map()?;

        let mut world = self.project.as_ref().map_or_else(World::new, |project| {
            project.project_components().create_world()
        });
        world
            .restore_world_data(&self.world.world_data())
            .map_err(|err| format!("Cannot enter Play. {err}"))?;
        if let Some(project) = &self.project {
            world.set_collision_layers(&project.manifest().layers);
        }
        let assets = self.asset_paths();
        let (mut runner, _) = ScriptedRunner::with_assets(world, assets.clone());
        runner.set_user_data(xgc_store::UserData::local(
            xgc_store::DataScope::Preview,
            self.project.as_ref().map(|p| &p.manifest().game_id),
            self.path().unwrap_or(assets.root()),
        ));
        runner
            .load_game_text(input.as_ref())
            .inspect_err(|err| self.play_log.failure(Kind::Runtime, err))?;
        if let (Some(project), Some(world_path)) = (&self.project, &self.scene) {
            let manifest = project.manifest();
            let catalog = &manifest.scene_catalog;
            let scene = if world_path == project.entry_scene() {
                &catalog.entry_scene
            } else {
                &catalog
                    .find_world(world_path)
                    .ok_or_else(|| format!("Scene not registered  {world_path}"))?
                    .scene
            };
            let session = project.clone();
            let errors = self.play_log.scene_errors.clone();
            runner.set_scene_source(
                catalog.clone(),
                scene.clone(),
                manifest.next_entity_id,
                move |file| {
                    let record = |reason: &str| {
                        errors
                            .borrow_mut()
                            .push(format!("Cannot load scene '{}'. {reason}", file.scene));
                    };
                    crate::scene_ops::project::check_world_bindings(
                        &session,
                        [file.world.as_str()],
                    )
                    .inspect_err(|reason| record(reason))?;
                    session.load_scene(&file.world).map_err(|err| {
                        record("Check the scene file and its contents.");
                        err.to_string()
                    })
                },
            );
            // 直到输入、草稿及场景源都可用，才用当前磁盘文件复核授权并装载 DLL。
            trust
                .attach_project(&mut runner, project)
                .map_err(|err| format!("Editor Play：{err}"))
                .inspect_err(|err| {
                    let reason = match project.ensure_native_plugins_unchanged() {
                        Err(_) => crate::play_log::plugins::file_failure(project, err),
                        Ok(()) => {
                            "Library load or initialization failed. Check dependencies and ABI."
                                .into()
                        }
                    };
                    self.play_log.blocked(Some(project), &[], reason);
                })?;
        }
        runner.enable_script_notices();
        if let Some(error) = runner.preferences_error() {
            self.play_log.failure(Kind::Runtime, error);
        }
        let mut input = input;
        // 试玩仅消费现有映射，与 HUD 显示一致。设置交互由游戏内的 UI 负责。
        if let Some(map) = &mut input {
            runner.preferences().apply_bindings(map);
        }
        self.play_log.check_resources(runner.world(), &assets);
        self.invalidate_previews();
        self.placement.interrupt();
        self.leave.interrupt();
        self.project_copy = None;
        self.views.interrupt_navigation();
        self.resource_picker = None;
        self.reference_return = None;
        self.play = Some(PlaySession {
            last_frame: None,
            next_script_scan: None,
            inspector_pin: None,
            assets,
            selected: self.selected,
            clock: FixedStepClock::new(runner.fixed_dt()),
            runner,
            input,
            paused: false,
            scene_stepped: false,
        });
        Ok(())
    }

    /// 每次重写全部动作和轴，松开按键后的 false / 0 也要送给脚本。
    pub fn apply_input(&mut self, state: &InputState) {
        let Some(session) = &mut self.play else {
            return;
        };
        let Some(map) = &session.input else {
            return;
        };
        session.runner.apply_input(map, state);
    }

    pub fn input_map(&self) -> Option<&InputMap> {
        self.play
            .as_ref()
            .and_then(|session| session.input.as_ref())
    }

    pub fn script_entity_count(&self) -> usize {
        self.play
            .as_ref()
            .map_or(0, |session| session.runner.script_count())
    }

    /// 在两次步进之间轮询。暂停时仍响应保存，在下一次单步前就能看到重载结果。
    pub fn scan_play_scripts(&mut self, now: Instant) -> Option<(Duration, Option<String>)> {
        const INTERVAL: Duration = Duration::from_secs(1);
        let next = self
            .play
            .as_mut()?
            .next_script_scan
            .get_or_insert(now + INTERVAL);
        if now < *next {
            return Some((*next - now, None));
        }
        *next = now + INTERVAL;
        let message = match self.poll_script_reload() {
            Ok(0) => None,
            Ok(count) => Some(format!("Reloaded {count} script instances")),
            Err(err) => Some(format!(
                "Script reload failed. {}",
                self.play_log.feedback(err)
            )),
        };
        Some((INTERVAL, message))
    }

    pub fn poll_script_reload(&mut self) -> Result<usize, String> {
        match &mut self.play {
            Some(session) => {
                let result = session.runner.poll_script_reload();
                self.play_log.collect(session, &result);
                result
            }
            None => Ok(0),
        }
    }

    pub fn is_paused(&self) -> bool {
        self.play.as_ref().is_some_and(|session| session.paused)
    }

    pub fn pause(&mut self) {
        if let Some(session) = &mut self.play {
            session.paused = true;
            session.last_frame = None;
            session.clock.reset();
            session.runner.discard_action_edges();
        }
    }

    pub fn resume(&mut self) {
        if let Some(session) = self.play.as_mut().filter(|session| session.paused) {
            session.runner.discard_action_edges();
            session.paused = false;
        }
    }

    /// 按经过的真实时间运行固定步，返回下一步前的重绘等待时间。
    pub fn advance_play(&mut self, elapsed: Duration) -> Result<Option<Duration>, String> {
        self.advance_play_with_io(elapsed, None, |_, _| {})
    }

    pub fn play_scene_generation(&self) -> Option<u64> {
        self.play
            .as_ref()
            .map(|session| session.runner.scene_generation())
    }

    pub fn advance_play_with_io(
        &mut self,
        elapsed: Duration,
        mut input: Option<&mut WindowInput>,
        mut audio: impl FnMut(&[f32], bool),
    ) -> Result<Option<Duration>, String> {
        let Some(session) = self.play.as_mut().filter(|session| !session.paused) else {
            return Ok(None);
        };
        let (steps, wait) = session.clock.advance(elapsed);
        for _ in 0..steps {
            let generation = session.runner.scene_generation();
            let result = match input.as_deref_mut() {
                Some(input) => session.runner.step_window(session.input.as_ref(), input),
                None => session.runner.step(),
            };
            let switched = session.after_step(
                generation,
                &result,
                &mut self.play_log,
                self.project.as_ref(),
            );
            if let Err(err) = result {
                self.pause();
                return Err(err);
            }
            audio(session.runner.audio_samples(), switched);
        }
        Ok(Some(wait))
    }

    pub fn step(&mut self) -> Result<Option<FrameRecord>, String> {
        self.step_at(xgc_sim::DEFAULT_UI_VIEWPORT)
    }

    pub fn step_at(&mut self, size: [u32; 2]) -> Result<Option<FrameRecord>, String> {
        let Some(session) = self.play.as_mut().filter(|session| session.paused) else {
            return Ok(None);
        };
        if session.runner.world().host_ui_input().is_some() {
            session.runner.clear_input();
        }
        session.runner.discard_action_edges();
        let generation = session.runner.scene_generation();
        let result = if size == xgc_sim::DEFAULT_UI_VIEWPORT {
            session.runner.step()
        } else {
            session.runner.step_with_ui_input(xgc_world::HostUiInput {
                viewport: Some(size),
                ..Default::default()
            })
        };
        session.after_step(
            generation,
            &result,
            &mut self.play_log,
            self.project.as_ref(),
        );
        let frame = result?;
        let world = session.runner.world();
        Ok(Some(FrameRecord {
            frame,
            revision: world.revision(),
            state_hash: world.state_hash(),
            entities: world.len(),
        }))
    }

    /// 编辑世界、选择和历史一直留在编辑态，退出只丢弃播放副本。
    pub fn stop(&mut self) {
        if self.play.take().is_some() {
            self.resource_picker = None;
            self.reference_return = None;
        }
    }
}

impl PlaySession {
    fn after_step(
        &mut self,
        generation: u64,
        result: &Result<u64, String>,
        log: &mut PlayLog,
        project: Option<&xgc_store::ProjectSession>,
    ) -> bool {
        // 切场卸载错误仍属于来源场景。先记本步，再切换后续记录的场景名。
        log.step = result.as_ref().map_or(log.step + 1, |frame| frame + 1);
        log.collect(self, result);
        let switched = self.runner.scene_generation() != generation;
        // 换场发生在步末。新场景的派生值还没经过自身系统，不能用会话总步数判定。
        self.scene_stepped = !switched && result.is_ok();
        if self.scene_stepped {
            log.observe(self.runner.world());
        } else {
            log.recent = None;
        }
        if switched {
            log.generation = self.runner.scene_generation();
            self.selected = None;
            self.inspector_pin = None;
            if let (Some(project), Some(name)) = (project, self.runner.current_scene()) {
                log.scene = project
                    .manifest()
                    .scene_catalog
                    .find_scene(&name)
                    .ok()
                    .flatten()
                    .map_or_else(|| name.to_string(), |scene| scene.world.clone());
            }
            log.check_resources(self.runner.world(), &self.assets);
        }
        switched
    }
}

impl Drop for PlaySession {
    fn drop(&mut self) {
        // Stop 和关窗都用播放世界的最后状态收尾，从不触及编辑草稿。
        self.runner.retire_native_behaviors();
    }
}

#[cfg(all(test, windows))]
pub(crate) mod native_tests;
#[cfg(test)]
mod scene_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use xgc_host::AUDIO_SAMPLE_RATE;
    use xgc_world::Script;

    #[test]
    fn frame_clock_views_share_one_fixed_step_and_one_audio_delivery() {
        let mut state = EditorState::new(World::new());
        let base = Instant::now();
        let dt = Duration::from_secs_f32(1. / 60.);
        assert_eq!(state.begin_play_frame(base), PlayFrame::Stopped);
        state.play(Default::default()).unwrap();
        assert_eq!(state.begin_play_frame(base), PlayFrame::First);
        let mut emitted = 0;
        for now in [base + dt / 2, base + dt, base + dt, base, base + dt * 3] {
            match state.begin_play_frame(now) {
                PlayFrame::Elapsed(delta) => {
                    state
                        .advance_play_with_io(delta, None, |_, _| emitted += 1)
                        .unwrap();
                }
                PlayFrame::Late => assert_eq!(now, base),
                other => panic!("{other:?}"),
            }
        }
        assert_eq!((state.play_log.step, emitted), (3, 3));
        state.pause();
        assert_eq!(state.begin_play_frame(base + dt * 4), PlayFrame::Paused);
        assert!(state.step().unwrap().is_some());
        state.resume();
        assert_eq!(state.begin_play_frame(base + dt * 20), PlayFrame::First);
        assert_eq!(state.play_log.step, 4);
        state.stop();
        state.play(Default::default()).unwrap();
        assert_eq!(state.begin_play_frame(base + dt * 40), PlayFrame::First);
        assert_eq!(state.play_log.step, 0);
    }

    #[test]
    fn submitting_audio_delivers_each_catch_up_step_in_order() {
        let scratch = crate::scratch::Scratch::new();
        let root = &scratch.0;
        let wave = root.join("tone.wav");
        xgc_sim::write_wav_mono(&wave, AUDIO_SAMPLE_RATE, &[0.5; 2400]).unwrap();
        let sample = xgc_sim::load_wav(&wave).unwrap().samples[0];
        std::fs::write(
            root.join("tone.lua"),
            r#"
            local frame = 0
            function start(ctx) play_sound(ctx, 'tone.wav', 1, 1) end
            function update(ctx)
                frame = frame + 1
                set_master_volume(ctx, frame * 0.25)
            end
            "#,
        )
        .unwrap();
        let mut world = World::new();
        world.spawn((Script {
            paths: vec!["tone.lua".into()],
        },));
        let path = root.join("scene.json");
        xgc_store::save_world(&path, &world.world_data()).unwrap();
        let mut editor = EditorState::open(&path).unwrap();
        editor.play(Default::default()).unwrap();

        let mut blocks = Vec::new();
        let dt = Duration::from_secs_f32(1.0 / 60.0);
        editor
            .advance_play_with_io(dt * 3, None, |pcm, switched| {
                assert!(!switched);
                blocks.push((pcm.len(), pcm[0]));
            })
            .unwrap();
        assert_eq!(blocks, [0.25, 0.5, 0.75].map(|gain| (800, sample * gain)));
        editor.pause();
        assert_eq!(
            editor.advance_play_with_io(dt, None, |_, _| panic!("暂停不能输出新块")),
            Ok(None)
        );
        editor.stop();
    }
}
