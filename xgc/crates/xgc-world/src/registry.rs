//! 内建组件的类型清单同时生成反射目录与世界工厂注册，避免 schema 宣告了世界无法构造的组件。

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use xgc_base::plugin_metadata::PluginMetadata;
use xgc_reflect::{Component, ComponentId, F32Component, Registry, RegistryError};

use super::{
    AnimationLayers, AnimationState, Animator, AudioGain, AudioListener, AudioMixer, AudioSource,
    Bone, Camera, CharacterController, CollisionLayer, GlobalTransform, LodGroup, Material,
    MeshRenderer, Morph, Name, Parent, ParticleEmitter, PhysicsBody, PrefabInstance, Script,
    Skeleton, SkeletonPose, Slope, Transform, UiElement, UiInput, UiInteraction, UiLayout,
    Velocity, World,
};

/// 项目组件目录。发布前整批校验，世界和工具只能消费已完成的定义。
#[derive(Debug)]
pub struct ProjectComponents {
    registry: Registry,
    // 仅记录归属。字段、默认值和文档仍由同一份反射目录提供。
    sources: BTreeMap<ComponentId, (usize, Arc<str>)>,
}

impl ProjectComponents {
    /// 描述是反射目录与组件列的共同来源，不需要加载描述所对应的 DLL。
    pub fn from_plugin_metadata<'a>(
        plugins: impl IntoIterator<Item = &'a PluginMetadata>,
    ) -> Result<Self, RegistryError> {
        let mut names = BTreeSet::new();
        let mut definitions = Vec::new();
        let mut sources = BTreeMap::new();
        for (index, plugin) in plugins.into_iter().enumerate() {
            if !names.insert(plugin.plugin_id.as_str()) {
                return Err(RegistryError::InvalidDefinition(format!(
                    "插件 ID 重复：{}",
                    plugin.plugin_id
                )));
            }
            let name: Arc<str> = Arc::from(plugin.plugin_id.as_str());
            for component in &plugin.components {
                sources.insert(ComponentId(component.id), (index, name.clone()));
                definitions.push(component);
            }
        }
        let mut registry = builtin_registry();
        for definition in definitions {
            registry.register_native(definition)?;
        }
        Ok(Self { registry, sources })
    }

    pub fn new(definitions: impl IntoIterator<Item = F32Component>) -> Result<Self, RegistryError> {
        let mut registry = builtin_registry();
        for definition in definitions {
            registry.register_f32(definition)?;
        }
        Ok(Self {
            registry,
            sources: BTreeMap::new(),
        })
    }

    /// 返回构造目录时的描述序号和插件标识。项目会话按清单顺序注册，
    /// 不能用组件名、编号范围或已排序的 schema 位置反查文件。
    pub fn plugin_source(&self, id: ComponentId) -> Option<(usize, &str)> {
        self.sources
            .get(&id)
            .map(|(index, name)| (*index, name.as_ref()))
    }

    pub fn registry(&self) -> &Registry {
        &self.registry
    }

    pub fn create_world(&self) -> World {
        World::with_project_registry(&self.registry).expect("项目目录已校验内建组件冲突")
    }

    /// 宿主只可将行为挂到同一套项目列上，不能把相同 ID 的另一套字段当成这个 ABI。
    pub fn matches_world(&self, world: &World) -> bool {
        let count = world
            .factories
            .values()
            .filter(|factory| matches!(factory, super::ComponentFactory::F32(_)))
            .count();
        let schemas = self.registry.f32_schemas();
        count == schemas.count()
            && self.registry.f32_schemas().all(|schema| {
                let Some(super::ComponentFactory::F32(actual)) =
                    world.factories.get(&ComponentId(schema.id))
                else {
                    return false;
                };
                super::f32_column::same_schema(schema, actual)
            })
    }
}

impl World {
    /// 按本世界实际持有的组件工厂还原注册目录。
    ///
    /// 预制体变体覆盖只在注册表里校验；脚本宿主拿到的是运行中的 `World`，
    /// 从工厂投影出目录可保证项目原生组件与热加载后的目录一致。
    pub fn registry(&self) -> Registry {
        let mut registry = Registry::new();
        let mut factories: Vec<_> = self.factories.iter().collect();
        factories.sort_unstable_by_key(|(id, _)| **id);
        for (_, factory) in factories {
            match factory {
                super::ComponentFactory::F32(schema) => {
                    registry.register_f32_schema(Arc::clone(schema))
                }
                super::ComponentFactory::Typed(factory) => (factory.register)(&mut registry),
            }
            .expect("世界组件工厂的组件编号和名称必须唯一");
        }
        registry
    }

    /// 用组件目录建立空世界，供宿主播入预制体等场景在独立世界中校验计划。
    pub fn with_project_registry(registry: &Registry) -> Result<Self, RegistryError> {
        let mut world = Self::new();
        for schema in registry.f32_schemas() {
            let id = ComponentId(schema.id);
            if world.factories.contains_key(&id) {
                return Err(RegistryError::DuplicateId(schema.id));
            }
            world
                .factories
                .insert(id, super::ComponentFactory::F32(Arc::clone(schema)));
            world.attachments.get_or_insert_with(Box::default);
        }
        Ok(world)
    }

    /// 为编辑历史、快照或预制体建立空世界。数据只提供实体和值，构造仍沿用当前组件目录。
    pub fn empty_with_same_components(&self) -> Self {
        Self {
            factories: self.factories.clone(),
            attachments: self.attachments.as_ref().map(|_| Box::default()),
            ..Self::new()
        }
    }
}

macro_rules! builtin_components {
    ($($component:ty),+ $(,)?) => {
        // 内建组件和项目标量列都是值存储。若引入可经共享引用改写的字段，须排除该列。
        pub(super) fn is_value_column(id: std::any::TypeId) -> bool {
            use std::any::TypeId;
            id == TypeId::of::<super::f32_column::F32Column>()
                $(|| id == TypeId::of::<Vec<$component>>())+
        }

        pub fn builtin_registry() -> Registry {
            let mut registry = Registry::new();
            $(
                registry.register::<$component>().unwrap_or_else(|error| {
                    panic!("内建组件 {} 注册失败：{error}", <$component as Component>::NAME)
                });
            )+
            registry
        }

        impl World {
            pub(crate) fn register_builtin_components(&mut self) {
                $(self.register_component::<$component>();)+
            }
        }
    };
}

builtin_components![
    Transform,
    Velocity,
    Name,
    Parent,
    GlobalTransform,
    CollisionLayer,
    super::StreamingSource,
    MeshRenderer,
    Material,
    Camera,
    LodGroup,
    Morph,
    Script,
    AudioSource,
    AudioListener,
    AudioGain,
    AudioMixer,
    PhysicsBody,
    CharacterController,
    Slope,
    Animator,
    Skeleton,
    Bone,
    SkeletonPose,
    AnimationState,
    AnimationLayers,
    UiElement,
    UiLayout,
    UiInteraction,
    UiInput,
    ParticleEmitter,
    PrefabInstance,
    super::Actions,
];
