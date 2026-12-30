//! 按固定步回放有序键盘和指针边沿，记录场景、世界和混音的逐步证据。

mod report;

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use xgc_host::window::{
    report::{Mode, Report, HEADER},
    Recording,
};
use xgc_host::{window::WindowInput, ScriptedRunner};
use xgc_render::GpuContext;
use xgc_world::{Name, UiElement};

use crate::{
    run_headless_steps, view::SceneView, Launch, NativePluginTrust, PlayerStats, PlayingScene,
};

pub struct Replay {
    report: Report,
    attempted: u64,
    recording: Recording,
    next_edge: usize,
    out: PathBuf,
    captures: Vec<u64>,
    trace: BufWriter<File>,
    poses: report::Poses,
}

impl Replay {
    /// 先校验输入和截图步，再创建一份独立证据目录。
    pub fn open(
        input: &Path,
        out: &Path,
        frames: Option<u64>,
        mut captures: Vec<u64>,
    ) -> Result<Self, String> {
        let recording = fs::read_to_string(input)
            .map_err(|err| err.to_string())
            .and_then(|text| Recording::parse(&text))
            .map_err(|err| format!("读取回放 {} 失败：{err}", input.display()))?;
        if frames.is_some_and(|frames| frames != recording.frames()) {
            return Err(format!("无头帧数须与回放的 {} 步相等", recording.frames()));
        }
        if captures
            .iter()
            .any(|&step| step == 0 || step > recording.frames())
        {
            return Err(format!("截图步须在 1 到 {} 之间", recording.frames()));
        }
        captures.sort_unstable();
        captures.dedup();
        fs::create_dir(out).map_err(|err| format!("创建回放目录 {} 失败：{err}", out.display()))?;
        let mode = if frames.is_none() {
            Mode::Window
        } else if captures.is_empty() {
            Mode::Cpu
        } else {
            Mode::Offscreen
        };
        let report = report::start(
            out,
            recording.frames(),
            mode,
            recording.through(recording.frames()).unwrap(),
        )?;
        let mut trace =
            BufWriter::new(File::create_new(out.join("trace.txt")).map_err(trace_error)?);
        writeln!(trace, "{HEADER}").map_err(trace_error)?;
        Ok(Self {
            report,
            attempted: 0,
            recording,
            next_edge: 0,
            out: out.to_path_buf(),
            poses: report::Poses::open(out)?,
            captures,
            trace,
        })
    }

    pub(crate) fn frames(&self) -> u64 {
        self.recording.frames()
    }

    pub(crate) fn viewport(&self) -> [u32; 2] {
        self.recording.viewport()
    }

    /// 两个入口在首步之前设置同一语言和坐标系，不读取玩家配置。
    pub(crate) fn configure(
        &mut self,
        runner: &mut ScriptedRunner,
        input: &mut WindowInput,
    ) -> Result<(), String> {
        runner.enable_script_notices();
        self.report.initial = Some(runner.world().state_hash());
        if let Some(lang) = self.recording.language() {
            runner.set_replay_language(lang)?;
        }
        input.resize(self.viewport());
        Ok(())
    }

    pub(crate) fn feed(&mut self, step: u64, input: &mut WindowInput) {
        self.attempted = step;
        self.recording.feed(step, &mut self.next_edge, input);
    }

    pub(crate) fn record(&mut self, step: u64, runner: &mut ScriptedRunner) -> Result<(), String> {
        self.observe(step, runner);
        let world = runner.world();
        self.poses.record(world)?;
        let pcm = runner.audio_samples();
        let mut pcm_hash = 0xcbf2_9ce4_8422_2325_u64;
        let mut nonzero = 0;
        for &sample in pcm {
            pcm_hash = (pcm_hash ^ u64::from(sample.to_bits())).wrapping_mul(0x100_0000_01b3);
            nonzero += usize::from(sample != 0.0);
        }
        writeln!(
            self.trace,
            "{step}\t{}\t{:?}\t{}\t{:016x}\t{}\t{nonzero}\t{pcm_hash:016x}",
            runner.scene_generation(),
            runner.current_scene().as_deref().unwrap_or(""),
            world.len(),
            world.state_hash(),
            pcm.len(),
        )
        .map_err(trace_error)?;
        self.report.completed = step;
        Ok(())
    }

    pub(crate) fn has_captures(&self) -> bool {
        !self.captures.is_empty()
    }

    pub(crate) fn captures(&self, step: u64) -> bool {
        self.captures.binary_search(&step).is_ok()
    }

    pub(crate) fn capture(
        &self,
        step: u64,
        gpu: &GpuContext,
        target: &wgpu::Texture,
        runner: &ScriptedRunner,
    ) -> Result<(), String> {
        crate::view::write_png(gpu, target, &self.out.join(format!("frame-{step}.png")))
            .map_err(|e| format!("保存游戏视口失败：{e}"))?;
        let world = runner.world();
        let mut labels = Vec::new();
        world.for_each::<UiElement>(|key, ui| {
            if ui.visible && !ui.text.is_empty() {
                let name = world
                    .get::<Name>(key)
                    .map_or("", |name| name.value.as_str());
                labels.push(format!("{name:?}\t{:?}", ui.text));
            }
        });
        labels.sort_unstable();
        fs::write(
            self.out.join(format!("frame-{step}.hud.txt")),
            labels.join("\n") + "\n",
        )
        .map_err(|err| format!("写入 HUD 文本失败：{err}"))
    }

    pub(crate) fn record_gpu(&self, context: &GpuContext) -> Result<(), String> {
        let info = context.adapter_info();
        fs::write(
            self.out.join("gpu.txt"),
            format!(
                "{}\n{:?}\n{}\n{}\n",
                info.name, info.backend, info.driver, info.driver_info
            ),
        )
        .map_err(|err| format!("写入 GPU 指纹失败：{err}"))
    }
}

fn trace_error(err: std::io::Error) -> String {
    format!("写入回放轨迹失败：{err}")
}

pub fn run_headless(
    launch: Launch<'_>,
    mut replay: Replay,
    trust: NativePluginTrust<'_>,
) -> Result<PlayerStats, String> {
    let result = play(launch, &mut replay, trust);
    let saved = replay.finish(result.is_ok());
    let stats = result?;
    saved?;
    Ok(stats)
}

fn play(
    launch: Launch<'_>,
    replay: &mut Replay,
    trust: NativePluginTrust<'_>,
) -> Result<PlayerStats, String> {
    let loaded = launch.load()?;
    replay.bind(&loaded)?;
    let PlayingScene {
        mut runner,
        meshes,
        input: map,
        threads,
    } = loaded.runner(trust, true, xgc_store::DataScope::Automation)?;
    let mut input = WindowInput::default();
    replay.configure(&mut runner, &mut input)?;
    let mut view = if replay.has_captures() {
        runner.enable_scene_mesh_handoff();
        let settings = loaded.source.render_settings();
        let mut renderer = xgc_render::Renderer::for_game(meshes, runner.world(), settings);
        renderer.set_parallel_threads(threads)?;
        let context =
            GpuContext::headless().map_err(|err| format!("无头 GPU 初始化失败：{err}"))?;
        replay.record_gpu(&context)?;
        Some(SceneView::new(
            context,
            renderer,
            settings,
            replay.viewport(),
        ))
    } else {
        None
    };
    drop(loaded);
    run_headless_steps(runner, replay.frames(), |runner, step| {
        replay.feed(step, &mut input);
        let generation = runner.scene_generation();
        runner
            .step_window(map.as_ref(), &mut input)
            .inspect_err(|_| replay.observe(step, runner))?;
        replay.record(step, runner)?;
        if let Some(view) = &mut view {
            if runner.scene_generation() != generation {
                view.switch_scene(runner);
            }
            if replay.captures(step) {
                view.render(runner)?;
                replay.capture(step, &view.context, &view.texture, runner)?;
            }
        }
        Ok(())
    })
}
