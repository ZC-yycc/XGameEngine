//! 逐 draw 颜色合成：模型材质因子 → `.mat` 资产 → 实体覆盖，最后是选择高亮。
//!
//! 全部在静态 / GPU 蒙皮分流**之前**做完，两条路径共享同一份逐 draw 颜色；
//! 选择高亮放在最后**替换**颜色，不会再被资产里的零通道吞掉。

use std::{collections::HashMap, sync::Arc};

use xgc_base::EntityId;

use super::assets::{Batch, MeshCache};
use super::draw::DrawList;
use super::glb::MeshError;
use super::material::MaterialAsset;

/// 依次乘进 `item.color`，最后按需替换选择高亮。
///
/// 材质求值顺序为**模型材质 → `.mat` 资产 → 实体覆盖**。
/// - 基色由三者相乘得到。
/// - metallic / roughness 先取模型底值，再由资产替换，最后按实体覆盖位分别替换。
///
/// 实体没有 `render.material` 组件时必须保留模型材质的 metallic / roughness ——
/// 用 `Material::default()` 顶掉会让 Box.glb（glTF roughness 缺省 1.0）多出镜面高光。
/// 有组件但只引用 `.mat` 资产时同理，所以覆盖只看存在位，不看组件是否存在。
pub(crate) fn compose_colors(
    meshes: &mut MeshCache,
    list: &mut DrawList,
    selected: Option<EntityId>,
) -> Result<(), MeshError> {
    let pending = if list.single_model() {
        Vec::new()
    } else {
        meshes.pending_models(list.items.iter().map(|item| item.model.as_ref()))
    };
    meshes.import_ordered(&pending, |batch| apply_colors(batch, list, selected))
}

fn apply_colors(
    meshes: &mut Batch<'_>,
    list: &mut DrawList,
    selected: Option<EntityId>,
) -> Result<(), MeshError> {
    // 50k 实例只来自 1 个模型 + 8 份 `.mat`：每项重查 `MeshCache`（命中也要两次哈希）
    // 是重复功。按模型缓存 tint / metallic / roughness、按资产路径缓存解析结果，
    // 数值与叠加顺序逐位不变；缓存键只在首次遇到时克隆一次。
    type MeshFactors = ([f32; 4], f32, f32);
    let mut mesh_cache = HashMap::<Arc<str>, Option<MeshFactors>>::new();
    let mut material_cache = HashMap::<Arc<str>, Option<MaterialAsset>>::new();
    for item in &mut list.items {
        let asset = if item.material_asset.is_empty() {
            None
        } else {
            let cached = material_cache.get(item.material_asset.as_ref()).cloned();
            match cached {
                Some(entry) => entry,
                None => {
                    let loaded = meshes.cache.material(&item.material_asset)?.cloned();
                    material_cache.insert(item.material_asset.clone(), loaded.clone());
                    loaded
                }
            }
        };
        let cached_mesh = mesh_cache.get(item.model.as_ref()).copied();
        let (tint, model_metallic, model_roughness) = match cached_mesh {
            Some(entry) => entry.unwrap_or(([1.0; 4], 0.0, 0.45)),
            None => {
                let entry = match meshes.get(&item.model)? {
                    Some(mesh) => {
                        // `tint` 是逐分量乘法；先对白色取因子，再乘实体颜色，与直接
                        // `mesh.tint(item.color)` 逐位相同（乘 1.0 是恒等）。
                        let base = mesh.tint([1.0; 4]);
                        Some((base, mesh.metallic, mesh.roughness))
                    }
                    None => None,
                };
                mesh_cache.insert(item.model.clone(), entry);
                entry.unwrap_or(([1.0; 4], 0.0, 0.45))
            }
        };
        item.color = std::array::from_fn(|index| item.color[index] * tint[index]);
        let mut metallic = model_metallic;
        let mut roughness = model_roughness;
        if let Some(asset) = asset {
            item.color = std::array::from_fn(|index| item.color[index] * asset.base_color[index]);
            metallic = asset.metallic;
            roughness = asset.roughness;
        }
        if item.metallic_override {
            metallic = item.metallic;
        }
        if item.roughness_override {
            roughness = item.roughness;
        }
        item.metallic = metallic;
        item.roughness = roughness;
    }
    if let Some(selected) = selected {
        for item in &mut list.items {
            if item.entity == selected {
                item.color = [1.0, 0.82, 0.2, 1.0];
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use xgc_world::{GlobalTransform, MeshRenderer, Transform, World};

    use super::*;
    use crate::draw::build_draw_list;

    /// 模型资源目录相对 crate 根（`cargo test` 的工作目录就是 crate 根），
    /// 与 `tests/assets.rs` 同一套约定。
    fn resources() -> &'static Path {
        Path::new("../../../projects/XGame/Resources")
    }

    #[test]
    fn inspector_reads_the_resident_lod_without_loading_another_model() {
        use xgc_world::{LodGroup, LodLevel};
        let mut world = World::new();
        let key = world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            LodGroup {
                levels: vec![
                    LodLevel {
                        model: "Box.glb".into(),
                        max_distance: 10.,
                    },
                    LodLevel {
                        model: "builtin://cube".into(),
                        max_distance: 0.,
                    },
                ],
            },
        ));
        let id = world.entity(key).unwrap();
        let mut meshes = MeshCache::new(resources());
        let near = [0.; 3];
        let far = [0., 0., 12.];
        let mut list =
            crate::draw::build_draw_list_for_camera(&world, near, 1., &Default::default());
        compose_colors(&mut meshes, &mut list, None).unwrap();
        let mut renderer = crate::Renderer::new(meshes);
        let selected = renderer
            .resident_view_model(&world, id, Some(near))
            .unwrap();
        assert_eq!(selected.roughness, list.items[0].roughness);
        assert_eq!(selected.metallic, list.items[0].metallic);
        assert!(renderer
            .resident_view_model(&world, id, Some(far))
            .is_none());
        assert_eq!(renderer.meshes().len(), 1);
        renderer.set_lod_bias(2.);
        assert!(renderer
            .resident_view_model(&world, id, Some(far))
            .is_some());
    }

    /// 实体没有 `render.material` 时，材质参数必须退回**模型自带材质**：
    /// `Box.glb` 的 glTF `roughnessFactor` 缺省 = 1.0、`metallicFactor` = 0.0。
    /// 如果错用 `Material::default().roughness = 0.5`，红方块
    /// 会多出环境镜面高光。
    #[test]
    fn model_material_fills_in_when_entity_has_no_material_component() {
        let root = resources();
        let mut world = World::new();
        world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            MeshRenderer {
                model: "Box.glb".to_string(),
            },
        ));
        let mut list = build_draw_list(&world);
        let mut meshes = MeshCache::new(root);
        compose_colors(&mut meshes, &mut list, None).expect("合成材质失败");
        assert_eq!(list.items[0].metallic, 0.0);
        assert_eq!(list.items[0].roughness, 1.0);
    }

    /// 实体带 `render.material` 且设了覆盖位时，用覆盖值替换模型材质。
    #[test]
    fn entity_material_component_overrides_model_roughness() {
        let root = resources();
        let mut world = World::new();
        world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            MeshRenderer {
                model: "Box.glb".to_string(),
            },
            xgc_world::Material {
                metallic: 0.0,
                metallic_override: false,
                base_color: [1.0; 4],
                roughness: 0.2,
                roughness_override: true,
                asset: String::new(),
            },
        ));
        let mut list = build_draw_list(&world);
        let mut meshes = MeshCache::new(root);
        compose_colors(&mut meshes, &mut list, None).expect("合成材质失败");
        assert_eq!(list.items[0].metallic, 0.0);
        assert_eq!(list.items[0].roughness, 0.2);
    }

    /// `.mat` 资产替换模型材质的 metallic / roughness，
    /// Box.glb 模型 metallic = 0.0，资产 PolishedMetal 是 1.0。
    #[test]
    fn material_asset_replaces_model_metallic() {
        let root = resources();
        let mut world = World::new();
        world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            MeshRenderer {
                model: "Box.glb".to_string(),
            },
            xgc_world::Material {
                metallic: 0.0,
                metallic_override: false,
                base_color: [1.0; 4],
                roughness: 0.9,
                roughness_override: true,
                asset: "Materials/PolishedMetal.mat".to_string(),
            },
        ));
        let mut list = build_draw_list(&world);
        let mut meshes = MeshCache::new(root);
        compose_colors(&mut meshes, &mut list, None).expect("合成材质失败");
        assert_eq!(list.items[0].metallic, 1.0);
        let asset = meshes
            .cached_material("Materials/PolishedMetal.mat")
            .unwrap();
        assert_eq!(asset.metallic, list.items[0].metallic);
        // 实体覆盖最后生效。
        assert_eq!(list.items[0].roughness, 0.9);
    }

    /// 只有资产、没有覆盖位时，组件里的默认 roughness = 0.5 绝不能再顶掉资产值。
    /// 只检查组件是否存在会抹掉这类实体的资产差异。
    #[test]
    fn asset_only_material_keeps_asset_roughness_and_metallic() {
        let root = resources();
        let mut world = World::new();
        world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            MeshRenderer {
                model: "Box.glb".to_string(),
            },
            xgc_world::Material {
                asset: "Materials/PolishedMetal.mat".to_string(),
                ..Default::default()
            },
        ));
        let mut list = build_draw_list(&world);
        let mut meshes = MeshCache::new(root);
        compose_colors(&mut meshes, &mut list, None).expect("合成材质失败");
        assert_eq!(list.items[0].metallic, 1.0);
        assert_eq!(list.items[0].roughness, 0.35);
    }

    /// 覆盖按字段生效：只写了 metallic 时 roughness 仍取资产（0.35），
    /// 不受组件里默认 roughness 的干扰。
    #[test]
    fn metallic_override_leaves_asset_roughness_untouched() {
        let root = resources();
        let mut world = World::new();
        world.spawn((
            Transform::default(),
            GlobalTransform::default(),
            MeshRenderer {
                model: "Box.glb".to_string(),
            },
            xgc_world::Material {
                metallic: 0.25,
                metallic_override: true,
                asset: "Materials/PolishedMetal.mat".to_string(),
                ..Default::default()
            },
        ));
        let mut list = build_draw_list(&world);
        let mut meshes = MeshCache::new(root);
        compose_colors(&mut meshes, &mut list, None).expect("合成材质失败");
        assert_eq!(list.items[0].metallic, 0.25);
        assert_eq!(list.items[0].roughness, 0.35);
    }
}
