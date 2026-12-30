//! 软件混音：把 `AudioClip` 按总线 / 增益混成单声道 PCM，可写回 WAV。

use std::sync::Arc;

use xgc_base::EntityId;
use xgc_world::{audio_volume, AudioBus, AudioMixer, AudioSource, PlaySound, World};

use super::audio::{spatial_gain, AudioClip};

/// 设备试听和属性编辑与运行时使用相同的播放倍率。
pub const PITCH_RANGE: std::ops::RangeInclusive<f32> = 0.05..=16.0;

pub fn audio_pitch(pitch: f32) -> f32 {
    if pitch.is_finite() {
        pitch.clamp(*PITCH_RANGE.start(), *PITCH_RANGE.end())
    } else {
        1.0
    }
}

#[derive(Clone, Debug)]
struct Voice {
    ui: bool,
    clip: Arc<AudioClip>,
    sound: PlaySound,
    emitter: Option<EntityId>,
    start_frame: usize,
    frames: usize,
    phase: f64,
    step: f64,
}

impl Voice {
    fn mono_frame(&self, index: usize) -> f32 {
        let channels = usize::from(self.clip.channels);
        let offset = (self.start_frame + index) * channels;
        let sum: f32 = self.clip.samples[offset..offset + channels].iter().sum();
        if sum.is_finite() {
            sum / channels as f32
        } else {
            0.0
        }
    }

    fn sample(&self, rate: f64) -> f32 {
        let cursor = self.phase / rate;
        let index = (cursor as usize).min(self.frames - 1);
        let start = self.mono_frame(index);
        let weight = (cursor - index as f64) as f32;
        if weight == 0.0 {
            return start;
        }
        let next = if index + 1 < self.frames {
            index + 1
        } else if self.sound.looping {
            0
        } else {
            return start;
        };
        start * (1.0 - weight) + self.mono_frame(next) * weight
    }
}

/// 可选的同一步监听。分组在距离与组增益之后、主增益之前取样，直送单列。
/// 监听音轨按原声部顺序另行累加，不把分组重新相加作为游戏输出。
#[derive(Default)]
pub struct BusMonitor {
    pub paused: bool,
    pub scene_gain: [f32; 2],
    pub ui_voices: usize,
    pub audible: [bool; 4],
    pub channels: [Vec<f32>; 4],
    pub output: Vec<f32>,
    pub mix: AudioMixer,
    pub listener: [f32; 3],
    pub emitters: Vec<(EntityId, Option<AudioBus>)>,
}

impl BusMonitor {
    pub fn index(bus: Option<AudioBus>) -> usize {
        bus.map_or(AudioBus::ALL.len(), AudioBus::index)
    }

    fn start(&mut self, frames: usize, mix: AudioMixer, listener: [f32; 3]) {
        self.mix = mix;
        self.listener = listener;
        self.emitters.clear();
        for samples in self.channels.iter_mut().chain([&mut self.output]) {
            samples.clear();
            samples.resize(frames, 0.);
        }
    }
}

/// 单声源试听。声源固定在原点，监听者沿 X 轴移动，使用场景分组和相同的衰减计算。
pub struct SpatialAudition {
    pub sound: PlaySound,
    pub mix: AudioMixer,
    pub distance: f32,
}

impl SpatialAudition {
    pub fn mixer(self, rate: u32, clip: Arc<AudioClip>) -> SoftwareMixer {
        let mut mixer = SoftwareMixer::new(rate);
        mixer.set_mix(self.mix);
        mixer.set_listener_position([self.distance, 0., 0.]);
        mixer.play(clip, self.sound);
        mixer
    }

    /// 单位幅度的线性增益，显示用。与每个声部的乘法顺序一致。
    pub fn gain_at(&self, distance: f32) -> f32 {
        voice_gain(&self.sound, self.mix, [distance, 0., 0.]) * audio_volume(self.mix.master)
    }

    pub fn new(source: &AudioSource, mix: AudioMixer, distance: f32) -> Self {
        Self {
            sound: source.play_sound([0.; 3]),
            mix,
            distance,
        }
    }
}

fn voice_gain(sound: &PlaySound, mix: AudioMixer, listener: [f32; 3]) -> f32 {
    let volume = audio_volume(sound.volume);
    let value = sound
        .position
        .map_or(volume, |p| spatial_gain(volume, p, listener));
    audio_volume(value) * mix.group_volume(sound.bus)
}

/// 只在游戏主动设置时推进环境声。默认暂停冻结，UI 提示声仍可独立取样。
#[derive(Clone, Debug, Default)]
struct Pause {
    paused: bool,
    transition: Option<Fade>,
}

#[derive(Clone, Debug)]
struct Fade {
    low: f32,
    duration: u32,
    from: f32,
    to: f32,
    left: u32,
}

impl Fade {
    fn at(&self, n: usize) -> f32 {
        if n >= self.left as usize {
            self.to
        } else {
            self.from + (self.to - self.from) * (n as f32 / self.left as f32)
        }
    }
    fn advance(&mut self, n: usize) {
        self.from = self.at(n);
        self.left = self.left.saturating_sub(n.try_into().unwrap_or(u32::MAX));
    }
}

impl Pause {
    fn target(&mut self, paused: bool) {
        self.paused = paused;
        if let Some(f) = &mut self.transition {
            let to = if paused { f.low } else { 1. };
            if to != f.to {
                f.to = to;
                f.left = f.duration;
            }
        }
    }

    fn configure(&mut self, low: f32, duration: u32) {
        let from = self.gain(0);
        let low = audio_volume(low);
        let to = if self.paused { low } else { 1. };
        if self
            .transition
            .as_ref()
            .is_some_and(|f| f.low == low && f.duration == duration)
        {
            return;
        }
        self.transition = Some(Fade {
            low,
            duration,
            from,
            to,
            left: if from == to { 0 } else { duration },
        });
    }

    fn gain(&self, n: usize) -> f32 {
        self.transition
            .as_ref()
            .map_or_else(|| if self.paused { 0. } else { 1. }, |f| f.at(n))
    }
}

#[derive(Clone, Debug)]
pub struct SoftwareMixer {
    pause: Pause,
    sample_rate: u32,
    mix: AudioMixer,
    listener_position: [f32; 3],
    voices: Vec<Voice>,
}

impl SoftwareMixer {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(1),
            pause: Pause::default(),
            mix: AudioMixer::default(),
            listener_position: [0.0; 3],
            voices: Vec::new(),
        }
    }

    /// 在源帧的半开区间内试听。区间外的样本不参与末帧插值和循环接缝。
    /// 无效区间不创建声部，保持总线单位增益，没有监听者距离衰减。
    pub fn audition(
        sample_rate: u32,
        clip: Arc<AudioClip>,
        range: std::ops::Range<usize>,
        volume: f32,
        pitch: f32,
        looping: bool,
    ) -> Self {
        let mut mixer = Self::new(sample_rate);
        let mut sound = PlaySound::new(&clip.name);
        sound.volume = volume;
        sound.pitch = pitch;
        sound.looping = looping;
        mixer.start_voice(range, clip, sound, None, false);
        mixer
    }

    /// 返回下一次取样对应的源帧。声部结束后返回 None，循环时按实际相位回绕。
    pub fn voice_frame(&self, index: usize) -> Option<usize> {
        self.voices
            .get(index)
            .map(|v| v.start_frame + (v.phase / f64::from(self.sample_rate)) as usize)
    }

    pub fn set_mix(&mut self, mix: AudioMixer) {
        self.mix = mix;
    }

    pub fn set_listener_position(&mut self, position: [f32; 3]) {
        self.listener_position = position;
    }

    pub fn play(&mut self, clip: Arc<AudioClip>, sound: PlaySound) {
        self.start_voice(0..clip.frames(), clip, sound, None, false);
    }

    pub fn play_ui(&mut self, clip: Arc<AudioClip>, sound: PlaySound) {
        self.start_voice(0..clip.frames(), clip, sound, None, true);
    }

    pub fn set_pause_mix(&mut self, gain: f32, seconds: f32) {
        self.pause
            .configure(gain, (seconds * self.sample_rate as f32).round() as u32);
    }

    pub fn set_game_paused(&mut self, paused: bool) {
        self.pause.target(paused);
    }

    pub fn reset_scene(&mut self) {
        self.stop_all();
        self.pause = Pause::default();
        self.listener_position = [0.; 3];
        self.mix = AudioMixer::default();
    }

    pub fn play_emitter(&mut self, clip: Arc<AudioClip>, sound: PlaySound, emitter: EntityId) {
        self.start_voice(0..clip.frames(), clip, sound, Some(emitter), false);
    }

    fn start_voice(
        &mut self,
        range: std::ops::Range<usize>,
        clip: Arc<AudioClip>,
        sound: PlaySound,
        emitter: Option<EntityId>,
        ui: bool,
    ) {
        if range.is_empty() || range.end > clip.frames() || clip.sample_rate == 0 {
            return;
        }
        let pitch = audio_pitch(sound.pitch);
        // 相位以输出采样率为单位，整数步进无需逐帧累加除法的舍入误差。
        let step = f64::from(clip.sample_rate) * f64::from(pitch);
        self.voices.push(Voice {
            ui,
            clip,
            sound,
            emitter,
            start_frame: range.start,
            frames: range.len(),
            phase: 0.0,
            step,
        });
    }

    /// 按持久 ID 跟随组件所有者，实体删除或移除声源后只停它自己的声部。
    pub fn sync_emitters(&mut self, world: &World) {
        self.voices.retain_mut(|voice| {
            let Some(emitter) = voice.emitter else {
                return true;
            };
            let Some(key) = world.key(emitter) else {
                return false;
            };
            if world.get::<AudioSource>(key).is_none() {
                return false;
            }
            if let Some(position) = &mut voice.sound.position {
                *position = world.audio_emitter_position(key);
            }
            true
        });
    }

    pub fn stop_clip(&mut self, clip: &str) {
        self.voices.retain(|voice| voice.sound.clip != clip);
    }

    pub fn stop_all(&mut self) {
        self.voices.clear();
    }

    pub fn voices(&self) -> usize {
        self.voices.len()
    }

    /// 混出 `frames` 个单声道采样；结束后停止的声部自动移除。
    pub fn mix(&mut self, frames: usize) -> Vec<f32> {
        let mut output = vec![0.0; frames];
        self.mix_into(&mut output);
        output
    }

    /// 覆盖调用方的单声道缓冲，按声部加入顺序累加，结束的声部原地移除。
    pub fn mix_into(&mut self, output: &mut [f32]) {
        self.mix_into_monitored(output, None);
    }

    #[inline]
    pub fn mix_into_monitored(&mut self, output: &mut [f32], mut monitor: Option<&mut BusMonitor>) {
        output.fill(0.0);
        if let Some(m) = &mut monitor {
            m.start(output.len(), self.mix, self.listener_position);
            m.paused = self.pause.paused;
            m.scene_gain = [self.pause.gain(1), self.pause.gain(output.len())];
            m.ui_voices = 0;
        }
        let rate = f64::from(self.sample_rate);
        self.voices.retain_mut(|voice| {
            if self.pause.paused && self.pause.transition.is_none() && !voice.ui {
                return true;
            }
            let fade = if voice.ui {
                None
            } else {
                self.pause
                    .transition
                    .as_ref()
                    .filter(|f| f.to != 1. || f.left != 0)
            };
            let end = voice.frames as f64 * rate;
            let gain = voice_gain(&voice.sound, self.mix, self.listener_position);
            let mut track = monitor.as_deref_mut().map(|m| {
                m.ui_voices += usize::from(voice.ui);
                if let Some(id) = voice.emitter {
                    m.emitters.push((id, voice.sound.bus));
                }
                let i = BusMonitor::index(voice.sound.bus);
                (&mut m.channels[i], m.audible[i].then_some(&mut m.output))
            });
            for (i, sample) in output.iter_mut().enumerate() {
                if voice.phase >= end {
                    break;
                }
                let mut value = voice.sample(rate) * gain;
                if let Some(f) = fade {
                    value *= f.at(i + 1);
                }
                *sample += value;
                if let Some((group, listen)) = &mut track {
                    group[i] += value;
                    if let Some(out) = listen {
                        out[i] += value;
                    }
                }
                voice.phase += voice.step;
                if voice.sound.looping && voice.phase >= end {
                    voice.phase %= end;
                }
            }
            voice.phase < end
        });
        if let Some(f) = &mut self.pause.transition {
            f.advance(output.len());
        }
        let master = audio_volume(self.mix.master);
        for sample in output
            .iter_mut()
            .chain(monitor.into_iter().flat_map(|m| &mut m.output))
        {
            let value = *sample * master;
            *sample = if value.is_nan() {
                0.0
            } else {
                value.clamp(-1.0, 1.0)
            };
        }
    }
}

/// 写单声道 16-bit WAV，便于离线检查混音结果。
pub fn write_wav_mono(
    path: &std::path::Path,
    sample_rate: u32,
    samples: &[f32],
) -> Result<(), String> {
    let data_len = (samples.len() * 2) as u32;
    let mut bytes = Vec::with_capacity(44 + samples.len() * 2);
    bytes.extend_from_slice(b"RIFF");
    bytes.extend_from_slice(&(36 + data_len).to_le_bytes());
    bytes.extend_from_slice(b"WAVEfmt ");
    bytes.extend_from_slice(&16u32.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&1u16.to_le_bytes());
    bytes.extend_from_slice(&sample_rate.max(1).to_le_bytes());
    bytes.extend_from_slice(&(sample_rate.max(1) * 2).to_le_bytes());
    bytes.extend_from_slice(&2u16.to_le_bytes());
    bytes.extend_from_slice(&16u16.to_le_bytes());
    bytes.extend_from_slice(b"data");
    bytes.extend_from_slice(&data_len.to_le_bytes());
    for sample in samples {
        let value = (sample.clamp(-1.0, 1.0) * 32767.0) as i16;
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    std::fs::write(path, bytes).map_err(|err| format!("写入 {} 失败：{err}", path.display()))
}
