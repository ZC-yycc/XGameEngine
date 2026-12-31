//! 编辑器、播放器和命令行共用资产装载与脚本步进。

#![deny(unsafe_code)]

mod audio;
#[cfg(windows)]
pub mod build;
pub mod build_progress;
pub mod cells;
mod clock;
mod cooked;
mod plugin_directory;
pub use plugin_directory::plugin_workspace_entry;
mod preferences;
pub use preferences::{binding_labels, Preferences};
pub use xgc_base::Language;
pub mod native;
pub mod prefab;
mod save;
pub use save::SaveTimes;
mod scene;
#[cfg(feature = "window-input")]
pub mod window;
#[cfg(feature = "window-audio")]
mod window_audio;

pub use audio::AUDIO_SAMPLE_RATE;
pub use clock::FixedStepClock;
pub use cooked::{CookedOpenError, CookedSession};
#[cfg(feature = "window-audio")]
pub use window_audio::WindowAudio;
/// 试听只持有自己的设备流，不进入游戏的声部、总线或固定步。
#[cfg(feature = "window-audio")]
pub use xgc_audio::{play_clip, Player as ClipPlayer};
/// 供编辑器复用运行时的文本编译器，不建立挂载，也不执行脚本。
pub use xgc_script::{check_source, ScriptNotice, ScriptPhase};

use std::path::Path;

use audio::AudioStage;

use xgc_asset::{AssetPaths, SearchPaths};
use xgc_render::MeshCache;
use xgc_script::{RawInput as ScriptInput, ScriptRuntime};
use xgc_sim::{apply_root_motion, InputEdge, InputMap, InputState, ParticleSystem, Simulation};
use xgc_store::ProjectSession;
use xgc_world::{Command, HostUiInput, ParticleQuad, RootMotionLibrary, World};

/// 宿主只有在明确知道内容根时才扫描 GUID 目录，避免空白编辑世界扫描工作目录。
pub fn asset_paths(root: Option<&Path>, search_paths: &[String]) -> AssetPaths {
    let catalog = root.and_then(|root| match xgc_asset::scan(root) {
        Ok(catalog) => Some(catalog),
        Err(err) => {
            eprintln!("warning: 资产根 {} 扫描失败（{err}）", root.display());
            None
        }
    });
    AssetPaths::new(
        root.unwrap_or_else(|| Path::new(".")),
        SearchPaths::new(search_paths),
        catalog,
    )
}

/// 读取项目登记的输入。含原生行为的入口在可能执行 DLL 初始化前复用同一校验。
pub fn project_input_map(project: &ProjectSession) -> Result<Option<InputMap>, String> {
    project
        .input_path()
        .map_err(|err| format!("读取项目输入映射失败：{err}"))?
        .as_deref()
        .map(InputMap::load)
        .transpose()
}

/// 按清单中的相对路径读取。截图和运行时共用包内登记及文件摘要校验。
pub fn read_input_map(assets: &AssetPaths, path: Option<&str>) -> Result<Option<InputMap>, String> {
    let Some(path) = path else { return Ok(None) };
    let file = assets
        .resolve_direct(path)
        .map_err(|err| format!("输入映射 {path}：{err}"))?;
    let bytes = assets.read_file(&file)?;
    let text = std::str::from_utf8(&bytes).map_err(|err| format!("输入映射 {path}：{err}"))?;
    InputMap::parse_ron(text)
        .map(Some)
        .map_err(|err| format!("输入映射 {path}：{err}"))
}

pub struct ScriptedRunner {
    simulation: Simulation,
    runtime: ScriptRuntime,
    particles: ParticleSystem,
    root_motion: RootMotionLibrary,
    audio: AudioStage,
    input_state: InputState,
    input_edges: Vec<InputEdge>,
    assets: AssetPaths,
    user_data: Option<xgc_store::UserData>,
    preferences: Preferences,
    game_text: xgc_asset::localization::GameText,
    preferences_error: Option<String>,
    save_errors: Vec<String>,
    writer: save::Writer,
    last_save: Option<Result<SaveTimes, save::Failure>>,
    scenes: Option<scene::SceneSource>,
    scene_generation: u64,
    cells: Option<cells::CellStream>,
    cells_initialized: bool,
    native: Option<Box<native::NativeStage>>,
}

impl ScriptedRunner {
    /// 复用脚本与模型的 GUID 目录，并把预热后的网格缓存交给窗口渲染器。
    pub fn with_assets(world: World, assets: AssetPaths) -> (Self, MeshCache) {
        Self::with_simulation(Simulation::new(world), assets)
    }

    /// 已选定固定步长的预览仍走同一套资产和脚本帧宿主。
    pub fn with_simulation(simulation: Simulation, assets: AssetPaths) -> (Self, MeshCache) {
        let registry = simulation.world().registry();
        let load_registry = registry.clone();
        let prefab_assets = assets.clone();
        let prefabs: std::cell::OnceCell<Result<prefab::ProjectPrefabs, String>> =
            std::cell::OnceCell::new();
        let source = xgc_script::PrefabSource::new(registry, move |input| {
            let prefabs = prefabs
                .get_or_init(|| prefab::ProjectPrefabs::from_assets(&prefab_assets))
                .as_ref()
                .map_err(Clone::clone)?;
            let path = prefabs.path(Path::new(input))?;
            prefabs.load_for_instantiation(&path, &load_registry)
        });
        let runtime = ScriptRuntime::with_prefab_source(assets.clone(), source);
        let mut meshes = MeshCache::with_assets(assets.clone());
        let root_motion = meshes.root_motion_library(simulation.world());
        let audio = AudioStage::new(assets.clone(), simulation.fixed_dt());
        (
            Self {
                simulation,
                runtime,
                particles: ParticleSystem::new(),
                root_motion,
                audio,
                input_state: InputState::default(),
                input_edges: Vec::new(),
                assets,
                user_data: None,
                preferences: Default::default(),
                game_text: Default::default(),
                preferences_error: None,
                save_errors: Vec::new(),
                writer: Default::default(),
                last_save: None,
                scenes: None,
                scene_generation: 0,
                cells: None,
                cells_initialized: false,
                native: None,
            },
            meshes,
        )
    }

    /// 世界与脚本在调度计划的各自阶段执行，根运动和粒子在步末结算。返回零基帧号。
    pub fn step(&mut self) -> Result<u64, String> {
        let frame = self.submit_step()?;
        self.wait_for_save();
        Ok(frame)
    }

    /// 普通步可以和前次写入重叠。交互宿主在下一步前结算可用回执并处理失败。
    pub fn submit_step(&mut self) -> Result<u64, String> {
        // 手动单步没有新的设备采样，不能沿用上个窗口步的按住状态。
        if self.world().host_ui_input().is_some() {
            self.simulation.set_ui_input(HostUiInput::default());
        }
        self.advance()
    }

    /// 窗口边沿只在当前固定步可见。
    pub fn step_with_ui_input(&mut self, input: HostUiInput) -> Result<u64, String> {
        self.simulation.set_ui_input(input);
        let frame = self.advance()?;
        self.wait_for_save();
        Ok(frame)
    }

    fn advance(&mut self) -> Result<u64, String> {
        // 手动调用者即使不主动结算，也不能无限堆积快照。
        if self.save_queue_full() {
            self.wait_for_save();
            if self.last_save_succeeded() == Some(false) {
                return Err("上一步存档失败，请先检查保存结果".into());
            }
        }
        self.prepare_streaming()?;
        self.save_errors.clear();
        self.last_save = None;
        let dt = self.simulation.fixed_dt();
        let mut native_error = None;
        let frame = self
            .simulation
            .advance_with(Vec::new(), |world| {
                self.runtime.run_frame(world, dt);
                if let Some(native) = &mut self.native {
                    if !self.runtime.has_frame_error() {
                        native_error = native.run(world, dt).err();
                    }
                }
            })
            .map_err(|err| {
                self.audio.clear_samples();
                self.runtime.discard_save_requests();
                format!("运行失败：{err:?}")
            })?;
        if let Some(err) = self.runtime.take_error().or(native_error) {
            self.runtime.take_scene_request();
            self.runtime.take_particle_bursts();
            self.runtime.discard_save_requests();
            self.audio.clear_samples();
            return Err(format!("第 {} 帧运行失败：{err}", frame + 1));
        }
        apply_root_motion(self.simulation.world_mut(), dt, &self.root_motion);
        for (entity, count) in self.runtime.take_particle_bursts() {
            self.particles.request_burst(entity, count);
        }
        self.particles.update(dt, self.simulation.world());
        self.audio.update(
            &mut self.runtime,
            self.simulation.world(),
            self.preferences.volume,
        );
        self.apply_frame_end_requests()?;
        Ok(frame)
    }

    /// 固定步之间切换世界原点。调用方随后提交的局部坐标必须使用新参考系。
    pub fn rebase(&mut self, next: xgc_world::WorldCell) -> [f32; 3] {
        let shift = self.simulation.rebase(next);
        if let Some(cells) = &mut self.cells {
            if cells.align_reference(next, self.simulation.world_mut()) {
                self.simulation.restore_body_queries();
            }
        }
        self.translate_stages(shift);
        shift
    }

    fn translate_stages(&mut self, shift: [f32; 3]) {
        if shift != [0.; 3] {
            self.particles.translate_origin(shift);
            self.audio.translate_origin(shift);
        }
    }

    /// 在步间提交命令；挂载事件由下一次固定步处理，不在命令事务内运行插件。
    pub fn apply_commands(&mut self, commands: Vec<Command>) -> Result<(), String> {
        let world = self.simulation.world_mut();
        let plan = world.plan(commands);
        world
            .apply(&plan)
            .map(|_| ())
            .map_err(|errors| format!("命令应用失败：{errors:?}"))
    }

    pub fn world(&self) -> &World {
        self.simulation.world()
    }

    /// 物理诊断只查询刚执行的后端，不推进固定步或脚本。
    pub fn collision_sample(&self, entity: xgc_base::EntityId) -> Option<xgc_sim::CollisionSample> {
        self.simulation.collision_sample(entity)
    }

    pub fn fixed_dt(&self) -> f32 {
        self.simulation.fixed_dt()
    }

    pub fn set_parallel_threads(&mut self, threads: usize) {
        self.simulation.set_parallel_threads(threads);
    }

    pub fn script_count(&self) -> usize {
        self.runtime.script_count()
    }

    pub fn enable_script_notices(&mut self) {
        self.runtime.enable_script_notices();
    }

    pub fn drain_script_notices(&mut self) -> impl Iterator<Item = ScriptNotice> + '_ {
        self.runtime.drain_script_notices()
    }

    /// 编辑器在运行步之间检查已挂载的脚本，模拟帧本身不轮询磁盘。
    pub fn poll_script_reload(&mut self) -> Result<usize, String> {
        self.runtime.poll_reload()
    }

    /// 无窗口输入可在零个或多个固定步之间提交状态快照。
    pub fn apply_input(&mut self, map: &InputMap, state: &InputState) {
        self.input_edges.clear();
        if self.input_state != *state {
            state.append_edges_since(&self.input_state, &mut self.input_edges);
            self.input_state.clone_from(state);
        }
        self.runtime.set_raw_input(Self::raw_input(
            state,
            &self.input_edges,
            ([0.0; 2], [0.0; 2], [0.0; 2]),
        ));
        Self::apply_mapped_input(&mut self.runtime, map, state, &self.input_edges);
    }

    /// 只在即将执行一个固定步时取输入，边沿与 HUD 事件共享消费边界。
    #[cfg(feature = "window-input")]
    pub fn step_window(
        &mut self,
        map: Option<&InputMap>,
        input: &mut window::WindowInput,
    ) -> Result<u64, String> {
        let frame = self.submit_window_step(map, input)?;
        self.wait_for_save();
        Ok(frame)
    }

    /// 实时窗口可将同一固定步的渲染与落盘重叠，输入仍只消费一次。
    #[cfg(feature = "window-input")]
    pub fn submit_window_step(
        &mut self,
        map: Option<&InputMap>,
        input: &mut window::WindowInput,
    ) -> Result<u64, String> {
        if let Some(map) = map {
            Self::apply_mapped_input(
                &mut self.runtime,
                map,
                input.gameplay(),
                input.gameplay_edges(),
            );
        }
        let pointer = input.take_script_pointer();
        self.runtime.set_raw_input(Self::raw_input(
            input.gameplay(),
            input.gameplay_edges(),
            pointer,
        ));
        input.discard_gameplay_edges();
        self.simulation.set_ui_input(input.take_ui_input());
        self.advance()
    }

    pub fn discard_action_edges(&mut self) {
        self.runtime.discard_action_edges();
    }

    pub fn clear_input(&mut self) {
        self.runtime.clear_actions();
        self.runtime.clear_axes();
        self.runtime.clear_raw_input();
        self.input_state = InputState::default();
        self.input_edges.clear();
    }

    fn apply_mapped_input(
        runtime: &mut ScriptRuntime,
        map: &InputMap,
        state: &InputState,
        edges: &[InputEdge],
    ) {
        for name in map.actions.keys() {
            let action = map.action_input(name, state, edges);
            runtime.set_action_input(name, action.down, action.pressed, action.released);
        }
        for name in map.axes.keys() {
            runtime.set_axis(name, map.axis_value(name, state));
        }
    }

    fn raw_input(
        state: &InputState,
        edges: &[InputEdge],
        pointer: ([f32; 2], [f32; 2], [f32; 2]),
    ) -> ScriptInput {
        let keys = state.keys.iter().map(|key| format!("{key:?}")).collect();
        let key_presses = edges
            .iter()
            .filter_map(|edge| match edge {
                InputEdge::Key {
                    code,
                    pressed: true,
                    ..
                } => Some(format!("{code:?}")),
                _ => None,
            })
            .collect();
        let mouse_buttons = state
            .mouse
            .iter()
            .map(|button| format!("{button:?}"))
            .collect();
        let mouse_presses = edges
            .iter()
            .filter_map(|edge| match edge {
                InputEdge::Mouse {
                    button,
                    pressed: true,
                } => Some(format!("{button:?}")),
                _ => None,
            })
            .collect();
        ScriptInput {
            keys,
            key_presses,
            mouse_buttons,
            mouse_presses,
            mouse_pos: pointer.0,
            mouse_delta: pointer.1,
            scroll: pointer.2,
            pads: Vec::new(),
            touches: Vec::new(),
        }
    }

    pub fn particle_quads(&self) -> &[ParticleQuad] {
        self.particles.quads()
    }

    /// 最近一次固定步的单声道 PCM，采样率为 [`AUDIO_SAMPLE_RATE`]。
    pub fn audio_samples(&self) -> &[f32] {
        self.audio.samples()
    }

    /// 结束当前世界的原生挂载，读取最后的活状态。DLL 句柄仍留在进程内。
    pub fn retire_native_behaviors(&mut self) {
        if let Some(mut native) = self.native.take() {
            native.retire_world(self.simulation.world());
        }
    }

    pub fn into_parts(mut self) -> (World, Vec<ParticleQuad>) {
        self.retire_native_behaviors();
        (
            self.simulation.into_world(),
            self.particles.quads().to_vec(),
        )
    }
}
