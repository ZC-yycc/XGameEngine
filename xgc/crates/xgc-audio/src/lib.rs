//! 音频设备输出：把 PCM 样本推到默认输出设备；无设备时返回可诊断错误。

mod pcm;

use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use xgc_sim::{audio_pitch, AudioClip, SoftwareMixer, SpatialAudition};

pub use pcm::PcmStream;
use pcm::{access_queue, SharedQueue};

pub fn output_devices() -> Result<Vec<String>, String> {
    let host = cpal::default_host();
    let devices = host
        .output_devices()
        .map_err(|err| format!("枚举输出设备失败：{err}"))?;
    Ok(devices
        .filter_map(|device| {
            device
                .description()
                .ok()
                .map(|description| description.name().to_string())
        })
        .collect())
}

pub struct Player {
    distance: Option<Arc<AtomicU32>>,
    stream: cpal::Stream,
    duration: Duration,
    end: usize,
    played: Arc<AtomicUsize>,
}

impl Player {
    /// 下一次设备回调读取新距离，不重开设备，不复位采样位置。
    pub fn set_distance(&self, distance: f32) {
        if let Some(param) = &self.distance {
            if distance.is_finite() && distance >= 0. {
                param.store(distance.to_bits(), Ordering::Relaxed);
            }
        }
    }

    pub fn duration(&self) -> Duration {
        self.duration
    }

    /// 以设备回调再次索取缓冲区为准，避免用编辑器重绘时间猜测末帧。
    pub fn source_frame(&self) -> usize {
        self.played.load(Ordering::Relaxed)
    }

    pub fn is_finished(&self) -> bool {
        self.source_frame() == self.end
    }

    /// 播放到结束（阻塞）；CLI 与离线工具共用。
    pub fn wait(&self) {
        std::thread::sleep(self.duration + Duration::from_millis(50));
    }

    pub fn stream(&self) -> &cpal::Stream {
        &self.stream
    }
}

/// 按实际设备采样率启动一个独立声部。循环由混音器处理，释放 Player 即停止。
pub fn play_clip(
    clip: Arc<AudioClip>,
    range: std::ops::Range<usize>,
    volume: f32,
    pitch: f32,
    looping: bool,
) -> Result<Player, String> {
    open_clip(clip, range, pitch, None, |rate, clip, range| {
        SoftwareMixer::audition(rate, clip, range, volume, pitch, looping)
    })
}

pub fn play_spatial_clip(clip: Arc<AudioClip>, params: SpatialAudition) -> Result<Player, String> {
    if !params.distance.is_finite() || params.distance < 0. {
        return Err("Invalid listener distance".into());
    }
    let frames = clip.frames();
    open_clip(
        clip,
        0..frames,
        params.sound.pitch,
        Some(params.distance),
        move |rate, clip, _| params.mixer(rate, clip),
    )
}

fn open_clip(
    clip: Arc<AudioClip>,
    range: std::ops::Range<usize>,
    pitch: f32,
    initial: Option<f32>,
    build: impl FnOnce(u32, Arc<AudioClip>, std::ops::Range<usize>) -> SoftwareMixer,
) -> Result<Player, String> {
    if range.is_empty() || range.end > clip.frames() || clip.sample_rate == 0 {
        return Err("Invalid audio range or sample rate".into());
    }
    let (device, config) = default_output()?;
    let output_rate = config.sample_rate();
    if output_rate == 0 {
        return Err("Invalid output sample rate".into());
    }
    let end = range.end;
    let duration = Duration::from_secs_f64(
        range.len() as f64 / f64::from(clip.sample_rate) / f64::from(audio_pitch(pitch)),
    );
    let played = Arc::new(AtomicUsize::new(range.start));
    let mixer = build(output_rate, clip, range);
    let distance = initial.map(|value| Arc::new(AtomicU32::new(value.to_bits())));
    let stream = start_output(
        &device,
        config,
        Output::Clip {
            distance: distance.clone(),
            mixer,
            end,
            played: Arc::clone(&played),
        },
    )?;
    Ok(Player {
        distance,
        stream,
        duration,
        end,
        played,
    })
}

fn default_output() -> Result<(cpal::Device, cpal::SupportedStreamConfig), String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| "No default audio output device".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|err| format!("Failed to read the output device configuration. {err}"))?;
    Ok((device, supported))
}

enum Output {
    Live(SharedQueue),
    Clip {
        distance: Option<Arc<AtomicU32>>,
        mixer: SoftwareMixer,
        end: usize,
        played: Arc<AtomicUsize>,
    },
}

impl Output {
    fn fill<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], channels: usize) {
        match self {
            Self::Live(queue) => access_queue(queue).fill(data, channels),
            Self::Clip {
                mixer,
                end,
                played,
                distance,
            } => {
                if let Some(distance) = distance {
                    mixer.set_listener_position([
                        f32::from_bits(distance.load(Ordering::Relaxed)),
                        0.,
                        0.,
                    ]);
                }
                played.store(mixer.voice_frame(0).unwrap_or(*end), Ordering::Relaxed);
                // 回调按固定大小分块，不随音量、播放速率或循环次数分配播放缓冲。
                let channels = channels.max(1);
                let mut mono = [0.0; 256];
                for chunk in data.chunks_mut(mono.len() * channels) {
                    let samples = &mut mono[..chunk.len().div_ceil(channels)];
                    mixer.mix_into(samples);
                    for (frame, &sample) in chunk.chunks_mut(channels).zip(samples.iter()) {
                        frame.fill(T::from_sample(sample));
                    }
                }
            }
        }
    }
}

fn start_output(
    device: &cpal::Device,
    supported: cpal::SupportedStreamConfig,
    output: Output,
) -> Result<cpal::Stream, String> {
    let format = supported.sample_format();
    let config = supported.config();
    let stream = match format {
        cpal::SampleFormat::F32 => build_output::<f32>(device, config, output),
        cpal::SampleFormat::I16 => build_output::<i16>(device, config, output),
        cpal::SampleFormat::U16 => build_output::<u16>(device, config, output),
        other => return Err(format!("Unsupported output sample format {other:?}")),
    }?;
    stream
        .play()
        .map_err(|err| format!("Failed to start audio output. {err}"))?;
    Ok(stream)
}

fn build_output<T: SizedSample + FromSample<f32>>(
    device: &cpal::Device,
    config: cpal::StreamConfig,
    mut output: Output,
) -> Result<cpal::Stream, String> {
    let channels = usize::from(config.channels);
    device
        .build_output_stream(
            config,
            move |data: &mut [T], _| output.fill(data, channels),
            |err| eprintln!("音频输出错误：{err}"),
            None,
        )
        .map_err(|err| format!("Failed to create the output stream. {err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn distance_preview_callback_updates_without_rewinding_or_bypassing_master() {
        let clip = Arc::new(AudioClip {
            name: "pulse".into(),
            sample_rate: 8000,
            channels: 1,
            samples: vec![1., 0.5, 0.25, 1.],
        });
        let mut settings = SpatialAudition::new(&Default::default(), Default::default(), 0.);
        settings.mix.sfx = 0.5;
        settings.mix.master = 0.5;
        let distance = Arc::new(AtomicU32::new(0));
        let mut output = Output::Clip {
            distance: Some(Arc::clone(&distance)),
            mixer: settings.mixer(8000, clip),
            end: 4,
            played: Arc::new(AtomicUsize::new(0)),
        };
        for (d, v) in [(0f32, 0.25), (1., 0.0625), (3., 0.015625), (0., 0.25)] {
            distance.store(d.to_bits(), Ordering::Relaxed);
            let mut data = [0f32; 1];
            output.fill(&mut data, 1);
            assert_eq!(data, [v]);
        }
    }

    #[test]
    fn audio_range_callback_uses_absolute_frames_and_never_interpolates_outside() {
        // 区间外是反向哨兵。选中源帧 1、2，双倍输出采样率同时检查插值、保持末帧和循环接缝。
        let clip = Arc::new(AudioClip {
            name: "区间".into(),
            sample_rate: 8000,
            channels: 2,
            samples: vec![-1., -1., 0., 0.5, 0.5, 1., -1., -1.],
        });
        for repeat in [false, true] {
            let mixer = SoftwareMixer::audition(16000, clip.clone(), 1..3, 1., 1., repeat);
            assert_eq!(mixer.voice_frame(0), Some(1));
            let played = Arc::new(AtomicUsize::new(1));
            let mut out = Output::Clip {
                distance: None,
                mixer,
                end: 3,
                played: played.clone(),
            };
            let mut first = [0.0f32; 2];
            out.fill(&mut first, 1);
            assert_eq!(first, [0.25, 0.5]);
            assert_eq!(played.load(Ordering::Relaxed), 1);
            let mut second = [0.0f32; 4];
            out.fill(&mut second, 1);
            assert_eq!(played.load(Ordering::Relaxed), 2);
            assert_eq!(
                second,
                if repeat {
                    [0.75, 0.5, 0.25, 0.5]
                } else {
                    [0.75, 0.75, 0., 0.]
                }
            );
            out.fill(&mut first, 1);
            assert_eq!(played.load(Ordering::Relaxed), if repeat { 2 } else { 3 });
        }
        for range in [2..2, 0..5, 4..5] {
            assert_eq!(
                SoftwareMixer::audition(8000, clip.clone(), range, 1., 1., false).voices(),
                0
            );
        }
        let mut one = SoftwareMixer::audition(8000, clip.clone(), 2..3, 0.5, 16., true);
        assert_eq!(one.mix(513), vec![0.375; 513]);
        assert_eq!(one.voice_frame(0), Some(2));
        assert_eq!(Arc::strong_count(&clip), 2);
    }

    #[test]
    fn one_shot_clamps_float_and_interpolates_the_mono_mix() {
        let clip = AudioClip {
            name: "stereo".into(),
            sample_rate: 8000,
            channels: 2,
            samples: vec![0.25, -0.25, 0.25, 0.75, 1.5, 1.5],
        };
        let clip = Arc::new(clip);
        let frames = SoftwareMixer::audition(16_000, Arc::clone(&clip), 0..3, 1., 1., false).mix(6);
        assert_eq!(frames, [0., 0.25, 0.5, 1., 1., 1.]);
        let played = Arc::new(AtomicUsize::new(0));
        let mut output = Output::Clip {
            distance: None,
            end: clip.frames(),
            mixer: SoftwareMixer::audition(8000, clip, 0..3, 1., 1., false),
            played: Arc::clone(&played),
        };
        let mut samples = [0.0_f32; 4];
        output.fill(&mut samples, 2);
        assert_eq!(samples, [0., 0., 0.5, 0.5]);
        assert_eq!(played.load(Ordering::Relaxed), 0);
        output.fill(&mut samples, 2);
        assert_eq!(samples, [1., 1., 0., 0.]);
        assert_eq!(played.load(Ordering::Relaxed), 2);
        output.fill(&mut samples, 2);
        assert_eq!(samples, [0.; 4]);
        assert_eq!(played.load(Ordering::Relaxed), 3);
    }

    #[test]
    fn parameter_preview_scales_loops_and_reports_consumed_frames() {
        let clip = Arc::new(AudioClip {
            name: "脉冲".into(),
            sample_rate: 8000,
            channels: 1,
            samples: vec![0., 0.5, 1., -0.5],
        });
        let played = Arc::new(AtomicUsize::new(0));
        let mut out = Output::Clip {
            distance: None,
            mixer: SoftwareMixer::audition(8000, clip.clone(), 0..4, 0.5, 2., true),
            end: clip.frames(),
            played: played.clone(),
        };
        let mut frames = [0.0_f32; 513];
        out.fill(&mut frames, 1);
        for (i, &frame) in frames.iter().enumerate() {
            assert_eq!(frame, if i % 2 == 0 { 0. } else { 0.5 });
        }
        out.fill(&mut frames[..3], 1);
        assert_eq!(played.load(Ordering::Relaxed), 2);
        assert_eq!(&frames[..3], &[0.5, 0., 0.5]);
        out.fill(&mut frames[..1], 1);
        assert_eq!(played.load(Ordering::Relaxed), 0);
        assert_eq!(
            SoftwareMixer::audition(8000, clip.clone(), 0..4, 0., 1., true).mix(4),
            [0.; 4]
        );
        assert_eq!(
            SoftwareMixer::audition(8000, clip, 0..4, 1., 0.5, false).mix(5),
            [0., 0.25, 0.5, 0.75, 1.]
        );
    }
}
