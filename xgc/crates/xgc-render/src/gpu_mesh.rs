//! GPU 网格缓存：模型字符串 → 顶点 / UV / 索引缓冲 + 贴图绑定组，跨帧复用。
//!
//! 与 CPU 侧 `MeshCache` 同生命周期：CPU 缓存按预算淘汰模型后，Renderer 在帧边界
//! 调 `remove_model` 把对应 GPU 资源一起清掉（含形变键 `deform:<实体>:<模型>`）；
//! 这样流式遍历大场景时显存也只随可见/邻近模型增长，而不是把整份贴图钉在显存里。
//! 预取 worker 可以在后台线程上用 `build_gpu_mesh` 建好一条模型的资源，再到帧边界
//! 由 `insert_prepared` 挂进缓存。

use std::collections::HashMap;

use super::gpu::GpuContext;
use super::mesh::Mesh;
use super::texture_bind::TextureBinding;

pub struct GpuMesh {
    pub vertex_buffer: wgpu::Buffer,
    pub uv_buffer: wgpu::Buffer,
    /// 每顶点法线（模型空间）；模型没导法线时灌全零，片元着色据此退回屏幕导数。
    pub normal_buffer: wgpu::Buffer,
    /// 模型是否提供真实顶点法线。专用主场景管线据此在编译期省掉导数回退。
    pub has_normals: bool,
    pub index_buffer: Option<wgpu::Buffer>,
    /// 按模型上传时建好的贴图绑定组（没贴图时指向白纹理）。
    pub texture_group: wgpu::BindGroup,
    pub vertices: u32,
    pub indices: u32,
}

#[derive(Default)]
pub struct GpuMeshCache {
    pub(crate) probe: crate::renderer::Probe,
    meshes: HashMap<String, GpuMesh>,
}

impl GpuMeshCache {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn len(&self) -> usize {
        self.meshes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.meshes.is_empty()
    }

    pub fn get(&self, key: &str) -> Option<&GpuMesh> {
        self.meshes.get(key)
    }

    /// 首次上传后复用缓冲；同一模型字符串只建一次。
    pub fn upload(
        &mut self,
        context: &GpuContext,
        key: &str,
        mesh: &Mesh,
        textures: &TextureBinding,
    ) -> &GpuMesh {
        if !self.meshes.contains_key(key) {
            let start = self.probe.start();
            let gpu = build_gpu_mesh(context.device(), context.queue(), mesh, textures);
            self.meshes.insert(key.to_string(), gpu);
            self.probe.record(start, key, None, |t| &mut t.upload);
        }
        self.meshes.get(key).unwrap()
    }

    /// 挂入预取 worker 已建好的 GPU 资源；键已存在（例如本帧刚同步加载过）则丢弃
    /// 新资源并返回 `false`，保留旧绑定组，避免正在录制的 draw 拿到被替换的缓冲。
    pub(crate) fn insert_prepared(&mut self, key: String, gpu: GpuMesh) -> bool {
        if self.meshes.contains_key(&key) {
            return false;
        }
        self.meshes.insert(key, gpu);
        true
    }

    /// 淘汰一个模型对应的全部 GPU 条目：普通键 + 所有形变键 `deform:<实体>:<模型>`。
    ///
    /// 形变键把源模型排在实体键（纯数字）之后，所以 `split_once(':')` 取第一段当
    /// 实体、余下整段当源模型，带 `:` 的模型（如 `builtin://`）也能精确匹配；
    /// 不会误删同名后缀的其它模型。
    pub(crate) fn remove_model(&mut self, model: &str) -> usize {
        let before = self.meshes.len();
        self.meshes
            .retain(|key, _| key != model && !deform_key_matches(key, model));
        before - self.meshes.len()
    }

    /// 蒙皮顶点每帧覆盖；顶点数不变时只写位置与法线两条流（UV 不变）。
    pub fn upload_deformed(
        &mut self,
        context: &GpuContext,
        key: &str,
        source: &Mesh,
        positions: &[[f32; 3]],
        textures: &TextureBinding,
    ) -> &GpuMesh {
        self.upload_deformed_with_normals(context, key, source, positions, None, textures)
    }

    /// 变形顶点覆盖；`normals` 为 `Some` 时同时写入形变法线（否则清零走屏幕导数）。
    pub fn upload_deformed_with_normals(
        &mut self,
        context: &GpuContext,
        key: &str,
        source: &Mesh,
        positions: &[[f32; 3]],
        normals: Option<&[[f32; 3]]>,
        textures: &TextureBinding,
    ) -> &GpuMesh {
        let provided =
            normals.filter(|values| values.len() == positions.len() && !values.is_empty());
        if let Some(mesh) = self.meshes.get_mut(key) {
            if mesh.vertices as usize == positions.len() {
                let start = self.probe.start();
                context
                    .queue()
                    .write_buffer(&mesh.vertex_buffer, 0, &positions_bytes(positions));
                let normal_bytes = match provided {
                    Some(normals) => normals_bytes(positions, normals),
                    None => vec![0u8; positions.len() * 12],
                };
                context
                    .queue()
                    .write_buffer(&mesh.normal_buffer, 0, &normal_bytes);
                mesh.has_normals = provided.is_some();
                self.probe.record(start, key, None, |t| &mut t.upload);
                return self.meshes.get(key).unwrap();
            }
        }
        self.meshes.remove(key);
        let mut deformed = source.clone();
        deformed.positions = positions.to_vec();
        deformed.normals = provided.map(|normals| normals.to_vec()).unwrap_or_default();
        self.upload(context, key, &deformed, textures)
    }
}

/// 在给定 device/queue 上建一条模型的全部 GPU 资源（顶点 / UV / 法线 / 索引 + 贴图绑定组）。
///
/// 独立成函数是为了让预取 worker 能在后台线程上提前建好资源：它只借用
/// `Arc<Device>` / `Arc<Queue>`（wgpu 句柄是 `Send + Sync`）与只读的 `TextureBinding`，
/// 不碰 `Renderer` 的其它状态；主线程只在帧边界把结果挂进缓存。
pub(crate) fn build_gpu_mesh(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    mesh: &Mesh,
    textures: &TextureBinding,
) -> GpuMesh {
    let vertex_bytes = positions_bytes(&mesh.positions);
    let uv_bytes = uvs_bytes(&mesh.positions, &mesh.uvs);
    let vertex_buffer = create_vertex_buffer(device, queue, "xgc-mesh-vertices", &vertex_bytes);
    let uv_buffer = create_vertex_buffer(device, queue, "xgc-mesh-uvs", &uv_bytes);
    let normal_bytes = normals_bytes(&mesh.positions, &mesh.normals);
    let normal_buffer = create_vertex_buffer(device, queue, "xgc-mesh-normals", &normal_bytes);
    let index_buffer = if mesh.indices.is_empty() {
        None
    } else {
        let bytes: Vec<u8> = mesh
            .indices
            .iter()
            .flat_map(|index| index.to_le_bytes())
            .collect();
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("xgc-mesh-indices"),
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, &bytes);
        Some(buffer)
    };
    let texture_group = textures.group_on(device, queue, mesh.texture.as_deref());
    GpuMesh {
        vertex_buffer,
        uv_buffer,
        normal_buffer,
        has_normals: mesh.has_vertex_normals(),
        index_buffer,
        texture_group,
        vertices: mesh.positions.len() as u32,
        indices: mesh.indices.len() as u32,
    }
}

/// 形变缓存键 `deform:<实体键>:<源模型>` 是否属于 `model`。
fn deform_key_matches(key: &str, model: &str) -> bool {
    key.strip_prefix("deform:")
        .and_then(|rest| rest.split_once(':'))
        .is_some_and(|(_, source)| source == model)
}

fn positions_bytes(positions: &[[f32; 3]]) -> Vec<u8> {
    positions
        .iter()
        .flat_map(|position| position.iter().flat_map(|value| value.to_le_bytes()))
        .collect()
}

fn uvs_bytes(positions: &[[f32; 3]], uvs: &[[f32; 2]]) -> Vec<u8> {
    if uvs.is_empty() {
        return vec![0; positions.len() * 8];
    }
    uvs.iter()
        .flat_map(|uv| uv.iter().flat_map(|value| value.to_le_bytes()))
        .collect()
}

/// 全零法线是"没有法线"的哨兵：顶点着色器原样传世界空间方向，片元发现长度退化
/// 就退回屏幕导数叉积。不能省略这条缓冲——wgpu 的顶点步进按已绑定的流取数据，
/// 少绑一条会让 draw 直接校验失败。
fn normals_bytes(positions: &[[f32; 3]], normals: &[[f32; 3]]) -> Vec<u8> {
    if normals.is_empty() {
        return vec![0; positions.len() * 12];
    }
    debug_assert_eq!(
        normals.len(),
        positions.len(),
        "有 NORMAL 时条数必须与位置一致：缓冲区长度对不上会让顶点流整体错位"
    );
    normals
        .iter()
        .flat_map(|normal| normal.iter().flat_map(|value| value.to_le_bytes()))
        .collect()
}

fn create_vertex_buffer(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    bytes: &[u8],
) -> wgpu::Buffer {
    let buffer = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: (bytes.len() as u64).max(4),
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    if !bytes.is_empty() {
        queue.write_buffer(&buffer, 0, bytes);
    }
    buffer
}

#[cfg(test)]
mod tests {
    use super::deform_key_matches;

    #[test]
    fn deform_key_matches_only_its_source_model() {
        assert!(deform_key_matches("deform:7:zone-000.glb", "zone-000.glb"));
        assert!(deform_key_matches(
            "deform:18446744073709551615:dir/zone-001.glb",
            "dir/zone-001.glb"
        ));
        assert!(!deform_key_matches(
            "deform:7:zone-000.glb",
            "zone-000.glb.bak"
        ));
        assert!(!deform_key_matches("deform:7:zone-001.glb", "zone-000.glb"));
        assert!(!deform_key_matches("zone-000.glb", "zone-000.glb"));
        assert!(!deform_key_matches("deform:7", "deform:7"));
    }
}
