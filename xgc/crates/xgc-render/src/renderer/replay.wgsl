// 诊断只读场景现有的采样视图。保留实际渲染附件的用途和布局。
@group(0) @binding(0) var cascades: texture_depth_2d_array;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> words: array<u32>;

@compute @workgroup_size(8, 8)
fn read_planes(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(cascades);
    let layers = textureNumLayers(cascades);
    let at = vec2<i32>(id.xy);
    if (all(id.xy < size)) {
        for (var layer = 0u; layer < layers; layer++) {
            let z = textureLoad(cascades, at, i32(layer), 0);
            words[(layer * size.y + id.y) * size.x + id.x] = bitcast<u32>(z);
        }
    }
    let extent = textureDimensions(scene);
    if (all(id.xy < extent)) {
        let start = layers * size.x * size.y + 2u * (id.y * extent.x + id.x);
        let color = textureLoad(scene, at, 0);
        words[start] = pack2x16float(color.rg);
        words[start + 1u] = pack2x16float(color.ba);
    }
}
