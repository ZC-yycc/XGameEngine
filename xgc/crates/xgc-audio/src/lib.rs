//! 音频设备输出：把 PCM 样本推到默认输出设备；无设备时返回可诊断错误。

mod pcm;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use xgc_sim::{audio_pitch, AudioClip, SoftwareMixer};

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
    stream: cpal::Stream,
    duration: Duration,
    frames: usize,
    played: Arc<AtomicUsize>,
}

impl Player {
    pub fn duration(&self) -> Duration {
        self.duration
    }

    /// 以设备回调再次索取缓冲区为准，避免用编辑器重绘时间猜测末帧。
    pub fn progress(&self) -> f32 {
        self.played.load(Ordering::Relaxed) as f32 / self.frames as f32
    }

    pub fn is_finished(&self) -> bool {
        self.played.load(Ordering::Relaxed) == self.frames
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
    volume: f32,
    pitch: f32,
    looping: bool,
) -> Result<Player, String> {
    if clip.frames() == 0 || clip.sample_rate == 0 {
        return Err("音频为空或采样率无效".into());
    }
    let (device, config) = default_output()?;
    let output_rate = config.sample_rate();
    if output_rate == 0 {
        return Err("设备输出采样率必须大于零".into());
    }
    let frames = clip.frames();
    let duration = Duration::from_secs_f64(
        frames as f64 / f64::from(clip.sample_rate) / f64::from(audio_pitch(pitch)),
    );
    let played = Arc::new(AtomicUsize::new(0));
    let mixer = SoftwareMixer::audition(output_rate, clip, volume, pitch, looping);
    let stream = start_output(
        &device,
        config,
        Output::Clip {
            mixer,
            frames,
            played: Arc::clone(&played),
        },
    )?;
    Ok(Player {
        stream,
        duration,
        frames,
        played,
    })
}

fn default_output() -> Result<(cpal::Device, cpal::SupportedStreamConfig), String> {
    let device = cpal::default_host()
        .default_output_device()
        .ok_or_else(|| "没有默认输出设备".to_string())?;
    let supported = device
        .default_output_config()
        .map_err(|err| format!("读取输出配置失败：{err}"))?;
    Ok((device, supported))
}

enum Output {
    Live(SharedQueue),
    Clip {
        mixer: SoftwareMixer,
        frames: usize,
        played: Arc<AtomicUsize>,
    },
}

impl Output {
    fn fill<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], channels: usize) {
        match self {
            Self::Live(queue) => access_queue(queue).fill(data, channels),
            Self::Clip {
                mixer,
                frames,
                played,
            } => {
                played.store(mixer.voice_frame(0).unwrap_or(*frames), Ordering::Relaxed);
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
        other => return Err(format!("不支持的输出样本格式：{other:?}")),
    }?;
    stream
        .play()
        .map_err(|err| format!("启动输出流失败：{err}"))?;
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
        .map_err(|err| format!("创建输出流失败：{err}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_shot_clamps_float_and_interpolates_the_mono_mix() {
        let clip = AudioClip {
            name: "stereo".into(),
            sample_rate: 8000,
            channels: 2,
            samples: vec![0.25, -0.25, 0.25, 0.75, 1.5, 1.5],
        };
        let clip = Arc::new(clip);
        let frames = SoftwareMixer::audition(16_000, Arc::clone(&clip), 1., 1., false).mix(6);
        assert_eq!(frames, [0., 0.25, 0.5, 1., 1., 1.]);
        let played = Arc::new(AtomicUsize::new(0));
        let mut output = Output::Clip {
            frames: clip.frames(),
            mixer: SoftwareMixer::audition(8000, clip, 1., 1., false),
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
            mixer: SoftwareMixer::audition(8000, clip.clone(), 0.5, 2., true),
            frames: clip.frames(),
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
            SoftwareMixer::audition(8000, clip.clone(), 0., 1., true).mix(4),
            [0.; 4]
        );
        assert_eq!(
            SoftwareMixer::audition(8000, clip, 1., 0.5, false).mix(5),
            [0., 0.25, 0.5, 0.75, 1.]
        );
    }
}
