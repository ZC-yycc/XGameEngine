//! 按固定步回放有序键盘边沿，记录场景、世界和混音的逐步证据。

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use eframe::egui::Key;
use xgc_host::{window::WindowInput, ScriptedRunner};
use xgc_render::GpuContext;
use xgc_world::{Name, UiElement};

use crate::{
    load_scene, run_headless_steps, view::SceneView, NativePluginTrust, PlayerStats, PlayingScene,
};

#[derive(Debug, PartialEq, Eq)]
struct Edge {
    step: u64,
    key: Key,
    pressed: bool,
}

struct Recording {
    frames: u64,
    edges: Vec<Edge>,
}

impl Recording {
    fn parse(text: &str) -> Result<Self, String> {
        let mut rows = text.lines().enumerate().filter_map(|(index, row)| {
            let row = row.split_once('#').map_or(row, |(before, _)| before).trim();
            (!row.is_empty()).then_some((index + 1, row))
        });
        let frames = rows
            .next()
            .and_then(|(_, row)| match tokens(row) {
                [Some("frames"), Some(count), None, None] => count.parse::<u64>().ok(),
                _ => None,
            })
            .filter(|&count| count > 0)
            .ok_or("回放首行须为 frames <正整数>")?;
        let mut edges = Vec::new();
        let mut previous = 1;
        for (line, row) in rows {
            let [Some(step), Some(key), Some(direction), None] = tokens(row) else {
                return Err(format!("回放第 {line} 行须为 <步号> <键名> <down|up>"));
            };
            let step = step
                .parse::<u64>()
                .ok()
                .filter(|step| (previous..=frames).contains(step))
                .ok_or_else(|| format!("回放第 {line} 行步号越界或倒序：{step}"))?;
            let key = Key::from_name(key)
                .filter(|&key| WindowInput::supports_replay_key(key))
                .ok_or_else(|| format!("回放第 {line} 行不支持键名：{key}"))?;
            let pressed = match direction {
                "down" => true,
                "up" => false,
                _ => return Err(format!("回放第 {line} 行边沿须为 down 或 up")),
            };
            edges.push(Edge { step, key, pressed });
            previous = step;
        }
        Ok(Self { frames, edges })
    }
}

fn tokens(row: &str) -> [Option<&str>; 4] {
    let mut fields = row.split_whitespace();
    std::array::from_fn(|_| fields.next())
}

pub struct Replay {
    recording: Recording,
    next_edge: usize,
    out: PathBuf,
    captures: Vec<u64>,
    trace: BufWriter<File>,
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
        if frames.is_some_and(|frames| frames != recording.frames) {
            return Err(format!("无头帧数须与回放的 {} 步相等", recording.frames));
        }
        if captures
            .iter()
            .any(|&step| step == 0 || step > recording.frames)
        {
            return Err(format!("截图步须在 1 到 {} 之间", recording.frames));
        }
        captures.sort_unstable();
        captures.dedup();
        fs::create_dir(out).map_err(|err| format!("创建回放目录 {} 失败：{err}", out.display()))?;
        let mut trace =
            BufWriter::new(File::create_new(out.join("trace.txt")).map_err(trace_error)?);
        writeln!(
            trace,
            "step\tgeneration\tscene\tentities\tworld_hash\tpcm_samples\tpcm_nonzero\tpcm_hash"
        )
        .map_err(trace_error)?;
        Ok(Self {
            recording,
            next_edge: 0,
            out: out.to_path_buf(),
            captures,
            trace,
        })
    }

    pub(crate) fn frames(&self) -> u64 {
        self.recording.frames
    }

    pub(crate) fn feed(&mut self, step: u64, input: &mut WindowInput) {
        while let Some(edge) = self
            .recording
            .edges
            .get(self.next_edge)
            .filter(|edge| edge.step == step)
        {
            input.replay_key(edge.key, edge.pressed);
            self.next_edge += 1;
        }
    }

    pub(crate) fn record(&mut self, step: u64, runner: &ScriptedRunner) -> Result<(), String> {
        let world = runner.world();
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
        .map_err(trace_error)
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
        view: &SceneView,
        runner: &ScriptedRunner,
    ) -> Result<(), String> {
        view.capture(&self.out.join(format!("frame-{step}.png")))?;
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

    pub(crate) fn finish(mut self) -> Result<(), String> {
        self.trace.flush().map_err(trace_error)
    }
}

fn trace_error(err: std::io::Error) -> String {
    format!("写入回放轨迹失败：{err}")
}

pub fn run_headless(
    path: &Path,
    scene: Option<&str>,
    replay: Replay,
    trust: NativePluginTrust<'_>,
) -> Result<PlayerStats, String> {
    run_headless_with_capture(path, scene, replay, trust, SceneView::render)
}

// 严格旧端截图验收只换取景矩阵，不能另跑一套输入与逐步状态采集。
fn run_headless_with_capture(
    path: &Path,
    scene: Option<&str>,
    mut replay: Replay,
    trust: NativePluginTrust<'_>,
    mut render: impl FnMut(&mut SceneView, &ScriptedRunner) -> Result<(), String>,
) -> Result<PlayerStats, String> {
    let loaded = load_scene(path, scene)?;
    let PlayingScene {
        runner,
        meshes,
        input: map,
    } = loaded.runner(trust, true)?;
    let mut view = if replay.has_captures() {
        let settings = loaded.source.render_settings();
        let renderer = xgc_render::Renderer::for_game(meshes, runner.world(), settings);
        let context =
            GpuContext::headless().map_err(|err| format!("无头 GPU 初始化失败：{err}"))?;
        replay.record_gpu(&context)?;
        Some(SceneView::new(context, renderer, settings, true))
    } else {
        None
    };
    drop(loaded);
    let mut input = WindowInput::default();
    let stats = run_headless_steps(runner, replay.frames(), |runner, step| {
        replay.feed(step, &mut input);
        let generation = runner.scene_generation();
        runner.step_window(map.as_ref(), &mut input)?;
        replay.record(step, runner)?;
        if let Some(view) = &mut view {
            if runner.scene_generation() != generation {
                view.reset_history();
            }
            if replay.captures(step) {
                render(view, runner)?;
                replay.capture(step, view, runner)?;
            }
        }
        Ok(())
    })?;
    replay.finish()?;
    Ok(stats)
}

#[cfg(all(test, windows))]
mod shot_evidence;

#[cfg(test)]
mod tests {
    use super::*;
    use xgc_sim::KeyCode;

    #[test]
    fn step_recording_keeps_same_step_tap_and_held_keys() {
        let parsed = Recording::parse(
            "# test\r\nframes 4\r\n1 W down\n2 Space down\n2 Space up # tap\n4 W up\n",
        )
        .unwrap();
        assert_eq!(parsed.frames, 4);
        let mut input = WindowInput::default();
        for edge in &parsed.edges[..3] {
            input.replay_key(edge.key, edge.pressed);
        }
        assert!(input.gameplay().keys.contains(&KeyCode::KeyW));
        assert!(!input.gameplay().keys.contains(&KeyCode::Space));
        assert!(input.take_ui_input().confirm);
        assert!(!input.take_ui_input().confirm);
        assert_eq!(
            parsed.edges[3],
            Edge {
                step: 4,
                key: Key::W,
                pressed: false
            }
        );
    }

    #[test]
    fn recording_rejects_invalid_steps_keys_and_extra_fields() {
        for text in [
            "frames 0",
            "frames 2 extra",
            "frames 2\n0 W down",
            "frames 2\n3 W down",
            "frames 2\n2 W down\n1 W up",
            "frames 2\n1 Copy down",
            "frames 2\n1 W repeat",
            "frames 2\n1 W down extra",
        ] {
            assert!(Recording::parse(text).is_err(), "{text}");
        }
    }
}
