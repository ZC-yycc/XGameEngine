//! 把 `animation.animator` 采样成蒙皮 palette 输入（`DrawItem.pose`）。
//!
//! 旧引擎的 glTF 动画在渲染内部的节点层级上；XGC 的迁移世界只有
//! `animation.animator`，没有骨骼实体。这里按 `Animator.clip` / `Animator.time`
//! 在模型自带的剪辑里采样，关节全局矩阵直接写回 `pose`——`palette_bytes` 会再乘
//! 逆绑定矩阵，与场景骨骼路径共用同一套 GPU 蒙皮。
//!
//! 场景骨骼姿态（`SkeletonPose`）优先：有它时 `build_draw_list` 不会填
//! `animation`，这里也不覆盖已有 pose。

use std::collections::HashMap;

use xgc_base::EntityId;

use super::assets::MeshCache;
use super::draw::{DrawItem, DrawList};
use super::glb::{
    AdditiveLayer, CrossfadeLayer, JointPoseInputs, LayerSample, PlayedClip, PoseScratch,
};
use super::gpu::GpuError;

struct PoseEntry {
    model: std::sync::Arc<str>,
    animation: Option<super::draw::AnimatorSample>,
    layers: Vec<LayerSample>,
    pose: Vec<[f32; 16]>,
}

impl PoseEntry {
    fn matches(&self, item: &DrawItem) -> bool {
        self.model == item.model
            && self.animation.as_ref() == item.animation.as_ref()
            && self.layers == item.layers
    }

    fn update_key(&mut self, item: &DrawItem) {
        self.model.clone_from(&item.model);
        match (&mut self.animation, &item.animation) {
            (Some(current), Some(next)) => current.clone_from(next),
            (None, Some(next)) => self.animation = Some(next.clone()),
            (Some(_), None) => self.animation = None,
            (None, None) => {}
        }
        if self.layers.len() != item.layers.len() {
            self.layers.resize_with(item.layers.len(), || LayerSample {
                mode: xgc_world::LayerMode::Override,
                clip: String::new(),
                time: 0.0,
                looping: true,
                weight: 0.0,
                fade: None,
                mask: Vec::new(),
            });
        }
        for (current, next) in self.layers.iter_mut().zip(&item.layers) {
            current.clone_from(next);
        }
    }
}

fn pose_key(item: &DrawItem) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    let write = |hash: &mut u64, bytes: &[u8]| {
        for byte in bytes {
            *hash = (*hash ^ u64::from(*byte)).wrapping_mul(0x100_0000_01b3);
        }
    };
    let write_str = |hash: &mut u64, value: &str| {
        write(hash, &(value.len() as u64).to_le_bytes());
        write(hash, value.as_bytes());
    };
    let write_f32 = |hash: &mut u64, value: f32| write(hash, &value.to_bits().to_le_bytes());
    write_str(&mut hash, &item.model);
    match item.animation.as_ref() {
        None => write(&mut hash, &[0]),
        Some(sample) => {
            write(&mut hash, &[1]);
            write_str(&mut hash, &sample.clip);
            write_f32(&mut hash, sample.time);
            write(&mut hash, &[u8::from(sample.looping)]);
            write_str(&mut hash, &sample.blend_from);
            write_f32(&mut hash, sample.blend_from_time);
            write(&mut hash, &[u8::from(sample.blend_from_looping)]);
            write_f32(&mut hash, sample.blend_elapsed);
            write_f32(&mut hash, sample.blend_duration);
            write_str(&mut hash, &sample.additive_clip);
            write_f32(&mut hash, sample.additive_weight);
            write_f32(&mut hash, sample.additive_time);
            write(&mut hash, &[u8::from(sample.additive_looping)]);
            write_str(&mut hash, &sample.root_motion_node);
            write(&mut hash, &sample.root_motion_axes.map(u8::from));
        }
    }
    write(&mut hash, &(item.layers.len() as u64).to_le_bytes());
    for layer in &item.layers {
        write(
            &mut hash,
            &[match layer.mode {
                xgc_world::LayerMode::Override => 0,
                xgc_world::LayerMode::Additive => 1,
            }],
        );
        write_str(&mut hash, &layer.clip);
        write_f32(&mut hash, layer.time);
        write(&mut hash, &[u8::from(layer.looping)]);
        write_f32(&mut hash, layer.weight);
        match layer.fade.as_ref() {
            None => write(&mut hash, &[0]),
            Some((clip, time, looping, alpha)) => {
                write(&mut hash, &[1]);
                write_str(&mut hash, clip);
                write_f32(&mut hash, *time);
                write(&mut hash, &[u8::from(*looping)]);
                write_f32(&mut hash, *alpha);
            }
        }
        write(&mut hash, &(layer.mask.len() as u64).to_le_bytes());
        for mask in &layer.mask {
            write_str(&mut hash, mask);
        }
    }
    hash
}

/// 动画姿态的跨帧工作区。局部姿态暂存按模型节点数复用，最终矩阵按实体 ID
/// 借回上一帧容量；同一帧里输入完全相同的角色共享一次姿态求解。
#[derive(Default)]
pub(crate) struct PoseCache {
    scratch: PoseScratch,
    poses: HashMap<EntityId, Vec<[f32; 16]>>,
    groups: HashMap<EntityId, usize>,
    lookup: HashMap<u64, usize>,
    entries: Vec<PoseEntry>,
    used: usize,
}

impl PoseCache {
    pub(crate) fn resolve(
        &mut self,
        meshes: &mut MeshCache,
        list: &mut DrawList,
    ) -> Result<(), GpuError> {
        self.used = 0;
        self.groups.clear();
        self.lookup.clear();
        for index in 0..list.items.len() {
            if list.items[index].pose.is_some() {
                continue;
            }
            let has_animation = list.items[index].animation.is_some();
            let has_layers = !list.items[index].layers.is_empty();
            if !has_animation && !has_layers {
                continue;
            }
            let model = list.items[index].model.as_ref();
            let Some(mesh) = meshes
                .get(model)
                .map_err(|err| GpuError::Mesh(err.to_string()))?
            else {
                continue;
            };

            // 形变权重只由基础剪辑驱动（旧端 `sample_morph_weights` 只取第一权重轨道，
            // 不随交叉淡入 / 叠加层混合）。它与骨骼姿态是两条独立路径，所以没有
            // `skin` 的模型也必须在这里得到动画权重，不能等到姿态求解成功后再写回。
            if let (Some(sample), Some(animations)) = (
                list.items[index].animation.as_ref(),
                mesh.animations.as_ref(),
            ) {
                if !sample.clip.is_empty() {
                    if let Some(weights) =
                        animations.morph_weights(&sample.clip, sample.time, sample.looping)
                    {
                        list.items[index].animated_morph = Some(weights);
                    }
                }
            }
            let (Some(skin), Some(animations)) = (&mesh.skin, &mesh.animations) else {
                continue;
            };

            let key = pose_key(&list.items[index]);
            let entry_index = self
                .lookup
                .get(&key)
                .copied()
                .filter(|slot| self.entries[*slot].matches(&list.items[index]))
                .or_else(|| {
                    (0..self.used).find(|slot| self.entries[*slot].matches(&list.items[index]))
                });
            let entry_index = match entry_index {
                Some(slot) => slot,
                None => {
                    let slot = self.used;
                    self.used += 1;
                    if slot == self.entries.len() {
                        self.entries.push(PoseEntry {
                            model: std::sync::Arc::clone(&list.items[index].model),
                            animation: None,
                            layers: Vec::new(),
                            pose: Vec::new(),
                        });
                    }
                    self.entries[slot].update_key(&list.items[index]);
                    self.entries[slot].pose.clear();
                    self.lookup.insert(key, slot);
                    let item = &list.items[index];
                    let sample = item.animation.as_ref();
                    let additive = sample
                        .filter(|sample| {
                            !sample.additive_clip.is_empty() && sample.additive_weight > 0.0
                        })
                        .map(|sample| AdditiveLayer {
                            clip: sample.additive_clip.as_str(),
                            time: sample.additive_time,
                            looping: sample.additive_looping,
                            weight: sample.additive_weight,
                        });
                    let crossfade = sample
                        .filter(|sample| {
                            !sample.blend_from.is_empty() && sample.blend_duration > 0.0
                        })
                        .map(|sample| CrossfadeLayer {
                            clip: sample.blend_from.as_str(),
                            time: sample.blend_from_time,
                            looping: sample.blend_from_looping,
                            alpha: (sample.blend_elapsed / sample.blend_duration).clamp(0.0, 1.0),
                        });
                    let root_motion = sample
                        .filter(|sample| !sample.root_motion_node.is_empty())
                        .map(|sample| (sample.root_motion_node.as_str(), sample.root_motion_axes));
                    let played = PlayedClip {
                        clip: sample.map(|sample| sample.clip.as_str()).unwrap_or(""),
                        time: sample.map(|sample| sample.time).unwrap_or(0.0),
                        looping: sample.is_none_or(|sample| sample.looping),
                        root_motion,
                    };
                    let _ = animations
                        .joint_pose_played_into(
                            JointPoseInputs {
                                played,
                                crossfade,
                                additive,
                                layers: &item.layers,
                                joint_nodes: &skin.joint_nodes,
                            },
                            &mut self.scratch,
                            &mut self.entries[slot].pose,
                        )
                        .is_some();
                    slot
                }
            };
            let entry = &self.entries[entry_index];
            let valid = !entry.pose.is_empty()
                && entry
                    .pose
                    .iter()
                    .all(|matrix| matrix.iter().all(|value| value.is_finite()));
            if !valid {
                continue;
            }
            let mut output = self
                .poses
                .remove(&list.items[index].entity)
                .unwrap_or_default();
            output.clear();
            output.extend_from_slice(&entry.pose);
            list.items[index].pose = Some(output);
            self.groups.insert(list.items[index].entity, entry_index);
        }
        list.refresh_pose_metadata();
        Ok(())
    }

    pub(crate) fn recycle(&mut self, list: &mut DrawList) {
        for item in &mut list.items {
            if let Some(pose) = item.pose.take() {
                self.poses.insert(item.entity, pose);
            }
        }
    }

    pub(crate) fn group(&self, entity: EntityId) -> Option<usize> {
        self.groups.get(&entity).copied()
    }
}

pub(crate) fn resolve(
    meshes: &mut MeshCache,
    list: &mut DrawList,
    cache: &mut PoseCache,
) -> Result<(), GpuError> {
    cache.resolve(meshes, list)
}
