//! 共享时间轴的纯平移剪辑按帧连续读取。只转置解析好的关键帧，不预采样，
//! 不量化时钟。基础层与每个覆盖层仍使用自己的时间、循环方式和权重。
use super::{
    lerp, shared_time_axis, AnimationChannel, AnimationClip, AnimationPath, AnimationSet,
    Interpolation, JointPoseInputs,
};
use xgc_world::{CubicSplineSegment, LayerMode};

#[derive(Clone, Debug, PartialEq)]
pub(super) enum ChannelLayout {
    Independent,
    Shared,
    // 只接受从节点 0 起连续覆盖的通道，未覆盖的尾节点逐层取绑定平移。
    Translations(Vec<f32>),
}

impl ChannelLayout {
    pub(super) fn new(channels: &[AnimationChannel]) -> Self {
        if !shared_time_axis(channels) {
            return Self::Independent;
        }
        let width = channels.len() * 3;
        let keys = channels[0].times.len();
        if !channels.iter().enumerate().all(|(index, channel)| {
            channel.node == index
                && channel.path == AnimationPath::Translation
                && channel.interpolation == Interpolation::Linear
                && channel.values.len() == keys * 3
        }) {
            return Self::Shared;
        }
        let mut frames = Vec::with_capacity(width * keys);
        for key in 0..keys {
            for channel in channels {
                frames.extend_from_slice(&channel.values[key * 3..key * 3 + 3]);
            }
        }
        Self::Translations(frames)
    }
}

impl AnimationClip {
    /// 时间轴和帧布局由导入器一次生成。只读访问防止编辑通道后仍采到旧布局。
    pub fn channels(&self) -> &[AnimationChannel] {
        &self.channels
    }

    pub(crate) fn sample_table_bytes(&self) -> usize {
        match &self.layout {
            ChannelLayout::Translations(frames) => frames.len() * size_of::<f32>(),
            _ => 0,
        }
    }

    pub(super) fn shared_segment(&self, time: f32) -> Option<CubicSplineSegment> {
        (!matches!(self.layout, ChannelLayout::Independent))
            .then(|| CubicSplineSegment::at(&self.channels[0].times, time))
    }

    fn translation_keys(&self, time: f32, looping: bool) -> Option<(&[f32], &[f32], f32)> {
        let ChannelLayout::Translations(frames) = &self.layout else {
            return None;
        };
        if !time.is_finite() || self.duration <= 0.0 {
            return None;
        }
        let time = if looping {
            time.rem_euclid(self.duration)
        } else {
            time.clamp(0.0, self.duration)
        };
        let segment = self.shared_segment(time)?;
        let width = self.channels.len() * 3;
        let key = |i: usize| &frames[i * width..(i + 1) * width];
        Some((key(segment.lower), key(segment.upper), segment.fraction))
    }
}

impl AnimationSet {
    pub(super) fn sample_translations(
        &self,
        inputs: &JointPoseInputs<'_>,
        values: &mut Vec<f32>,
    ) -> Option<()> {
        let played = &inputs.played;
        if played.clip.is_empty()
            || inputs.crossfade.is_some()
            || inputs.additive.is_some()
            || played.root_motion.is_some()
        {
            return None;
        }
        let base = self
            .clip(played.clip)?
            .translation_keys(played.time, played.looping)?;
        if !self
            .nodes
            .iter()
            .all(|node| node.rotation == [0.0, 0.0, 0.0, 1.0] && node.scale == [1.0; 3])
        {
            return None;
        }
        values.resize(self.nodes.len() * 3, 0.0);
        self.write_translations(values, base, |_, value| value)?;
        for layer in inputs.layers {
            let weight = layer.weight.clamp(0.0, 1.0);
            if weight <= 0.0 || layer.clip.is_empty() {
                continue;
            }
            // 此处只写位移列，失败时通用路径从基础层重算，不会重复叠加前面的层。
            if layer.mode != LayerMode::Override
                || !weight.is_finite()
                || !layer.mask.is_empty()
                || layer.fade.is_some()
            {
                return None;
            }
            let keys = self
                .clip(&layer.clip)?
                .translation_keys(layer.time, layer.looping)?;
            self.write_translations(values, keys, |from, to| lerp(from, to, weight))?;
        }
        Some(())
    }

    fn write_translations(
        &self,
        values: &mut [f32],
        (a, b, u): (&[f32], &[f32], f32),
        blend: impl Fn(f32, f32) -> f32,
    ) -> Option<()> {
        let (animated, tail) = values.split_at_mut_checked(a.len())?;
        // 端点直接取键，避免 lerp 对有符号零和极大值的额外运算。
        if std::ptr::eq(a, b) {
            for (dest, &value) in animated.iter_mut().zip(a) {
                *dest = blend(*dest, value);
            }
        } else {
            for ((dest, &left), &right) in animated.iter_mut().zip(a).zip(b) {
                *dest = blend(*dest, lerp(left, right, u));
            }
        }
        for (xyz, node) in tail.chunks_exact_mut(3).zip(&self.nodes[a.len() / 3..]) {
            for (dest, value) in xyz.iter_mut().zip(node.translation) {
                *dest = blend(*dest, value);
            }
        }
        Some(())
    }
}
