//! 原生动画剪辑的采样与变换写入。资产读盘统一由宿主负责。

use std::collections::BTreeMap;

use serde::Deserialize;

use xgc_base::EntityKey;
use xgc_world::{Animator, Bone, Component, Transform, World, WriteSet};

use super::{System, SystemAccess};

pub(crate) mod joints;
use joints::descendant_of;
pub use joints::JointTrack;

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct TranslationKey {
    pub time: f32,
    pub value: [f32; 3],
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct RotationKey {
    pub time: f32,
    pub value: [f32; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize)]
pub struct ScaleKey {
    pub time: f32,
    pub value: [f32; 3],
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
pub struct AnimationClip {
    pub name: String,
    pub duration: f32,
    pub translation: Vec<TranslationKey>,
    pub rotation: Vec<RotationKey>,
    pub scale: Vec<ScaleKey>,
    pub joints: Vec<JointTrack>,
}

impl AnimationClip {
    pub fn to_ron(&self) -> Result<String, String> {
        ron::ser::to_string_pretty(self, ron::ser::PrettyConfig::default())
            .map_err(|err| err.to_string())
    }

    /// 变换文件必须可确定采样。拒绝重叠时间、无效四元数和越过末端的关键帧。
    pub fn validate_transform(&self) -> Result<(), String> {
        let duration = self.duration;
        if self.name.trim().is_empty()
            || !duration.is_finite()
            || duration <= 0.
            || !self.joints.is_empty()
            || (self.translation.is_empty() && self.rotation.is_empty() && self.scale.is_empty())
        {
            return Err("Invalid transform clip name, duration or channels".into());
        }
        let valid = |t: f32| (0. ..=duration).contains(&t);
        let finite = |v: &[f32]| v.iter().all(|x| x.is_finite());
        if self
            .translation
            .iter()
            .any(|k| !valid(k.time) || !finite(&k.value))
            || self.rotation.iter().any(|k| {
                !valid(k.time)
                    || !finite(&k.value)
                    || !(0.999..=1.001).contains(&k.value.iter().map(|v| v * v).sum::<f32>())
            })
            || self
                .scale
                .iter()
                .any(|k| !valid(k.time) || !finite(&k.value))
            || self.translation.windows(2).any(|p| p[0].time >= p[1].time)
            || self.rotation.windows(2).any(|p| p[0].time >= p[1].time)
            || self.scale.windows(2).any(|p| p[0].time >= p[1].time)
        {
            return Err("Invalid transform key or duplicate time".into());
        }
        Ok(())
    }

    /// 关键帧按时间排序；NaN 时间被丢弃，保证采样确定性。
    pub fn new(name: impl Into<String>, duration: f32, keys: Vec<TranslationKey>) -> Self {
        let mut translation: Vec<_> = keys
            .into_iter()
            .filter(|key| key.time.is_finite())
            .collect();
        translation.sort_by(|a, b| a.time.total_cmp(&b.time));
        Self {
            name: name.into(),
            duration: duration.max(0.0),
            translation,
            rotation: Vec::new(),
            scale: Vec::new(),
            joints: Vec::new(),
        }
    }

    pub fn sample_translation(&self, time: f32) -> [f32; 3] {
        let Some(first) = self.translation.first() else {
            return [0.0; 3];
        };
        let last = self.translation.last().unwrap();
        if !time.is_finite() || time <= first.time {
            return first.value;
        }
        if time >= last.time {
            return last.value;
        }
        let upper = self.translation.partition_point(|key| key.time <= time);
        let left = &self.translation[upper - 1];
        let right = &self.translation[upper];
        let span = right.time - left.time;
        let t = if span > f32::EPSILON {
            (time - left.time) / span
        } else {
            0.0
        };
        [
            left.value[0] + (right.value[0] - left.value[0]) * t,
            left.value[1] + (right.value[1] - left.value[1]) * t,
            left.value[2] + (right.value[2] - left.value[2]) * t,
        ]
    }

    /// 循环采样：duration > 0 时对时间取模，否则等价 `sample_translation`。
    pub fn sample_looped(&self, time: f32) -> [f32; 3] {
        if self.duration > 0.0 {
            self.sample_translation(time.rem_euclid(self.duration))
        } else {
            self.sample_translation(time)
        }
    }

    pub fn with_rotation(mut self, keys: Vec<RotationKey>) -> Self {
        self.rotation = keys
            .into_iter()
            .filter(|key| key.time.is_finite())
            .collect();
        self.rotation.sort_by(|a, b| a.time.total_cmp(&b.time));
        self
    }

    pub fn with_joints(mut self, joints: Vec<JointTrack>) -> Self {
        self.joints = joints;
        self
    }

    pub fn with_scale(mut self, keys: Vec<ScaleKey>) -> Self {
        self.scale = keys
            .into_iter()
            .filter(|key| key.time.is_finite())
            .collect();
        self.scale.sort_by(|a, b| a.time.total_cmp(&b.time));
        self
    }

    /// 旋转关键帧 slerp；没有关键帧时返回单位四元数。
    pub fn sample_rotation(&self, time: f32) -> [f32; 4] {
        let Some(first) = self.rotation.first() else {
            return [0.0, 0.0, 0.0, 1.0];
        };
        let last = self.rotation.last().unwrap();
        if !time.is_finite() || time <= first.time {
            return normalize_quat(first.value);
        }
        if time >= last.time {
            return normalize_quat(last.value);
        }
        let upper = self.rotation.partition_point(|key| key.time <= time);
        let left = &self.rotation[upper - 1];
        let right = &self.rotation[upper];
        let span = right.time - left.time;
        let t = if span > f32::EPSILON {
            (time - left.time) / span
        } else {
            0.0
        };
        slerp(left.value, right.value, t)
    }

    pub fn sample_scale(&self, time: f32) -> [f32; 3] {
        let Some(first) = self.scale.first() else {
            return [1.0; 3];
        };
        let last = self.scale.last().unwrap();
        if !time.is_finite() || time <= first.time {
            return first.value;
        }
        if time >= last.time {
            return last.value;
        }
        let upper = self.scale.partition_point(|key| key.time <= time);
        let left = &self.scale[upper - 1];
        let right = &self.scale[upper];
        let span = right.time - left.time;
        let t = if span > f32::EPSILON {
            (time - left.time) / span
        } else {
            0.0
        };
        [
            left.value[0] + (right.value[0] - left.value[0]) * t,
            left.value[1] + (right.value[1] - left.value[1]) * t,
            left.value[2] + (right.value[2] - left.value[2]) * t,
        ]
    }

    pub fn sample_looped_rotation(&self, time: f32) -> [f32; 4] {
        self.sample_rotation(loop_time(time, self.duration))
    }

    pub fn sample_looped_scale(&self, time: f32) -> [f32; 3] {
        self.sample_scale(loop_time(time, self.duration))
    }
}

fn loop_time(time: f32, duration: f32) -> f32 {
    if duration > 0.0 {
        time.rem_euclid(duration)
    } else {
        time
    }
}

fn normalize_quat(mut q: [f32; 4]) -> [f32; 4] {
    let len = (q[0] * q[0] + q[1] * q[1] + q[2] * q[2] + q[3] * q[3]).sqrt();
    if len <= f32::EPSILON {
        return [0.0, 0.0, 0.0, 1.0];
    }
    for value in &mut q {
        *value /= len;
    }
    q
}

pub fn slerp(mut a: [f32; 4], mut b: [f32; 4], t: f32) -> [f32; 4] {
    a = normalize_quat(a);
    b = normalize_quat(b);
    let mut dot = a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3];
    if dot < 0.0 {
        for value in &mut b {
            *value = -*value;
        }
        dot = -dot;
    }
    if dot > 0.9995 {
        let mut out = [0.0; 4];
        for index in 0..4 {
            out[index] = a[index] + (b[index] - a[index]) * t;
        }
        return normalize_quat(out);
    }
    let theta = dot.clamp(-1.0, 1.0).acos();
    let sin_theta = theta.sin();
    let wa = ((1.0 - t) * theta).sin() / sin_theta;
    let wb = (t * theta).sin() / sin_theta;
    normalize_quat([
        a[0] * wa + b[0] * wb,
        a[1] * wa + b[1] * wb,
        a[2] * wa + b[2] * wb,
        a[3] * wa + b[3] * wb,
    ])
}

/// `base * sample` 的 Hamilton 积，用于把剪辑旋转叠到基础姿态上。
pub fn mul_quat(base: [f32; 4], sample: [f32; 4]) -> [f32; 4] {
    normalize_quat([
        base[3] * sample[0] + base[0] * sample[3] + base[1] * sample[2] - base[2] * sample[1],
        base[3] * sample[1] - base[0] * sample[2] + base[1] * sample[3] + base[2] * sample[0],
        base[3] * sample[2] + base[0] * sample[1] - base[1] * sample[0] + base[2] * sample[3],
        base[3] * sample[3] - base[0] * sample[0] - base[1] * sample[1] - base[2] * sample[2],
    ])
}

#[derive(Debug, Deserialize)]
struct ClipFile {
    name: String,
    #[serde(default)]
    duration: f32,
    #[serde(default)]
    translation: Vec<KeyFile>,
    #[serde(default)]
    rotation: Vec<RotationFile>,
    #[serde(default)]
    scale: Vec<ScaleFile>,
    #[serde(default)]
    joints: Vec<JointFile>,
}

#[derive(Debug, Deserialize)]
struct JointFile {
    joint: u32,
    #[serde(default)]
    translation: Vec<KeyFile>,
    #[serde(default)]
    rotation: Vec<RotationFile>,
    #[serde(default)]
    scale: Vec<ScaleFile>,
}

#[derive(Debug, Deserialize)]
struct RotationFile {
    time: f32,
    value: [f32; 4],
}

#[derive(Debug, Deserialize)]
struct ScaleFile {
    time: f32,
    value: [f32; 3],
}

#[derive(Debug, Deserialize)]
struct KeyFile {
    time: f32,
    value: [f32; 3],
}

/// RON 剪辑文件 → `AnimationClip`；字段缺失按默认值。
pub fn load_clip_ron(text: &str) -> Result<AnimationClip, String> {
    let file: ClipFile = ron::from_str(text).map_err(|err| format!("剪辑解析失败：{err}"))?;
    if !file.duration.is_finite()
        || file.translation.iter().any(|k| !k.time.is_finite())
        || file.rotation.iter().any(|k| !k.time.is_finite())
        || file.scale.iter().any(|k| !k.time.is_finite())
    {
        return Err("剪辑时长与关键帧时间必须有限".into());
    }
    let keys = file
        .translation
        .into_iter()
        .map(|key| TranslationKey {
            time: key.time,
            value: key.value,
        })
        .collect();
    let rotation = file
        .rotation
        .into_iter()
        .map(|key| RotationKey {
            time: key.time,
            value: key.value,
        })
        .collect();
    let scale = file
        .scale
        .into_iter()
        .map(|key| ScaleKey {
            time: key.time,
            value: key.value,
        })
        .collect();
    let joints = file
        .joints
        .into_iter()
        .map(|joint| JointTrack {
            joint: joint.joint,
            translation: joint
                .translation
                .into_iter()
                .map(|key| TranslationKey {
                    time: key.time,
                    value: key.value,
                })
                .collect(),
            rotation: joint
                .rotation
                .into_iter()
                .map(|key| RotationKey {
                    time: key.time,
                    value: key.value,
                })
                .collect(),
            scale: joint
                .scale
                .into_iter()
                .map(|key| ScaleKey {
                    time: key.time,
                    value: key.value,
                })
                .collect(),
        })
        .collect();
    Ok(AnimationClip::new(file.name, file.duration, keys)
        .with_rotation(rotation)
        .with_scale(scale)
        .with_joints(joints))
}

/// 按名字索引的剪辑库；BTreeMap 保证遍历 / 导出顺序确定。
#[derive(Clone, Debug, Default)]
pub struct AnimationLibrary {
    clips: BTreeMap<String, AnimationClip>,
    /// 资产引用按路径或 GUID 区分，不能用片名命中其他实体的同名模型动画。
    files: BTreeMap<String, AnimationClip>,
}

impl AnimationLibrary {
    pub fn bind_file(&mut self, reference: String, clip: AnimationClip) {
        self.files.insert(reference, clip);
    }

    pub fn file(&self, reference: &str) -> Option<&AnimationClip> {
        self.files.get(reference)
    }
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&mut self, clip: AnimationClip) -> Option<AnimationClip> {
        let name = clip.name.clone();
        self.clips.insert(name, clip)
    }

    pub fn get(&self, name: &str) -> Option<&AnimationClip> {
        self.clips.get(name)
    }

    pub fn len(&self) -> usize {
        self.clips.len() + self.files.len()
    }

    pub fn is_empty(&self) -> bool {
        self.clips.is_empty() && self.files.is_empty()
    }

    pub fn sample_looped(&self, name: &str, time: f32) -> Option<[f32; 3]> {
        self.get(name).map(|clip| clip.sample_looped(time))
    }

    /// 扫描目录下的 `.ron` 剪辑文件；按路径排序保证确定性，坏文件只记录不中止。
    pub fn load_dir(dir: &std::path::Path) -> Result<(Self, Vec<String>), String> {
        let entries = std::fs::read_dir(dir)
            .map_err(|err| format!("读取剪辑目录 {} 失败：{err}", dir.display()))?;
        let mut paths = Vec::new();
        for entry in entries {
            let path = entry
                .map_err(|err| format!("读取剪辑目录项失败：{err}"))?
                .path();
            if path.extension().is_some_and(|ext| ext == "ron") {
                paths.push(path);
            }
        }
        paths.sort();
        let mut library = Self::new();
        let mut issues = Vec::new();
        for path in paths {
            let text = match std::fs::read_to_string(&path) {
                Ok(text) => text,
                Err(err) => {
                    issues.push(format!("{}: 读取失败：{err}", path.display()));
                    continue;
                }
            };
            match load_clip_ron(&text) {
                Ok(clip) => {
                    library.insert(clip);
                }
                Err(err) => issues.push(format!("{}: {err}", path.display())),
            }
        }
        Ok((library, issues))
    }

    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.clips.keys().map(String::as_str)
    }
}

/// 把剪辑平移关键帧写到 Transform：位置 = base_position + 采样偏移。
#[derive(Clone, Debug, Default)]
pub struct AnimationPlaybackSystem {
    pub library: AnimationLibrary,
}

impl AnimationPlaybackSystem {
    /// 采样本帧要写的根 / 关节变换；只读世界，串行与并行路径共用。
    fn collect(&self, world: &World) -> (Vec<PoseWrite>, Vec<PoseWrite>) {
        let mut samples = Vec::new();
        let mut roots = Vec::new();
        world.for_each::<Animator>(|key, animator| {
            let file = !animator.transform_clip.is_empty();
            let source = if file {
                self.library.file(&animator.transform_clip)
            } else {
                self.library.get(&animator.clip)
            };
            let Some(clip) = source else {
                return;
            };
            let time = if animator.looping {
                loop_time(animator.time, clip.duration)
            } else {
                animator.time
            };
            let offset = clip.sample_translation(time);
            let sample_scale = clip.sample_scale(time);
            let base = animator.base_position;
            let mut position = [
                base[0] + offset[0],
                base[1] + offset[1],
                base[2] + offset[2],
            ];
            let mut rotation = mul_quat(animator.base_rotation, clip.sample_rotation(time));
            let mut scale = [
                animator.base_scale[0] * sample_scale[0],
                animator.base_scale[1] * sample_scale[1],
                animator.base_scale[2] * sample_scale[2],
            ];
            if !file && animator.blend_duration > 0.0 && !animator.blend_from.is_empty() {
                if let Some(previous) = self.library.get(&animator.blend_from) {
                    let old_offset = previous.sample_looped(animator.time);
                    let old_rotation = mul_quat(
                        animator.base_rotation,
                        previous.sample_looped_rotation(animator.time),
                    );
                    let old_scale = previous.sample_looped_scale(animator.time);
                    let t = (animator.blend_elapsed / animator.blend_duration).clamp(0.0, 1.0);
                    for axis in 0..3 {
                        let old = base[axis] + old_offset[axis];
                        position[axis] = old + (position[axis] - old) * t;
                        let old = animator.base_scale[axis] * old_scale[axis];
                        scale[axis] = old + (scale[axis] - old) * t;
                    }
                    rotation = slerp(old_rotation, rotation, t);
                }
            }
            samples.push((key, position, rotation, scale));
            if clip.joints.is_empty() {
                return;
            }
            if let Some(id) = world.entity(key) {
                roots.push((key, id, animator.clip.clone(), animator.time));
            }
        });
        let mut bones = Vec::new();
        for (root_key, root_id, clip_name, time) in roots {
            let Some(clip) = self.library.get(&clip_name) else {
                continue;
            };
            if clip.joints.is_empty() {
                continue;
            }
            world.for_each::<Bone>(|bone_key, bone| {
                if bone_key == root_key || !descendant_of(world, bone_key, root_id) {
                    return;
                }
                if let Some((position, rotation, scale)) =
                    clip.sample_joint_looped(bone.index, time)
                {
                    bones.push((bone_key, position, rotation, scale));
                }
            });
        }
        (samples, bones)
    }
}

type PoseWrite = (EntityKey, [f32; 3], [f32; 4], [f32; 3]);

impl System for AnimationPlaybackSystem {
    fn runs_after_host(&self) -> bool {
        true
    }

    fn name(&self) -> &'static str {
        "animation_apply"
    }

    fn access(&self) -> SystemAccess {
        SystemAccess {
            // 采样根变换要沿 Parent 链判断后代（读 Bone / Parent），关节钟走 Bone。
            reads: vec![Animator::ID, Bone::ID, xgc_world::Parent::ID],
            writes: vec![Transform::ID],
        }
    }

    fn supports_parted(&self) -> bool {
        true
    }

    fn run_parted(&mut self, world: &World, writes: &mut WriteSet, _dt: f32) {
        let (samples, bones) = self.collect(world);
        for (key, position, rotation, scale) in samples.into_iter().chain(bones) {
            if let Some(transform) = writes.get_mut::<Transform>(key) {
                transform.position = position;
                transform.rotation = rotation;
                transform.scale = scale;
            }
        }
    }

    fn run(&mut self, world: &mut World, _dt: f32) {
        let (samples, bones) = self.collect(world);
        for (key, position, rotation, scale) in samples.into_iter().chain(bones) {
            if let Some(transform) = world.get_mut::<Transform>(key) {
                transform.position = position;
                transform.rotation = rotation;
                transform.scale = scale;
            }
        }
    }
}
