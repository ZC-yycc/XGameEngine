//! 从世界抽取网格、材质和变换，主绘制与阴影共用选定的网格。

use crate::workers::{RenderWorkers, CHUNK};
use rayon::prelude::*;
use std::{borrow::Cow, collections::HashSet, sync::Arc};

use xgc_base::{EntityId, EntityKey};
use xgc_world::{
    AnimationLayers, Animator, GlobalTransform, LodGroup, Material, MeshRenderer, Morph, Parent,
    Skeleton, SkeletonPose, World,
};

use super::camera::{length, model_matrix, sub, Mat4};
use super::glb::LayerSample;

/// 实体要播的 glTF 剪辑（`animation.animator` 的渲染侧投影）。
///
/// 场景骨骼姿态（`SkeletonPose`）优先。仅在实体缺少该姿态时才从 glTF 模型采样。
#[derive(Clone, Debug, PartialEq)]
pub struct AnimatorSample {
    pub clip: String,
    pub time: f32,
    pub looping: bool,
    /// 转场来源剪辑（空 = 没有交叉淡入）。
    pub blend_from: String,
    /// 旧剪辑自己的时钟 / 循环方式（切换时刻定格，按旧状态速度推进）。
    pub blend_from_time: f32,
    pub blend_from_looping: bool,
    /// 转场已进行时间 / 总时长；渲染侧算 `alpha = min(elapsed / duration, 1)`。
    pub blend_elapsed: f32,
    pub blend_duration: f32,
    /// 叠加层剪辑名（空 = 没有叠加层）。
    pub additive_clip: String,
    /// 叠加层权重。零权重跳过采样，保持基础姿态逐位不变。
    pub additive_weight: f32,
    /// 叠加层自己的时钟（由 `AnimatorSystem` 按 `additive_speed` 推进）。
    pub additive_time: f32,
    pub additive_looping: bool,
    pub root_motion_node: String,
    pub root_motion_axes: [bool; 3],
}

#[derive(Clone, Debug, PartialEq)]
pub struct DrawItem {
    pub entity: EntityId,
    pub model: Arc<str>,
    /// 实体覆盖的基色乘子（`render.material` 缺省 = 白）。
    pub color: [f32; 4],
    /// 有效粗糙度。`compose_colors` 之前的值只在**实体带 `render.material`**
    /// 时有意义（那是覆盖值）；没有组件时由模型材质决定。
    pub roughness: f32,
    /// 有效金属度，由 `compose_colors` 从模型材质 / `.mat` 资产解析。
    pub metallic: f32,
    /// 表面函数槽号和强度，随材质合成结果缓存。
    pub(crate) surface: [f32; 2],
    /// `.mat` 资产引用（空串 = 不用资产）；渲染时与模型材质因子一起乘进 `color`。
    pub material_asset: Arc<str>,
    /// 实体是否带 `render.material` 组件。
    ///
    /// 叠加顺序为 `模型材质 → .mat 资产 → 实体覆盖`。没有组件时模型材质的
    /// metallic / roughness 必须保留，不能被 `Material::default()` 顶掉。
    /// 有组件但只引用 `.mat` 资产时同样不能把 roughness 顶成组件缺省值，是否覆盖
    /// 由下面两个存在位决定。
    pub has_material: bool,
    /// 实体覆盖是否包含 metallic；没有覆盖时必须保留模型 / 资产的值。
    pub metallic_override: bool,
    /// 实体覆盖是否包含 roughness；纯 `.mat` 资产组件必须为 false。
    pub roughness_override: bool,
    pub transform: Mat4,
    pub pose: Option<Vec<[f32; 16]>>,
    /// 要采样的 glTF 剪辑；渲染侧据此把 `pose` 补成动画后的关节矩阵。
    pub animation: Option<AnimatorSample>,
    /// 混合层（`animation.layers` 的渲染侧投影）；空 = 不叠层。
    pub layers: Vec<LayerSample>,
    /// 实体 `render.morph.weights`；空 = 使用模型默认权重。
    pub morph_weights: Vec<f32>,
    /// 剪辑 `weights` 通道采样结果，`Some` 覆盖实体权重。
    pub animated_morph: Option<Vec<f32>>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct DrawList {
    pub items: Vec<DrawItem>,
    has_pose: bool,
    single_model: bool,
}

impl DrawList {
    /// 视口过滤后重算批次条件，隐藏唯一的动画或第二种模型也要得到正确的提交路径。
    pub(crate) fn retain_entities(&mut self, include: impl Fn(EntityId) -> bool) {
        self.items.retain(|item| include(item.entity));
        *self = Self::from_sorted_items(std::mem::take(&mut self.items));
    }

    pub fn len(&self) -> usize {
        self.items.len()
    }

    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    pub(crate) fn from_sorted_items(items: Vec<DrawItem>) -> Self {
        let has_pose = items.iter().any(|item| item.pose.is_some());
        let single_model = items
            .first()
            .is_none_or(|first| items.iter().all(|item| item.model == first.model));
        Self {
            items,
            has_pose,
            single_model,
        }
    }

    pub(crate) fn has_pose(&self) -> bool {
        self.has_pose
    }

    /// 动画解析发生在 DrawList 构造之后，姿态写回后刷新分流元数据。
    pub(crate) fn refresh_pose_metadata(&mut self) {
        self.has_pose = self.items.iter().any(|item| item.pose.is_some());
    }

    pub(crate) fn single_model(&self) -> bool {
        self.single_model
    }
}

/// 使用首个可用 LOD 构造取景、裁剪和拾取所需的网格列表，顺序与 archetype / 行序无关。
pub fn build_draw_list(world: &World) -> DrawList {
    collect_draw_list(world, None, None, &RenderWorkers::default())
}

pub(crate) fn build_draw_list_for_camera(
    world: &World,
    eye: [f32; 3],
    bias: f32,
    workers: &RenderWorkers,
) -> DrawList {
    collect_draw_list(world, Some((eye, bias)), None, workers)
}

/// 聚焦和放置取主模型，选中轮廓必须与当前机位实际绘制的层级一致。
pub(crate) fn selection_draw_list(
    world: &World,
    ids: &[EntityId],
    camera: Option<([f32; 3], f32)>,
) -> DrawList {
    collect_draw_list(world, camera, Some(ids), &RenderWorkers::default())
}

/// 模型抽取阶段排除实体的原因。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ModelExtractionFailure {
    MissingModelComponent,
    MissingGlobalTransform,
    EmptyModel,
    OutsideLodDistance,
}

/// 解释现有实体在给定相机位置和有效 LOD 偏置下的模型抽取结果。
/// 返回的是选中的模型引用，后续资产加载和绘制由渲染器处理。
pub fn explain_draw_model(
    world: &World,
    key: EntityKey,
    eye: [f32; 3],
    lod_bias: f32,
) -> Result<&str, ModelExtractionFailure> {
    match draw_candidate(world, key, Some((eye, lod_bias))) {
        Some(DrawCandidate {
            model: Some(model), ..
        }) => Ok(model),
        _ if world.get::<MeshRenderer>(key).is_none() && world.get::<LodGroup>(key).is_none() => {
            Err(ModelExtractionFailure::MissingModelComponent)
        }
        None => Err(ModelExtractionFailure::MissingGlobalTransform),
        // 关掉距离选择能取到模型，说明只有配置距离排除了它。正常抽取只查一次。
        Some(_) if world.primary_model(key).is_some() => {
            Err(ModelExtractionFailure::OutsideLodDistance)
        }
        Some(_) => Err(ModelExtractionFailure::EmptyModel),
    }
}

struct DrawCandidate<'a> {
    transform: &'a GlobalTransform,
    model: Option<&'a str>,
}

fn draw_candidate(
    world: &World,
    key: EntityKey,
    camera: Option<([f32; 3], f32)>,
) -> Option<DrawCandidate<'_>> {
    let transform = world.get::<GlobalTransform>(key)?;
    let model = match camera {
        Some((eye, bias)) => {
            world.model_at_distance(key, || length(sub(transform.position, eye)), bias)
        }
        None => world.primary_model(key),
    };
    Some(DrawCandidate { transform, model })
}

fn visit_draw_candidates<'a>(
    world: &'a World,
    camera: Option<([f32; 3], f32)>,
    mut visit: impl FnMut(EntityKey, EntityId, &'a GlobalTransform, &'a str),
) {
    // 无 LOD 时直接成对借用两列。不按实体回查已知的模型，也不计算距离。
    if world.count::<LodGroup>() == 0 {
        world.for_each2::<MeshRenderer, GlobalTransform>(|key, mesh, transform| {
            if !mesh.model.is_empty() {
                if let Some(id) = world.entity(key) {
                    visit(key, id, transform, &mesh.model);
                }
            }
        });
        return;
    }
    let mut visit_key = |key: EntityKey| {
        let Some(entity) = world.entity(key) else {
            return;
        };
        let Some(DrawCandidate {
            transform,
            model: Some(model),
        }) = draw_candidate(world, key, camera)
        else {
            return;
        };
        visit(key, entity, transform, model);
    };
    world.for_each::<MeshRenderer>(|key, _| visit_key(key));
    world.for_each::<LodGroup>(|key, _| {
        // 这里处理只有 LOD 的实体，有基础模型的实体已在上一趟处理。
        if world.get::<MeshRenderer>(key).is_none() {
            visit_key(key);
        }
    });
}

pub(crate) struct BoundsInput<'a> {
    pub(crate) entity: EntityId,
    pub(crate) model: &'a str,
    pub(crate) transform: &'a GlobalTransform,
    pub(crate) pose: Option<Cow<'a, [Mat4]>>,
}

pub(crate) fn collect_bounds_inputs<'a>(
    world: &'a World,
    casters: Option<&'a DrawList>,
) -> Vec<BoundsInput<'a>> {
    // 绘制列表按持久 ID 排好序，已排除超距实体，尚未做相机视锥剔除。
    // 级联拟合仍取主 LOD。不含 LOD 的局部视图可能过滤了隐藏实体，此时仍走完整世界。
    if let Some(list) = casters.filter(|list| {
        world.count::<LodGroup>() != 0
            || (list.has_pose() && list.len() == world.count::<MeshRenderer>())
    }) {
        let mut inputs = Vec::with_capacity(list.len());
        for item in &list.items {
            let key = world.key(item.entity).expect("本帧绘制项仍属于当前世界");
            let model = world.primary_model(key).expect("已选级实体有主模型");
            inputs.push(BoundsInput {
                entity: item.entity,
                model,
                transform: world.get::<GlobalTransform>(key).expect("绘制项有世界变换"),
                // 场景姿态适用于各级。模型剪辑的关节顺序只属于采样它的那一份网格。
                pose: if item.model.as_ref() == model
                    || (item.animation.is_none() && item.layers.is_empty())
                {
                    item.pose.as_deref().map(Cow::Borrowed)
                } else {
                    None
                },
            });
        }
        return inputs;
    }
    let mut inputs = Vec::with_capacity(world.count::<MeshRenderer>() + world.count::<LodGroup>());
    visit_draw_candidates(world, None, |key, entity, transform, model| {
        inputs.push(BoundsInput {
            entity,
            model,
            transform,
            pose: skeleton_pose(world, key).map(Cow::Owned),
        });
    });
    // 与 draw list 同序：资产查找的首次错误及逐个包围盒的合并顺序都依赖持久 ID。
    inputs.sort_by_key(|item| item.entity);
    inputs
}

/// 名字只在抽取的一帧内驻留。列表可以比世界活得久，离开列表的路径不会跨场景累积。
fn shared_path(paths: &mut HashSet<Arc<str>>, path: &str) -> Arc<str> {
    if let Some(cached) = paths.get(path) {
        return Arc::clone(cached);
    }
    let owned = Arc::<str>::from(path);
    paths.insert(Arc::clone(&owned));
    owned
}

fn collect_draw_list(
    world: &World,
    camera: Option<([f32; 3], f32)>,
    selection: Option<&[EntityId]>,
    workers: &RenderWorkers,
) -> DrawList {
    // 预分配避免 4→65536 的反复扩容与 50k 项搬移（大场景里两者都是可见开销）。
    let capacity = selection.map_or_else(
        || world.count::<MeshRenderer>() + world.count::<LodGroup>(),
        <[_]>::len,
    );
    let mut items = Vec::with_capacity(capacity);
    let mut paths = HashSet::new();
    // 整个世界没有这种列时，逐实体查找必然失败。
    let has_morph = world.count::<Morph>() != 0;
    let has_skeleton = world.count::<Skeleton>() != 0;
    let has_layers = world.count::<AnimationLayers>() != 0;
    let has_animator = world.count::<Animator>() != 0;
    let extract =
        |paths: &mut HashSet<Arc<str>>, key, entity, transform: &GlobalTransform, model: &str| {
            let material = world.get::<Material>(key);
            let morph_weights = if has_morph {
                world
                    .get::<Morph>(key)
                    .map(|morph| morph.weights.clone())
                    .unwrap_or_default()
            } else {
                Vec::new()
            };
            let pose = if has_skeleton {
                skeleton_pose(world, key)
            } else {
                None
            };
            // 场景骨骼姿态优先。没有 Skeleton 实体时才采样模型自带动画。
            // 混合层：状态机 / 时钟已由 `AnimationLayerSystem` 推进，这里只把组件
            // 投影成渲染侧参数；场景骨骼姿态（SkeletonPose）路径不消费模型层栈。
            let layers = if !has_layers || pose.is_some() {
                Vec::new()
            } else {
                build_layers(world, key)
            };
            let animation = if !has_animator || pose.is_some() {
                None
            } else {
                world
                    .get::<Animator>(key)
                    .filter(|animator| !animator.clip.is_empty())
                    .map(|animator| {
                        // 根运动配置在收集时解析，避免热路径重复读 RON。
                        let root_motion = xgc_world::RootMotion::parse(&animator.root_motion);
                        AnimatorSample {
                            clip: animator.clip.clone(),
                            time: animator.time,
                            looping: animator.looping,
                            blend_from: animator.blend_from.clone(),
                            blend_from_time: animator.blend_from_time,
                            blend_from_looping: animator.blend_from_looping,
                            blend_elapsed: animator.blend_elapsed,
                            blend_duration: animator.blend_duration,
                            additive_clip: animator.additive_clip.clone(),
                            additive_weight: animator.additive_weight,
                            additive_time: animator.additive_time,
                            additive_looping: animator.additive_looping,
                            root_motion_node: root_motion
                                .as_ref()
                                .map(|motion| motion.node.clone())
                                .unwrap_or_default(),
                            root_motion_axes: root_motion
                                .map(|motion| motion.axes)
                                .unwrap_or(xgc_world::ROOT_MOTION_AXES_DEFAULT),
                        }
                    })
            };
            DrawItem {
                entity,
                model: shared_path(paths, model),
                color: material.map_or([1.0; 4], |material| material.base_color),
                roughness: material.map_or(0.0, |material| material.roughness),
                metallic: material.map_or(0.0, |material| material.metallic),
                surface: [0.; 2],
                material_asset: shared_path(paths, material.map_or("", |material| &material.asset)),
                has_material: material.is_some(),
                metallic_override: material.is_some_and(|material| material.metallic_override),
                roughness_override: material.is_some_and(|material| material.roughness_override),
                transform: model_matrix(transform),
                pose,
                animation,
                layers,
                morph_weights,
                animated_morph: None,
            }
        };
    if let Some(ids) = selection {
        for &id in ids {
            let Some(key) = world.key(id) else { continue };
            if let Some(DrawCandidate {
                transform,
                model: Some(model),
            }) = draw_candidate(world, key, camera)
            {
                items.push(extract(&mut paths, key, id, transform, model));
            }
        }
    } else if let Some(pool) = workers.pool_for(capacity) {
        // 候选和 LOD 仍按世界顺序选定。各块只读世界、局部驻留路径，按原槽位收回结果。
        let mut inputs = Vec::with_capacity(capacity);
        visit_draw_candidates(world, camera, |key, id, transform, model| {
            inputs.push((key, id, transform, model));
        });
        pool.install(|| {
            inputs
                .par_iter()
                .with_min_len(CHUNK)
                .map_init(
                    || {
                        workers.mark();
                        HashSet::new()
                    },
                    |paths, &(key, id, transform, model)| extract(paths, key, id, transform, model),
                )
                .collect_into_vec(&mut items);
        });
    } else {
        visit_draw_candidates(world, camera, |key, id, transform, model| {
            items.push(extract(&mut paths, key, id, transform, model));
        });
    }
    // 持久 ID 在世界内唯一，排序没有同键次序可保留，避免申请与整个列表等大的暂存。
    items.sort_unstable_by_key(|item| item.entity);
    DrawList::from_sorted_items(items)
}

/// 蒙皮网格约定：沿 Parent 向上找到 Skeleton 根，读取该根的 `animation.pose`。
fn skeleton_pose(world: &World, mut key: EntityKey) -> Option<Vec<[f32; 16]>> {
    for _ in 0..64 {
        if world.get::<Skeleton>(key).is_some() {
            let pose = world.get::<SkeletonPose>(key)?;
            return ron::from_str(&pose.matrices).ok();
        }
        let parent = world.get::<Parent>(key)?;
        key = world.key(parent.entity)?;
    }
    None
}

/// 从 `animation.layers` 读取当前姿势采样参数。
///
/// 权重在这里只剩「是否生效」的判断，真正的混合在 `glb::layers`；层状态机 /
/// 时钟 / 淡入进度由模拟侧 `AnimationLayerSystem` 推进，渲染不重复算。
fn build_layers(world: &World, key: EntityKey) -> Vec<LayerSample> {
    let Some(component) = world.get::<AnimationLayers>(key) else {
        return Vec::new();
    };
    component
        .layers
        .iter()
        .map(|layer| LayerSample {
            mode: layer.mode,
            clip: layer.effective_clip().to_string(),
            time: layer.time,
            looping: layer.effective_looping(),
            weight: layer.weight.clamp(0.0, 1.0),
            fade: layer
                .fade_sample()
                .map(|(clip, time, looping, alpha)| (clip.to_string(), time, looping, alpha)),
            mask: layer.mask.clone(),
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::{build_draw_list_for_camera, explain_draw_model, ModelExtractionFailure};
    use xgc_world::{GlobalTransform, LodGroup, LodLevel, World};

    #[test]
    fn shadow_inputs_borrow_parent_joint_matrices_and_keep_unfiltered_framing() {
        use xgc_world::{MeshRenderer, Parent, Skeleton, SkeletonPose};
        let mut world = World::new();
        let bones = vec![crate::translation(5., -2., 3.)];
        let root = world.spawn((
            Skeleton { joint_count: 1 },
            SkeletonPose {
                matrices: ron::to_string(&bones).unwrap(),
            },
        ));
        let entity = world.entity(root).unwrap();
        for _ in 0..2 {
            world.spawn((
                GlobalTransform::default(),
                MeshRenderer {
                    model: "deck".into(),
                },
                Parent { entity },
            ));
        }
        let mut list = super::build_draw_list(&world);
        let inputs = super::collect_bounds_inputs(&world, Some(&list));
        assert_eq!(inputs.len(), 2);
        for (item, input) in list.items.iter().zip(&inputs) {
            assert_eq!(input.pose.as_deref(), Some(bones.as_slice()));
            assert!(std::ptr::eq(
                input.pose.as_deref().unwrap(),
                item.pose.as_deref().unwrap()
            ));
        }
        let first = list.items[0].entity;
        list.retain_entities(|id| id == first);
        assert_eq!(super::collect_bounds_inputs(&world, Some(&list)).len(), 2);
        assert_eq!(super::collect_bounds_inputs(&world, None).len(), 2);
    }

    #[test]
    fn camera_lod_prefers_smallest_fitting_limit_and_stable_ties() {
        let mut world = World::new();
        let key = world.spawn((
            GlobalTransform::default(),
            LodGroup {
                levels: [
                    ("", 1.0),
                    ("wide", 12.0),
                    ("unlimited", -1.0),
                    ("near", 4.0),
                    ("tied", 4.0),
                    ("nan", f32::NAN),
                ]
                .into_iter()
                .map(|(model, max_distance)| LodLevel {
                    model: model.into(),
                    max_distance,
                })
                .collect(),
            },
        ));
        let selected = |world: &World, distance: f32, bias: f32| {
            let eye = [distance, 0.0, 0.0];
            let model = build_draw_list_for_camera(world, eye, bias, &Default::default())
                .items
                .into_iter()
                .next()
                .map(|item| item.model);
            let explained = explain_draw_model(world, key, eye, bias);
            match model.as_deref() {
                Some(model) => assert_eq!(explained, Ok(model)),
                None => assert_eq!(explained, Err(ModelExtractionFailure::OutsideLodDistance)),
            }
            model
        };
        for (distance, bias, expected) in [
            (4.0, 1.0, "near"),
            (4.01, 1.0, "wide"),
            (13.0, 1.0, "unlimited"),
            (8.0, 2.0, "near"),
            (5.0, f32::NAN, "wide"),
            (f32::NAN, 1.0, "near"),
            (13.0, 0.0, "wide"),
            (13.0, -1.0, "wide"),
        ] {
            assert_eq!(selected(&world, distance, bias).as_deref(), Some(expected));
        }

        let levels = &mut world.get_mut::<LodGroup>(key).unwrap().levels;
        levels.remove(2);
        assert_eq!(selected(&world, 13.0, 1.0).as_deref(), Some("nan"));
        world.get_mut::<LodGroup>(key).unwrap().levels.pop();
        assert_eq!(selected(&world, 13.0, 1.0), None);
    }
}
