//! 取主通道使用的顶点和索引，按前后两帧真实绘制方式选择运动管线。
use super::*;

pub(super) struct Draw<'a> {
    pub path: Path,
    pub range: std::ops::Range<u32>,
    current: &'a wgpu::Buffer,
    previous: Option<wgpu::BufferSlice<'a>>,
    index: Option<&'a crate::GpuIndexBuffer>,
    count: u32,
    bones: Option<(&'a GpuSkinMesh, Option<usize>, Option<usize>)>,
}

impl<'a> Draw<'a> {
    pub fn rigid(mesh: &'a crate::GpuMesh, range: std::ops::Range<u32>) -> Self {
        Self {
            path: Path::Rigid,
            range,
            current: &mesh.vertex_buffer,
            previous: None,
            index: mesh.index_buffer.as_ref(),
            count: if mesh.index_buffer.is_some() {
                mesh.indices
            } else {
                mesh.vertices
            },
            bones: None,
        }
    }

    pub fn deform(
        g: &Geometry<'a>,
        now: &Pose,
        old: &Pose,
        saved: Option<&'a wgpu::Buffer>,
        instance: u32,
    ) -> Option<Self> {
        let key = &now.model;
        let range = instance..instance + 1;
        let mut draw = match now.source() {
            Source::Joints(slot) => {
                let mesh = g.skins.get(key)?;
                let index = mesh.shadow_index_buffer();
                Self {
                    path: Path::ToBones,
                    range,
                    current: mesh.shadow_buffers().0,
                    previous: None,
                    index,
                    count: if index.is_some() {
                        mesh.shadow_indices()
                    } else {
                        mesh.shadow_vertices()
                    },
                    bones: Some((mesh, Some(slot), None)),
                }
            }
            source => {
                let name = matches!(source, Source::Positions(..))
                    .then(|| morph::deformation_key(now.entity, key));
                let mesh = g.gpu.get(name.as_deref().unwrap_or(key))?;
                let mut draw = Self::rigid(mesh, range);
                draw.path = Path::Shape;
                draw
            }
        };
        draw.previous = Some(match old.source() {
            Source::Base => g.gpu.get(key)?.vertex_buffer.slice(..),
            Source::Positions(offset, end) => saved?.slice(offset..end),
            Source::Joints(slot) => {
                let mesh = g.skins.get(key)?;
                let current = draw.bones.and_then(|(_, row, _)| row);
                draw.path = if current.is_some() {
                    Path::Bones
                } else {
                    Path::FromBones
                };
                draw.bones = Some((mesh, current, Some(slot)));
                mesh.shadow_buffers().0.slice(..)
            }
        });
        Some(draw)
    }

    pub fn render(
        self,
        pass: &mut wgpu::RenderPass<'_>,
        g: &Geometry<'_>,
        last: Option<&UniformArena>,
    ) {
        if let Some(previous) = self.previous {
            pass.set_vertex_buffer(2, previous);
        }
        if let Some((mesh, now, prior)) = self.bones {
            let (_, indices, weights) = mesh.shadow_buffers();
            pass.set_vertex_buffer(3, indices.slice(..));
            pass.set_vertex_buffer(4, weights.slice(..));
            let current = now.map(|slot| (&g.skinned.unwrap().palette, slot));
            let previous = prior.map(|slot| (last.unwrap(), slot));
            // 两种过渡入口只读取一侧的骨骼。共用布局的空位绑定同一有效槽。
            for (set, (arena, slot)) in [
                (1, current.or(previous).unwrap()),
                (2, previous.or(current).unwrap()),
            ] {
                pass.set_bind_group(set, arena.bind(), &[arena.offset(slot)]);
            }
        }
        pass.set_vertex_buffer(0, self.current.slice(..));
        if let Some(index) = self.index {
            index.bind(pass);
            pass.draw_indexed(0..self.count, 0, self.range);
        } else {
            pass.draw(0..self.count, self.range);
        }
    }
}
