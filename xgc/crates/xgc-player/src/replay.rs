//! 按固定步回放有序键盘和指针边沿，记录场景、世界和混音的逐步证据。

use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

use xgc_host::{window::WindowInput, ScriptedRunner};
use xgc_render::GpuContext;
use xgc_sim::{KeyCode, PadAxis, PadButton, PadState};
use xgc_world::{Name, UiElement};

use crate::{
    run_headless_steps, view::SceneView, Launch, NativePluginTrust, PlayerStats, PlayingScene,
};

#[derive(Debug, PartialEq, Eq)]
struct Edge {
    step: u64,
    action: Action,
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Key(KeyCode, bool),
    Pointer([u32; 2], Option<bool>),
    Pad(Option<PadState>),
}

impl Action {
    fn feed(&self, input: &mut WindowInput) {
        match *self {
            Self::Key(key, pressed) => input.key(key, pressed),
            Self::Pad(ref pad) => input.set_pad(pad.clone()),
            Self::Pointer(point, pressed) => {
                input.move_to(Some(point.map(|px| px as f32)));
                if let Some(pressed) = pressed {
                    input.button(xgc_sim::MouseButton::Left, pressed);
                }
            }
        }
    }
}

struct Recording {
    frames: u64,
    edges: Vec<Edge>,
    viewport: [u32; 2],
    language: Option<xgc_host::Language>,
}

impl Recording {
    fn parse(text: &str) -> Result<Self, String> {
        let mut rows = text.lines().enumerate().filter_map(|(index, row)| {
            let row = row.split_once('#').map_or(row, |(before, _)| before).trim();
            (!row.is_empty()).then_some((index + 1, row))
        });
        let frames = rows
            .next()
            .and_then(
                |(_, row)| match row.split_whitespace().collect::<Vec<_>>().as_slice() {
                    ["frames", count] => count.parse::<u64>().ok(),
                    _ => None,
                },
            )
            .filter(|&count| count > 0)
            .ok_or("回放首行须为 frames <正整数>")?;
        let mut edges = Vec::new();
        let mut viewport = None;
        let mut language = None;
        let mut pad: Option<PadState> = None;
        let mut previous = 1;
        for (line, row) in rows {
            let fields = row.split_whitespace().collect::<Vec<_>>();
            match fields.as_slice() {
                ["viewport", w, h] if edges.is_empty() && viewport.is_none() => {
                    let dimension = |s: &str| {
                        s.parse::<u32>()
                            .ok()
                            .filter(|n| (1..=4096).contains(n))
                            .ok_or_else(|| format!("回放第 {line} 行画幅每边须为 1 到 4096 像素"))
                    };
                    viewport = Some([dimension(w)?, dimension(h)?]);
                    continue;
                }
                ["language", code] if edges.is_empty() && language.is_none() => {
                    language = Some(
                        xgc_host::Language::try_from((*code).to_owned())
                            .map_err(|_| format!("回放第 {line} 行未知语言代码：{code}"))?,
                    );
                    continue;
                }
                ["viewport" | "language", ..] => {
                    return Err(format!(
                        "回放第 {line} 行画幅和语言须在输入前各指定一次以内"
                    ))
                }
                _ => {}
            }
            let step = fields[0]
                .parse::<u64>()
                .ok()
                .filter(|step| (previous..=frames).contains(step))
                .ok_or_else(|| format!("回放第 {line} 行步号越界或倒序"))?;
            let pressed = |s: &str| match s {
                "down" => Ok(true),
                "up" => Ok(false),
                _ => Err(format!("回放第 {line} 行边沿须为 down 或 up")),
            };
            let action = match fields.as_slice() {
                [_, "pad", "connect"] if pad.is_none() => {
                    pad = Some(PadState::default());
                    Action::Pad(pad.clone())
                }
                [_, "pad", "disconnect"] if pad.is_some() => {
                    pad = None;
                    Action::Pad(None)
                }
                [_, "pad", name, direction] if pad.is_some() => {
                    let button = PadButton::parse(name)
                        .ok_or_else(|| format!("回放第 {line} 行未知手柄键：{name}"))?;
                    let state = pad.as_mut().unwrap();
                    state.set_button(button, pressed(direction)?);
                    Action::Pad(pad.clone())
                }
                [_, "axis", name, value] if pad.is_some() => {
                    let axis = PadAxis::parse(name)
                        .ok_or_else(|| format!("回放第 {line} 行未知手柄轴：{name}"))?;
                    let raw = value
                        .parse::<i16>()
                        .map_err(|_| format!("回放第 {line} 行轴值应为带符号 16 位整数"))?;
                    pad.as_mut()
                        .unwrap()
                        .set_axis(axis, raw)
                        .map_err(|err| format!("回放第 {line} 行：{err}"))?;
                    Action::Pad(pad.clone())
                }
                [_, "pad" | "axis", ..] => {
                    return Err(format!("回放第 {line} 行手柄未连接、重复连接或格式错误"))
                }
                [_, key, direction] => Action::Key(
                    crate::keys::recording(key)
                        .ok_or_else(|| format!("回放第 {line} 行不支持键名：{key}"))?,
                    pressed(direction)?,
                ),
                [_, "pointer", what, x, y] => {
                    let [w, h] = viewport.unwrap_or(xgc_sim::DEFAULT_UI_VIEWPORT);
                    let coord = |s: &str, max: u32| {
                        s.parse::<u32>()
                            .ok()
                            .filter(|v| *v < max)
                            .ok_or_else(|| format!("回放第 {line} 行指针坐标须在 {w}×{h} 画面内"))
                    };
                    Action::Pointer(
                        [coord(x, w)?, coord(y, h)?],
                        if *what == "move" {
                            None
                        } else {
                            Some(pressed(what)?)
                        },
                    )
                }
                _ => return Err(format!("回放第 {line} 行须为键盘、手柄或指针事件")),
            };
            edges.push(Edge { step, action });
            previous = step;
        }
        Ok(Self {
            frames,
            edges,
            viewport: viewport.unwrap_or(xgc_sim::DEFAULT_UI_VIEWPORT),
            language,
        })
    }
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

    pub(crate) fn viewport(&self) -> [u32; 2] {
        self.recording.viewport
    }

    /// 两个入口在首步之前设置同一语言和坐标系，不读取玩家配置。
    pub(crate) fn configure(
        &self,
        runner: &mut ScriptedRunner,
        input: &mut WindowInput,
    ) -> Result<(), String> {
        if let Some(lang) = self.recording.language {
            runner.set_replay_language(lang)?;
        }
        input.resize(self.viewport());
        Ok(())
    }

    pub(crate) fn feed(&mut self, step: u64, input: &mut WindowInput) {
        while let Some(edge) = self
            .recording
            .edges
            .get(self.next_edge)
            .filter(|edge| edge.step == step)
        {
            edge.action.feed(input);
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

    pub(crate) fn finish(mut self) -> Result<(), String> {
        self.trace.flush().map_err(trace_error)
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
    let loaded = launch.load()?;
    let PlayingScene {
        mut runner,
        meshes,
        input: map,
    } = loaded.runner(trust, true, xgc_store::DataScope::Automation)?;
    let mut input = WindowInput::default();
    replay.configure(&mut runner, &mut input)?;
    let mut view = if replay.has_captures() {
        let settings = loaded.source.render_settings();
        let renderer = xgc_render::Renderer::for_game(meshes, runner.world(), settings);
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
                view.render(runner)?;
                replay.capture(step, &view.context, &view.texture, runner)?;
            }
        }
        Ok(())
    })?;
    replay.finish()?;
    Ok(stats)
}

#[cfg(test)]
mod pad_tests;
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
            edge.action.feed(&mut input);
        }
        assert!(input.gameplay().keys.contains(&KeyCode::KeyW));
        assert!(!input.gameplay().keys.contains(&KeyCode::Space));
        assert!(input.take_ui_input().confirm);
        assert!(!input.take_ui_input().confirm);
        assert_eq!(
            parsed.edges[3],
            Edge {
                step: 4,
                action: Action::Key(KeyCode::KeyW, false)
            }
        );
    }

    #[test]
    fn recording_accepts_ui_viewport_language_and_pointer_edges() {
        let text="frames 4\nviewport 720 1280\nlanguage ja\n1 P down\n1 P up\n2 pointer down 360 640\n3 pointer up 360 640";
        let recording = Recording::parse(text).unwrap();
        assert_eq!(recording.viewport, [720, 1280]);
        assert_eq!(recording.language, Some(xgc_host::Language::Japanese));
        let mut input = WindowInput::default();
        input.resize(recording.viewport);
        for event in recording.edges {
            event.action.feed(&mut input);
        }
        let ui = input.take_ui_input();
        assert_eq!(ui.viewport, Some([720, 1280]));
        assert_eq!(ui.position, Some([360., 640.]));
        assert!(!ui.primary_down);
        // 改画幅先取消原捕获，随后才处理文件中的按下和松开。
        use xgc_world::UiPointerEdge::{Press, Release};
        assert_eq!(
            ui.pointer_edges,
            [Release(None), Press(ui.position), Release(ui.position)]
        );
        assert!(input.take_ui_input().pointer_edges.is_empty());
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
            "frames 2\n1 P down\nviewport 720 1280",
            "frames 2\nviewport 0 1280",
            "frames 2\nviewport 40000 36000",
            "frames 2\nlanguage xx",
            "frames 2\nlanguage ja\nlanguage en",
            "frames 2\nviewport 1 2\nviewport 1 3",
            "frames 2\n1 pointer down 1280 450",
            "frames 2\n1 pointer move NaN 0",
            "frames 2\n1 pointer up 0 0 extra",
        ] {
            assert!(Recording::parse(text).is_err(), "{text}");
        }
    }
}
