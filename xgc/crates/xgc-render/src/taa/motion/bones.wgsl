// 运动通道重用主绘制当前的关节缓冲，上一帧从视口自己的设备副本中读取。
@group(2) @binding(0) var<uniform> last_palette: SkinPalette;

fn joint_matrix(index: u32, previous: bool) -> mat4x4<f32> {
    if previous {
        return last_palette.matrices[index];
    }
    return skin_palette.matrices[index];
}

struct BoneVertex {
    @location(0) current: vec3<f32>,
    @location(9) previous: vec3<f32>,
    @location(10) joints: vec4<u32>,
    @location(11) weights: vec4<f32>,
};

// 形变权重过零时，前后帧中只有一帧使用 GPU 蒙皮。另一帧的位置已包含形变与蒙皮。
@vertex
fn vs_bones(v: BoneVertex, m: Matrices) -> ShapeOutput {
    let current = skin_deformed(v.current, v.joints, v.weights);
    let old = posed_position(v.previous, v.joints, v.weights, true);
    return project_shape(current, old, m);
}

@vertex
fn vs_to_bones(v: BoneVertex, m: Matrices) -> ShapeOutput {
    return project_shape(skin_deformed(v.current, v.joints, v.weights), v.previous, m);
}

@vertex
fn vs_from_bones(v: BoneVertex, m: Matrices) -> ShapeOutput {
    return project_shape(v.current, posed_position(v.previous, v.joints, v.weights, true), m);
}
