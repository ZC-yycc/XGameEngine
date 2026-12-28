//! 音频设备输出：把 PCM 样本推到默认输出设备；无设备时返回可诊断错误。

mod pcm;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::Duration;

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SizedSample};
use xgc_sim::AudioClip;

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

/// 把单声道 / 多声道 clip 线性重采样到设备采样率后播放。
pub fn play_clip(clip: &AudioClip) -> Result<Player, String> {
    if clip.frames() == 0 || clip.sample_rate == 0 {
        return Err("音频为空或采样率无效".into());
    }
    let (device, config) = default_output()?;
    let output_rate = config.sample_rate();
    if output_rate == 0 {
        return Err("设备输出采样率必须大于零".into());
    }
    let samples = resample(clip, output_rate);
    let frames = samples.len();
    let duration = Duration::from_secs_f64(frames as f64 / f64::from(output_rate));
    let played = Arc::new(AtomicUsize::new(0));
    let stream = start_output(&device, config, Output::Clip(samples, Arc::clone(&played)))?;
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
    Clip(ClipSamples, Arc<AtomicUsize>),
}

impl Output {
    fn fill<T: SizedSample + FromSample<f32>>(&mut self, data: &mut [T], channels: usize) {
        match self {
            Self::Live(queue) => access_queue(queue).fill(data, channels),
            Self::Clip(samples, played) => {
                played.store(samples.cursor.start, Ordering::Relaxed);
                for frame in data.chunks_mut(channels.max(1)) {
                    frame.fill(T::from_sample(samples.next().unwrap_or(0.)));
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

// 长音频按设备实际请求的帧数插值。低采样率文件也只保留一份源长度的单声道数据。
struct ClipSamples {
    mono: Vec<f32>,
    ratio: f64,
    cursor: std::ops::Range<usize>,
}

fn resample(clip: &AudioClip, output_rate: u32) -> ClipSamples {
    let channels = usize::from(clip.channels);
    let mono: Vec<f32> = clip
        .samples
        .chunks_exact(channels)
        .map(|frame| {
            let average = frame.iter().map(|&v| f64::from(v)).sum::<f64>() / channels as f64;
            if average.is_finite() {
                average as f32
            } else {
                0.
            }
        })
        .collect();
    let ratio = f64::from(clip.sample_rate) / f64::from(output_rate);
    let length = (mono.len() as f64 / ratio).round().max(1.) as usize;
    ClipSamples {
        mono,
        ratio,
        cursor: 0..length,
    }
}

impl Iterator for ClipSamples {
    type Item = f32;

    fn next(&mut self) -> Option<Self::Item> {
        let position = self.cursor.next()? as f64 * self.ratio;
        let left = (position as usize).min(self.mono.len() - 1);
        let right = (left + 1).min(self.mono.len() - 1);
        let t = position.fract() as f32;
        Some((self.mono[left] * (1. - t) + self.mono[right] * t).clamp(-1., 1.))
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.cursor.size_hint()
    }
}
impl ExactSizeIterator for ClipSamples {}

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
        let frames: Vec<_> = resample(&clip, 16_000).collect();
        assert_eq!(frames, [0., 0.25, 0.5, 1., 1., 1.]);
        let played = Arc::new(AtomicUsize::new(0));
        let mut output = Output::Clip(resample(&clip, 8000), Arc::clone(&played));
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
}
