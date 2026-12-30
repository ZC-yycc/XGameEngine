//! 关键帧布局和 TRS 采样。输出访问器的组序只在这里解释。

use xgc_world::CubicSplineSegment;

use super::{
    lerp, normalize_quat, slerp, AnimationChannel, AnimationPath, Interpolation, MorphWeightChannel,
};

impl super::AnimationClip {
    /// 时间轴用运行时同一插值器读节点局部通道，避免把旋转当成四条线性曲线。
    pub fn sample_channel(&self, index: usize, time: f32) -> Option<[f32; 4]> {
        if !time.is_finite() {
            return None;
        }
        self.channels.get(index)?.sample(time)
    }

    pub fn sample_weights(&self, index: usize, time: f32) -> Option<Vec<f32>> {
        if !time.is_finite() {
            return None;
        }
        self.weights.get(index)?.sample(time)
    }
}

impl AnimationChannel {
    pub(in crate::glb) fn has_complete_keys(&self) -> bool {
        !self.times.is_empty() && self.values.len() == self.times.len() * self.frame_len()
    }

    fn frame_len(&self) -> usize {
        self.interpolation.values_per_key() * self.path.components()
    }

    fn frame_start(&self, key: usize) -> usize {
        key * self.frame_len()
    }

    fn value_start(&self, key: usize) -> usize {
        let value_slot = usize::from(self.interpolation == Interpolation::CubicSpline);
        self.frame_start(key) + value_slot * self.path.components()
    }

    fn read_components<const N: usize>(&self, start: usize) -> [f32; N] {
        let components = self.path.components();
        let mut out = [0.0; N];
        out[..components].copy_from_slice(&self.values[start..start + components]);
        out
    }

    pub(in crate::glb) fn key_value<const N: usize>(&self, key: usize) -> [f32; N] {
        self.read_components(self.value_start(key))
    }

    fn outgoing_start(&self, key: usize) -> usize {
        self.value_start(key) + self.path.components()
    }

    pub(in crate::glb) fn cubic_key<const N: usize>(&self, key: usize) -> [[f32; N]; 3] {
        [
            self.read_components(self.frame_start(key)),
            self.key_value(key),
            self.read_components(self.outgoing_start(key)),
        ]
    }

    pub(super) fn sample(&self, time: f32) -> Option<[f32; 4]> {
        if !self.has_complete_keys() {
            return None;
        }
        if self.interpolation == Interpolation::CubicSpline {
            return Some(self.sample_cubic(time));
        }
        let last = self.times.len() - 1;
        if time <= self.times[0] {
            return Some(self.key_value(0));
        }
        if time >= self.times[last] {
            return Some(self.key_value(last));
        }
        let mut index = 0;
        while index + 1 < self.times.len() && self.times[index + 1] <= time {
            index += 1;
        }
        let (start, end) = (self.times[index], self.times[index + 1]);
        let u = if end > start {
            (time - start) / (end - start)
        } else {
            0.0
        };
        let a = self.key_value(index);
        if self.interpolation == Interpolation::Step {
            return Some(a);
        }
        let b = self.key_value(index + 1);
        Some(match self.path {
            AnimationPath::Rotation => slerp(a, b, u),
            _ => [
                lerp(a[0], b[0], u),
                lerp(a[1], b[1], u),
                lerp(a[2], b[2], u),
                0.0,
            ],
        })
    }

    /// 使用调用方已经为同一时间轴定位好的关键帧段采样。
    ///
    /// 共享时间轴的剪辑会在每帧只做一次段定位，其余通道仍沿用这里的逐通道
    /// 插值和数据校验。时间轴不共享时继续走 [`Self::sample`]。
    pub(super) fn sample_segment(&self, segment: &CubicSplineSegment) -> Option<[f32; 4]> {
        if !self.has_complete_keys() {
            return None;
        }
        if self.interpolation == Interpolation::CubicSpline {
            return Some(self.sample_cubic_segment(segment));
        }
        let a = self.key_value(segment.lower);
        if segment.lower == segment.upper || self.interpolation == Interpolation::Step {
            return Some(a);
        }
        let b = self.key_value(segment.upper);
        let u = segment.fraction;
        Some(match self.path {
            AnimationPath::Rotation => slerp(a, b, u),
            _ => [
                lerp(a[0], b[0], u),
                lerp(a[1], b[1], u),
                lerp(a[2], b[2], u),
                0.0,
            ],
        })
    }

    fn sample_cubic(&self, time: f32) -> [f32; 4] {
        let segment = CubicSplineSegment::at(&self.times, time);
        self.sample_cubic_segment(&segment)
    }

    fn sample_cubic_segment(&self, segment: &CubicSplineSegment) -> [f32; 4] {
        let a = self.key_value(segment.lower);
        if segment.lower == segment.upper {
            return match self.path {
                AnimationPath::Rotation => normalize_quat(a),
                _ => a,
            };
        }
        let b = self.key_value(segment.upper);
        let value = segment.sample(
            a,
            self.read_components(self.outgoing_start(segment.lower)),
            b,
            self.read_components(self.frame_start(segment.upper)),
        );
        if self.path != AnimationPath::Rotation {
            return value;
        }
        // 分量插值会离开单位球，近零长度时用端点走短弧，防止把无效旋转写入矩阵。
        let length_squared = value
            .iter()
            .map(|component| component * component)
            .sum::<f32>();
        if length_squared.is_finite() && length_squared > 1e-12 {
            normalize_quat(value)
        } else {
            slerp(a, b, segment.fraction)
        }
    }
}

impl MorphWeightChannel {
    pub(in crate::glb) fn has_complete_keys(&self) -> bool {
        self.target_count > 0
            && !self.times.is_empty()
            && self.values.len()
                == self.times.len() * self.interpolation.values_per_key() * self.target_count
    }

    fn frame_len(&self) -> usize {
        self.interpolation.values_per_key() * self.target_count
    }

    fn frame_start(&self, key: usize) -> usize {
        key * self.frame_len()
    }

    fn value_start(&self, key: usize) -> usize {
        let value_slot = usize::from(self.interpolation == Interpolation::CubicSpline);
        self.frame_start(key) + value_slot * self.target_count
    }

    fn key_value(&self, key: usize, target: usize) -> f32 {
        self.values[self.value_start(key) + target]
    }

    pub(super) fn sample(&self, time: f32) -> Option<Vec<f32>> {
        if !self.has_complete_keys() {
            return None;
        }
        let mut out = vec![0.0; self.target_count];
        if self.interpolation == Interpolation::CubicSpline {
            let segment = CubicSplineSegment::at(&self.times, time);
            if segment.lower == segment.upper {
                for (target, slot) in out.iter_mut().enumerate() {
                    *slot = self.key_value(segment.lower, target);
                }
                return Some(out);
            }
            let start_key = self.frame_start(segment.lower);
            let end_key = self.frame_start(segment.upper);
            let lower_value = self.value_start(segment.lower);
            let upper_value = self.value_start(segment.upper);
            for (target, slot) in out.iter_mut().enumerate() {
                *slot = segment.sample(
                    [self.values[lower_value + target]],
                    [self.values[start_key + target]],
                    [self.values[upper_value + target]],
                    [self.values[end_key + target]],
                )[0];
            }
            return Some(out);
        }
        let last = self.times.len() - 1;
        if time <= self.times[0] {
            for (target, slot) in out.iter_mut().enumerate() {
                *slot = self.key_value(0, target);
            }
            return Some(out);
        }
        if time >= self.times[last] {
            for (target, slot) in out.iter_mut().enumerate() {
                *slot = self.key_value(last, target);
            }
            return Some(out);
        }
        let mut index = 0;
        while index + 1 < self.times.len() && self.times[index + 1] <= time {
            index += 1;
        }
        if self.interpolation == Interpolation::Step {
            for (target, slot) in out.iter_mut().enumerate() {
                *slot = self.key_value(index, target);
            }
            return Some(out);
        }
        let start = self.times[index];
        let end = self.times[index + 1];
        let u = if end > start {
            (time - start) / (end - start)
        } else {
            0.0
        };
        for (target, slot) in out.iter_mut().enumerate() {
            *slot = lerp(
                self.key_value(index, target),
                self.key_value(index + 1, target),
                u,
            );
        }
        Some(out)
    }
}

#[cfg(test)]
mod tests {
    use super::{AnimationChannel, AnimationPath, CubicSplineSegment, Interpolation};

    fn channel(interpolation: Interpolation, path: AnimationPath) -> AnimationChannel {
        let components = path.components();
        let values = match interpolation {
            Interpolation::Linear | Interpolation::Step => {
                (0..2 * components).map(|index| index as f32).collect()
            }
            Interpolation::CubicSpline => {
                vec![0.0; 2 * interpolation.values_per_key() * components]
            }
        };
        AnimationChannel {
            node: 0,
            path,
            interpolation,
            times: vec![0.0, 1.0],
            values,
        }
    }

    #[test]
    fn shared_segment_matches_channel_sampling_for_linear_and_step() {
        for interpolation in [Interpolation::Linear, Interpolation::Step] {
            let channel = channel(interpolation, AnimationPath::Translation);
            for time in [-1.0, 0.0, 0.25, 1.0, 2.0] {
                let segment = CubicSplineSegment::at(&channel.times, time);
                assert_eq!(
                    channel.sample(time),
                    channel.sample_segment(&segment),
                    "{interpolation:?} at {time}"
                );
            }
        }
    }

    #[test]
    fn shared_segment_matches_channel_sampling_for_cubic_rotation() {
        let channel = channel(Interpolation::CubicSpline, AnimationPath::Rotation);
        for time in [-1.0, 0.0, 0.25, 1.0, 2.0] {
            let segment = CubicSplineSegment::at(&channel.times, time);
            assert_eq!(
                channel.sample(time),
                channel.sample_segment(&segment),
                "cubic rotation at {time}"
            );
        }
    }
}
