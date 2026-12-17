//! glTF morph target 解析：目标位移 / 法线位移、默认权重与目标名。
//!
//! 目标名来自 `meshes[i].extras.targetNames`（缺失时按 `Target {i}` 兜底）；
//! 默认权重来自 `meshes[i].weights`（缺失或不足的目标补 0）。任何目标
//! POSITION / NORMAL 数量与基础顶点不一致都视为坏资产直接拒绝，避免顶点错位。

use super::normals::read_normals;
use super::{read_positions, MeshDef, MeshError, Primitive, Root};
use crate::morph::MorphTargets;

pub(super) fn parse(
    root: &Root,
    mesh: &MeshDef,
    primitive: &Primitive,
    bin: &[u8],
) -> Result<Option<MorphTargets>, MeshError> {
    if primitive.targets.is_empty() {
        return Ok(None);
    }
    let target_count = primitive.targets.len();
    let vertex_count = mesh
        .primitives
        .first()
        .and_then(|primitive| primitive.attributes.get("POSITION"))
        .and_then(|accessor| root.accessors.get(*accessor))
        .map_or(0, |accessor| accessor.count);
    let mut names = mesh
        .extras
        .as_ref()
        .map(|extras| extras.target_names.clone())
        .unwrap_or_default();
    names.resize(target_count, String::new());
    for (index, name) in names.iter_mut().enumerate() {
        if name.is_empty() {
            *name = format!("Target {index}");
        }
    }
    let mut defaults = mesh.weights.clone();
    defaults.resize(target_count, 0.0);

    let mut positions = Vec::with_capacity(target_count);
    let mut normals = Vec::with_capacity(target_count);
    let mut has_normals = false;
    for target in &primitive.targets {
        let target_positions = match target.get("POSITION") {
            Some(accessor) => {
                let values = read_positions(root, *accessor, bin)?;
                if values.len() != vertex_count {
                    return Err(MeshError::Glb(format!(
                        "形变目标 POSITION 数量 {} 与基础顶点 {vertex_count} 不一致",
                        values.len()
                    )));
                }
                values
            }
            // glTF 规范：目标缺 POSITION 时按零位移处理。
            None => vec![[0.0; 3]; vertex_count],
        };
        let target_normals = match target.get("NORMAL") {
            Some(accessor) => {
                let values = read_normals(root, *accessor, bin)?;
                if values.len() != vertex_count {
                    return Err(MeshError::Glb(format!(
                        "形变目标 NORMAL 数量 {} 与基础顶点 {vertex_count} 不一致",
                        values.len()
                    )));
                }
                has_normals = true;
                values
            }
            None => Vec::new(),
        };
        positions.push(target_positions);
        normals.push(target_normals);
    }
    if has_normals {
        for values in &mut normals {
            if values.is_empty() {
                // 至少一个目标有法线时，没有法线的目标补零位移，保持法线表可逐目标相加。
                *values = vec![[0.0; 3]; vertex_count];
            }
        }
    } else {
        normals.clear();
    }
    Ok(Some(MorphTargets {
        names,
        defaults,
        positions,
        normals,
    }))
}
