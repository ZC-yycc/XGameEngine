//! 方向光正交投影的整层判空。只接受完整的多模型刚体范围。
//! 光源视锥的六个面之外，再测世界盒自身的轴。接触或无法确定时保留绘制。

use super::{Bounds, Mat4};

/// 在裁剪空间沿给定轴比较两个投影区间。矩阵和端点先升到 f64，
/// 再按 GPU 的 f32 精度把裁剪体向外扩，误差界使用相消前的绝对值。
pub(super) fn separated(matrix: Mat4, bounds: Bounds) -> bool {
    if matrix[3] != 0.
        || matrix[7] != 0.
        || matrix[11] != 0.
        || matrix[15] != 1.
        || !matrix.iter().all(|x| x.is_finite())
        || bounds.is_empty()
        || !bounds.min.iter().chain(&bounds.max).all(|x| x.is_finite())
    {
        return false;
    }
    let m = matrix.map(f64::from);
    let lo = bounds.min.map(f64::from);
    let hi = bounds.max.map(f64::from);
    let mut magnitude = 1.0_f64;
    for row in 0..3 {
        let mut sum = m[12 + row].abs();
        for j in 0..3 {
            sum += m[4 * j + row].abs() * lo[j].abs().max(hi[j].abs());
        }
        magnitude = magnitude.max(sum);
    }
    if magnitude >= f64::from(f32::MAX) / 2. {
        return false;
    }
    let margin = 64. * f64::from(f32::EPSILON) * magnitude;
    let column = |i: usize| [m[4 * i], m[4 * i + 1], m[4 * i + 2]];
    let axis = |i: usize| {
        let a = column((i + 1) % 3);
        let b = column((i + 2) % 3);
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let dot = |a: [f64; 3], b: [f64; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    // 对应世界轴在裁剪空间的法向是另两列的叉积。无需除以行列式。
    if dot(axis(0), column(0)) == 0. {
        return false;
    }
    let disjoint = |normal: [f64; 3]| {
        let mut min = dot(normal, column(3));
        let mut max = min;
        for j in 0..3 {
            let coefficient = dot(normal, column(j));
            let a = lo[j] * coefficient;
            let b = hi[j] * coefficient;
            min += a.min(b);
            max += a.max(b);
        }
        // WebGPU 的 XY 范围为 [-1,1]，Z 为 [0,1]，正交投影的 W 恒为 1。
        let xy = normal[0].abs() + normal[1].abs();
        let guard = margin * (xy + normal[2].abs());
        max < -xy + normal[2].min(0.) - guard || min > xy + normal[2].max(0.) + guard
    };
    !super::Frustum::new(matrix).intersects(&bounds) || (0..3).any(|i| disjoint(axis(i)))
}
