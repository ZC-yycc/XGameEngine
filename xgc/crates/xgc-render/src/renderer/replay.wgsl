// 只读游戏已有的采样视图。深度按级联分别派发，颜色独立派发。
@group(0) @binding(0) var layer: texture_depth_2d;
@group(0) @binding(1) var scene: texture_2d<f32>;
@group(0) @binding(2) var<storage, read_write> words: array<u32>;

@compute @workgroup_size(8, 8)
fn read_depth(@builtin(global_invocation_id) id: vec3<u32>) {
    let size = textureDimensions(layer);
    if (all(id.xy < size)) {
        let z = textureLoad(layer, vec2<i32>(id.xy), 0);
        words[id.y * size.x + id.x] = bitcast<u32>(z);
    }
}

@compute @workgroup_size(8, 8)
fn read_hdr(@builtin(global_invocation_id) id: vec3<u32>) {
    let extent = textureDimensions(scene);
    if (all(id.xy < extent)) {
        let start = 2u * (id.y * extent.x + id.x);
        let color = textureLoad(scene, vec2<i32>(id.xy), 0);
        words[start] = pack2x16float(color.rg);
        words[start + 1u] = pack2x16float(color.ba);
    }
}
