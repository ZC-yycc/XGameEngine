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

#[cfg(test)]
pub(crate) mod trace;

/// 三角形列表的索引宽度随缓冲绑定，不能按网格顶点总数猜测。
pub struct GpuIndexBuffer {
    pub buffer: wgpu::Buffer,
    pub format: wgpu::IndexFormat,
}

impl GpuIndexBuffer {
    pub(crate) fn upload(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        indices: &[u32],
    ) -> Option<Self> {
        let (format, bytes) = encode_indices(indices)?;
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("xgc-mesh-indices"),
            size: bytes.len() as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        queue.write_buffer(&buffer, 0, &bytes);
        Some(Self { buffer, format })
    }

    pub(crate) fn bind(&self, pass: &mut wgpu::RenderPass<'_>) {
        pass.set_index_buffer(self.buffer.slice(..), self.format);
    }
}

fn encode_indices(indices: &[u32]) -> Option<(wgpu::IndexFormat, Vec<u8>)> {
    if indices.is_empty() {
        return None;
    }
    if indices.iter().all(|&i| i <= u32::from(u16::MAX)) {
        // 队列写入要求 4 字节对齐。末尾补位不计入 draw_indexed 的数量。
        let size = (indices.len() * 2).next_multiple_of(4);
        let mut bytes = Vec::with_capacity(size);
        bytes.extend(indices.iter().flat_map(|&i| (i as u16).to_le_bytes()));
        bytes.resize(size, 0);
        Some((wgpu::IndexFormat::Uint16, bytes))
    } else {
        let bytes = indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        Some((wgpu::IndexFormat::Uint32, bytes))
    }
}

pub struct GpuMesh {
    pub vertex_buffer: wgpu::Buffer,
    pub uv_buffer: wgpu::Buffer,
    /// 每顶点法线（模型空间）；模型没导法线时灌全零，片元着色据此退回屏幕导数。
    pub normal_buffer: wgpu::Buffer,
    /// 模型是否提供真实顶点法线。专用主场景管线据此在编译期省掉导数回退。
    pub has_normals: bool,
    pub index_buffer: Option<GpuIndexBuffer>,
    /// 按模型上传时建好的贴图绑定组（没贴图时指向白纹理）。
    pub texture_group: wgpu::BindGroup,
    pub vertices: u32,
    pub indices: u32,
}

#[derive(Default)]
pub struct GpuMeshCache {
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
            let gpu = build_gpu_mesh(context.device(), context.queue(), mesh, textures);
            self.meshes.insert(key.to_string(), gpu);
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

    pub(crate) fn upload_pose(
        &mut self,
        context: &GpuContext,
        key: &str,
        source: &Mesh,
        weights: Option<&[f32]>,
        pose: Option<&[[f32; 16]]>,
        textures: &TextureBinding,
    ) {
        let (positions, normals) = super::morph::deform_geometry(source, weights, pose);
        self.upload_deformed_with_normals(
            context,
            key,
            source,
            &positions,
            normals.as_deref(),
            textures,
        );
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
                #[cfg(test)]
                let mut timer = trace::Timer::start();
                let bytes = vertex_bytes(positions);
                #[cfg(test)]
                timer.mark(|r, t| {
                    r.count += 1;
                    r.vertices += positions.len();
                    r.encode_position += t;
                });
                context.queue().write_buffer(&mesh.vertex_buffer, 0, &bytes);
                #[cfg(test)]
                timer.mark(|r, t| r.write_position += t);
                drop(bytes);
                let normal_bytes = match provided {
                    Some(normals) => normals_bytes(positions, normals),
                    None => vec![0u8; positions.len() * 12],
                };
                #[cfg(test)]
                timer.mark(|r, t| r.encode_normal += t);
                context
                    .queue()
                    .write_buffer(&mesh.normal_buffer, 0, &normal_bytes);
                #[cfg(test)]
                timer.mark(|r, t| r.write_normal += t);
                mesh.has_normals = provided.is_some();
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
    let vertex_bytes = vertex_bytes(&mesh.positions);
    let uv_bytes = uvs_bytes(&mesh.positions, &mesh.uvs);
    let vertex_buffer = create_vertex_buffer(device, queue, "xgc-mesh-vertices", &vertex_bytes);
    let uv_buffer = create_vertex_buffer(device, queue, "xgc-mesh-uvs", &uv_bytes);
    let normal_bytes = normals_bytes(&mesh.positions, &mesh.normals);
    let normal_buffer = create_vertex_buffer(device, queue, "xgc-mesh-normals", &normal_bytes);
    let index_buffer = GpuIndexBuffer::upload(device, queue, &mesh.indices);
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

/// 每个顶点的字节数已知。一次分配后按固定步长写入，保留小端格式和浮点位模式。
fn vertex_bytes<const N: usize>(values: &[[f32; N]]) -> Vec<u8> {
    let mut bytes = vec![0; std::mem::size_of_val(values)];
    for (dst, src) in bytes
        .chunks_exact_mut(std::mem::size_of::<[f32; N]>())
        .zip(values)
    {
        dst.copy_from_slice(src.map(f32::to_le_bytes).as_flattened());
    }
    bytes
}

fn uvs_bytes(positions: &[[f32; 3]], uvs: &[[f32; 2]]) -> Vec<u8> {
    if uvs.is_empty() {
        return vec![0; positions.len() * 8];
    }
    vertex_bytes(uvs)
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
    vertex_bytes(normals)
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
        usage: wgpu::BufferUsages::VERTEX
            | wgpu::BufferUsages::COPY_DST
            | wgpu::BufferUsages::COPY_SRC,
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
    fn vertex_encoding_preserves_float_bits_and_absent_attributes() {
        let mut seed = 17_u32;
        let mut word = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            f32::from_bits(seed)
        };
        let mut positions = vec![
            [0., -0., f32::from_bits(0x7fc00123)],
            [f32::INFINITY, f32::NEG_INFINITY, f32::from_bits(1)],
        ];
        positions.extend((0..4097).map(|_| [word(), word(), word()]));
        for n in [0, 1, 2, 7, 15, 16, 17, 4095, 4096, 4099] {
            let points = &positions[..n];
            let uv: Vec<_> = points.iter().map(|p| [p[1], p[0]]).collect();
            let expected: Vec<u8> = points
                .as_flattened()
                .iter()
                .flat_map(|f| f.to_le_bytes())
                .collect();
            let coords: Vec<u8> = uv
                .as_flattened()
                .iter()
                .flat_map(|f| f.to_le_bytes())
                .collect();
            assert_eq!(super::vertex_bytes(points), expected);
            assert_eq!(super::normals_bytes(points, points), expected);
            assert_eq!(super::uvs_bytes(points, &uv), coords);
            assert_eq!(super::normals_bytes(points, &[]), vec![0; n * 12]);
            assert_eq!(super::uvs_bytes(points, &[]), vec![0; n * 8]);
        }
    }

    /// 同一批网格记录设备上实际申请的索引缓冲长度，不把分配器粒度算入有效数据。
    #[test]
    fn mesh_index_storage_follows_referenced_vertices() {
        use super::{GpuContext, Mesh, TextureBinding};
        let Ok(context) = GpuContext::headless() else {
            eprintln!("skip: 没有可用 GPU 适配器");
            return;
        };
        let textures = TextureBinding::new(&context);
        let info = context.adapter_info();
        let mut sizes = Vec::new();
        let mut measure = |mesh: Mesh| {
            let gpu = super::build_gpu_mesh(context.device(), context.queue(), &mesh, &textures);
            let bytes = gpu.index_buffer.as_ref().map_or(0, |b| b.buffer.size());
            let top = mesh.indices.iter().max().copied();
            assert_eq!(gpu.indices as usize, mesh.indices.len());
            match top {
                None => assert!(gpu.index_buffer.is_none()),
                Some(0..=65535) => {
                    assert_eq!(gpu.index_buffer.unwrap().format, wgpu::IndexFormat::Uint16);
                    assert_eq!(bytes, u64::from(gpu.indices).div_ceil(2) * 4);
                }
                Some(_) => {
                    assert_eq!(gpu.index_buffer.unwrap().format, wgpu::IndexFormat::Uint32);
                    assert_eq!(bytes, u64::from(gpu.indices) * 4);
                }
            }
            sizes.push((gpu.vertices, gpu.indices, top, bytes));
        };
        measure(Mesh::fullscreen_triangle());
        measure(Mesh::cube());
        measure(Mesh::cylinder());
        measure(Mesh::sphere());
        measure(Mesh::new(vec![[0.; 3]; 65537], vec![65535, 1, 0]));
        measure(Mesh::new(vec![[0.; 3]; 65537], vec![65536, 1, 0]));
        for cells in [255, 256] {
            let stride = cells + 1;
            let mut indices = Vec::new();
            for y in 0..cells {
                for x in 0..cells {
                    let a = y * stride + x;
                    let b = a + stride;
                    indices.extend([a, a + 1, b, b, a + 1, b + 1]);
                }
            }
            measure(Mesh::new(
                vec![[0.; 3]; (stride * stride) as usize],
                indices,
            ));
        }
        let sample = serde_json::json!({
            "gpu": info.name, "backend": format!("{:?}", info.backend), "meshes": sizes
        });
        println!("XGC_INDEX {sample}");
    }

    #[test]
    fn triangle_indices_keep_order_width_and_padding() {
        use wgpu::IndexFormat::{Uint16, Uint32};
        assert!(super::encode_indices(&[]).is_none());
        for (source, expected) in [
            (vec![65535, 0, 1], Uint16),
            (vec![256, 1, 255, 257, 1, 256], Uint16),
            (vec![65535, 0, 65536], Uint32),
            (vec![0, u32::MAX, 1], Uint32),
        ] {
            let (format, bytes) = super::encode_indices(&source).unwrap();
            assert_eq!(format, expected);
            let width = if format == Uint16 { 2 } else { 4 };
            let count = source.len() * width;
            assert_eq!(bytes.len(), count.next_multiple_of(4));
            assert!(bytes[count..].iter().all(|&b| b == 0));
            for (chunk, value) in bytes[..count].chunks_exact(width).zip(source) {
                assert_eq!(chunk, &value.to_le_bytes()[..width]);
            }
        }
    }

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
