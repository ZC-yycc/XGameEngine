use glam::{EulerRot, Quat};

/// 局部 YXZ 欧拉角（度），分量仍按 X/Y/Z 返回。万向锁沿用旧端的分解约定。
pub(crate) fn quat_to_euler(rotation: [f32; 4]) -> [f32; 3] {
    let quat = Quat::from_array(rotation);
    let quat = if quat.is_normalized() {
        quat
    } else {
        // 场景字段也能存非单位四元数。先按最大分量缩放，避免平方时上溢或下溢。
        let scale = rotation.into_iter().map(f32::abs).fold(0.0, f32::max);
        if quat.is_finite() && scale > 0.0 {
            Quat::from_array(rotation.map(|part| part / scale)).normalize()
        } else {
            Quat::IDENTITY
        }
    };
    let (yaw, pitch, roll) = quat.to_euler(EulerRot::YXZ);
    [pitch.to_degrees(), yaw.to_degrees(), roll.to_degrees()]
}

/// YXZ 欧拉角（度）→ 四元数，分量按 X/Y/Z 传入。
pub fn euler_to_quat(degrees: [f32; 3]) -> [f32; 4] {
    let [x, y, z] = [
        (degrees[0] * 0.5).to_radians(),
        (degrees[1] * 0.5).to_radians(),
        (degrees[2] * 0.5).to_radians(),
    ];
    let (sx, cx) = x.sin_cos();
    let (sy, cy) = y.sin_cos();
    let (sz, cz) = z.sin_cos();
    [
        cy * sx * cz + sy * cx * sz,
        sy * cx * cz - cy * sx * sz,
        cy * cx * sz - sy * sx * cz,
        cy * cx * cz + sy * sx * sz,
    ]
}
