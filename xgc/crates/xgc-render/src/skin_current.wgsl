// 主场景与投影只绑定当前帧的骨骼矩阵。
fn joint_matrix(index: u32, previous: bool) -> mat4x4<f32> {
    return skin_palette.matrices[index];
}
