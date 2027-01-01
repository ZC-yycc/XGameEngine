//! 视口独立的运动历史。位置和关节都取自主通道已经上传的数据。
use super::*;
use crate::skinned::MAX_JOINTS_BYTES;

#[derive(Clone, Copy)]
pub(super) enum Source {
    Base,
    Positions(u64, u64),
    Joints(usize),
}

struct Deformation {
    source: Source,
    weights: Option<Vec<f32>>,
    joints: Option<Vec<Mat4>>,
}

pub(super) struct Pose {
    pub entity: EntityId,
    pub model: Arc<str>,
    pub matrix: Mat4,
    deformation: Option<Box<Deformation>>,
}

impl Pose {
    pub fn source(&self) -> Source {
        self.deformation.as_ref().map_or(Source::Base, |d| d.source)
    }

    pub fn moved(&self, old: &Self) -> bool {
        self.matrix != old.matrix
            || match (&self.deformation, &old.deformation) {
                (None, None) => false,
                (Some(a), Some(b)) => a.weights != b.weights || a.joints != b.joints,
                _ => true,
            }
    }
}

#[derive(Default)]
pub(super) struct Capture<'a> {
    copies: Vec<(&'a wgpu::Buffer, u64)>,
    size: u64,
    slot: usize,
    plain: Option<&'a str>,
}

impl<'a> Capture<'a> {
    pub fn record(&mut self, g: &Geometry<'a>, index: usize, limit: u64) -> Option<Pose> {
        let item = &g.list.items[index];
        let key = item.model.as_ref();
        let mut pose = Pose {
            entity: item.entity,
            model: item.model.clone(),
            matrix: item.transform,
            deformation: None,
        };
        let (source, weights) = if g.skin_rows.get(self.slot) == Some(&index) {
            let source = Source::Joints(self.slot);
            self.slot += 1;
            (source, None)
        } else {
            if item.pose.is_none() && self.plain == Some(key) {
                return Some(pose);
            }
            let mesh = g.cpu.resident(key)?;
            if item.pose.is_none() && mesh.morph.is_none() {
                self.plain = Some(key);
                return Some(pose);
            }
            let weights =
                morph::effective_weights(mesh, item).filter(|w| morph::has_displacement(Some(w)));
            if weights.is_none() && item.pose.is_none() {
                return Some(pose);
            }
            let input = g.gpu.get(&morph::deformation_key(item.entity, key))?;
            let bytes = u64::from(input.vertices) * 12;
            if bytes == 0
                || input.vertices as usize != mesh.positions.len()
                || self.size + bytes > limit
            {
                return None;
            }
            let offset = self.size;
            self.size += bytes;
            self.copies.push((&input.vertex_buffer, bytes));
            (Source::Positions(offset, self.size), weights)
        };
        pose.deformation = Some(Box::new(Deformation {
            source,
            weights,
            joints: item.pose.clone(),
        }));
        Some(pose)
    }

    // 先让运动通道读旧数据，再在同一个命令编码器里覆盖。首帧也保存，以供第二帧使用。
    pub fn save(
        self,
        gpu: &GpuContext,
        encoder: &mut wgpu::CommandEncoder,
        g: &Geometry<'_>,
        motion: &mut Motion,
    ) {
        if self.size != 0 {
            if motion
                .positions
                .as_ref()
                .is_none_or(|b| b.size() < self.size)
            {
                motion.positions = Some(instances(gpu.device(), self.size));
            }
            let mut offset = 0;
            for (input, size) in self.copies {
                encoder.copy_buffer_to_buffer(
                    input,
                    0,
                    motion.positions.as_ref().unwrap(),
                    offset,
                    size,
                );
                offset += size;
            }
        }
        debug_assert_eq!(self.slot, g.skin_rows.len());
        if self.slot != 0 {
            let skin = g.skinned.unwrap();
            motion
                .joints
                .get_or_insert_with(|| {
                    UniformArena::new(gpu, "xgc-previous-bones", MAX_JOINTS_BYTES as u64)
                })
                .snapshot(
                    gpu,
                    encoder,
                    &skin.program.joints_layout,
                    &skin.palette,
                    self.slot,
                );
        }
    }
}
