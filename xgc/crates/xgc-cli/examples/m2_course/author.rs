//! 用原生组件布局世界。角色、碰撞参数与 HUD 层级从原生项目复制。

use std::collections::BTreeMap;

use xgc_base::EntityId;
use xgc_store::ProjectSession;
use xgc_world::{
    remap_parent, AudioSource, Camera, Component, ComponentData, EntityData, GlobalTransform,
    Material, MeshRenderer, Name, Parent, PhysicsBody, SceneEnvironment, SceneLight, Script,
    Transform, UiElement, UiLayout, Value, WorldData,
};

use crate::layout::Stage;
use crate::{BEEP, BOX, COURSE_GUID, PLAYER_SCRIPT};

pub type Color = [f32; 4];
const CUBE: &str = "builtin://cube";
const HUD_NAMES: [&str; 6] = [
    "HUD",
    "HUD.Title",
    "HUD.Hint",
    "Bar.Background",
    "Bar.Fill",
    "HUD.ClickCount",
];

pub struct Templates {
    character: Vec<EntityData>,
    hud: Vec<EntityData>,
}

impl Templates {
    pub fn new(project: &ProjectSession) -> Result<Self, Box<dyn std::error::Error>> {
        fn select(world: &WorldData, names: &[&str]) -> Result<Vec<EntityData>, String> {
            names
                .iter()
                .map(|name| {
                    world
                        .entities
                        .iter()
                        .find(|entity| entity_name(entity) == Some(name))
                        .cloned()
                        .ok_or_else(|| format!("XGame 原生项目缺少模板实体 {name}"))
                })
                .collect()
        }
        let character = project
            .manifest()
            .scene_catalog
            .select(Some("scenes/character.json"))?
            .0;
        let showcase = project
            .manifest()
            .scene_catalog
            .select(Some("scenes/showcase.json"))?
            .0;
        Ok(Self {
            character: select(
                &project.load_scene(&character.world)?,
                &["Player", "Player.Visual"],
            )?,
            hud: select(&project.load_scene(&showcase.world)?, &HUD_NAMES)?,
        })
    }
}

fn entity_name(entity: &EntityData) -> Option<&str> {
    entity
        .components
        .iter()
        .find(|component| component.component == Name::ID)?
        .fields
        .iter()
        .find(|(field, _)| field == "value")?
        .1
        .as_string()
}

fn set_component<T: Component>(entity: &mut EntityData, value: &T) {
    let data = ComponentData::from_component(value);
    match entity
        .components
        .iter_mut()
        .find(|row| row.component == T::ID)
    {
        Some(existing) => *existing = data,
        None => entity.components.push(data),
    }
}

pub struct AuthoredScene<'a> {
    next_id: &'a mut u64,
    entities: Vec<EntityData>,
    environment: SceneEnvironment,
    stage: Stage,
    targets: u32,
}

impl<'a> AuthoredScene<'a> {
    pub fn new(next_id: &'a mut u64, stage: Stage) -> Self {
        let sun = SceneLight::directional("海岸日光", [-0.4, -0.78, -0.53], stage.light, 1.7);
        Self {
            next_id,
            entities: Vec::new(),
            environment: SceneEnvironment {
                lights: vec![sun],
                ambient: stage.ambient,
            },
            stage,
            targets: 0,
        }
    }

    fn allocate(&mut self) -> EntityId {
        let id = EntityId::from_raw(*self.next_id);
        *self.next_id = self.next_id.checked_add(1).expect("项目实体 ID 已耗尽");
        id
    }

    fn copy_group(&mut self, templates: &[EntityData]) -> Vec<EntityData> {
        let mapping: BTreeMap<_, _> = templates
            .iter()
            .map(|entity| (entity.id, self.allocate()))
            .collect();
        templates
            .iter()
            .cloned()
            .map(|mut entity| {
                remap_parent(&mut entity, &mapping);
                entity.id = mapping[&entity.id];
                entity.revision = 0;
                entity
            })
            .collect()
    }

    fn spawn(&mut self, name: impl Into<String>, components: Vec<ComponentData>) -> EntityId {
        let id = self.allocate();
        let mut entity = EntityData::new(id);
        entity.components.push(data(&Name { value: name.into() }));
        entity.components.extend(components);
        self.entities.push(entity);
        id
    }

    pub fn add_templates(&mut self, templates: &Templates, height: f32) -> Result<(), String> {
        let mut character = self.copy_group(&templates.character);
        let player = &mut character[0];
        let player_id = player.id;
        let script = player
            .components
            .iter_mut()
            .find(|component| component.component == Script::ID)
            .and_then(|component| {
                component
                    .fields
                    .iter_mut()
                    .find(|(name, _)| name == "paths")
            })
            .ok_or("Player 模板未挂载角色脚本")?;
        let Value::List(paths) = &mut script.1 else {
            return Err("Player 模板脚本列表格式有误".into());
        };
        if paths.as_slice() != [Value::String(PLAYER_SCRIPT.into())] {
            return Err("Player 模板未使用 XGame 原生角色脚本".into());
        }
        paths.push(Value::String(format!("guid://{COURSE_GUID}")));
        let player_local = Transform {
            position: [0.0, height + 0.05, 0.0],
            ..Transform::default()
        };
        let player_global = GlobalTransform::from_local(&player_local);
        set_component(player, &player_local);
        set_component(player, &player_global);
        set_component(
            &mut character[1],
            &Material {
                base_color: [0.96, 0.34, 0.06, 1.0],
                roughness: 0.38,
                roughness_override: true,
                ..Material::default()
            },
        );
        self.entities.extend(character);
        // 相机固定朝北，转弯后 WASD 仍与画面方向一致。
        let tilt = -0.48_f32 / 2.0;
        let camera_local = Transform {
            position: [0.0, 6.8, 9.2],
            rotation: [tilt.sin(), 0.0, 0.0, tilt.cos()],
            ..Transform::default()
        };
        self.spawn(
            "Course.Camera",
            vec![
                data(&Parent { entity: player_id }),
                data(&camera_local),
                data(&GlobalTransform::compose(&player_global, &camera_local)),
                data(&Camera {
                    fov_y_deg: 55.0,
                    far: 190.0,
                    ..Camera::default()
                }),
            ],
        );
        // 声音由过关脚本触发；声明组件引用供检查和整包资产收集。
        self.spawn(
            "Course.Chime",
            vec![data(&AudioSource {
                clip: BEEP.into(),
                spatial: false,
                ..AudioSource::default()
            })],
        );
        self.add_hud(templates);
        Ok(())
    }

    fn add_hud(&mut self, templates: &Templates) {
        let mut hud = self.copy_group(&templates.hud);
        let root_id = hud[0].id;
        let accent = self.stage.accent;
        let mut root = panel([22.0, 22.0], [436.0, 177.0], [0.014, 0.024, 0.041, 0.95]);
        root.border_color = [0.073, 0.139, 0.173, 1.0];
        root.border_width = 1.0;
        root.corner_radius = 12.0;
        let mut title = label([18.0, 10.0], [396.0, 46.0], self.stage.title, 26.0, accent);
        title.bold = true;
        let objective = label(
            [18.0, 49.0],
            [396.0, 74.0],
            self.stage.hint,
            17.0,
            [0.93; 4],
        );
        let track = panel([18.0, 108.0], [396.0, 114.0], [0.056, 0.092, 0.12, 1.0]);
        let fill = panel([0.0, 0.0], [0.0, 6.0], accent);
        let meter = label(
            [18.0, 76.0],
            [396.0, 102.0],
            "准备出发",
            15.0,
            [0.59, 0.73, 0.82, 1.0],
        );
        for (entity, ui) in hud
            .iter_mut()
            .zip([root, title, objective, track, fill, meter])
        {
            entity
                .components
                .retain(|component| component.component != Script::ID);
            set_component(entity, &ui);
        }
        self.entities.extend(hud);
        self.spawn(
            "HUD.Controls",
            vec![
                data(&Parent { entity: root_id }),
                data(&UiLayout::default()),
                data(&label(
                    [18.0, 119.0],
                    [396.0, 143.0],
                    self.stage.controls,
                    14.0,
                    [0.48, 0.62, 0.71, 1.0],
                )),
            ],
        );
    }

    pub fn block(
        &mut self,
        name: impl Into<String>,
        center: [f32; 3],
        size: [f32; 3],
        color: Color,
    ) {
        self.mesh(name, center, size, color, CUBE, false);
    }

    pub fn solid(
        &mut self,
        name: impl Into<String>,
        center: [f32; 3],
        size: [f32; 3],
        color: Color,
    ) {
        self.mesh(name, center, size, color, CUBE, true);
    }

    fn mesh(
        &mut self,
        name: impl Into<String>,
        center: [f32; 3],
        size: [f32; 3],
        color: Color,
        model: &str,
        collides: bool,
    ) {
        // 世界与渲染系统共用同一份局部布局，首次更新前也能看到网格。
        let transform = Transform {
            position: center,
            scale: size,
            ..Transform::default()
        };
        let mut components = vec![
            data(&transform),
            data(&GlobalTransform::from_local(&transform)),
            data(&MeshRenderer {
                model: model.into(),
            }),
            data(&Material {
                base_color: color,
                roughness: 0.72,
                roughness_override: true,
                ..Material::default()
            }),
        ];
        if collides {
            components.push(data(&PhysicsBody {
                kind: "static".into(),
                shape: "cuboid".into(),
                half_extents: size.map(|meters| meters * 0.5),
                ..PhysicsBody::default()
            }));
        }
        self.spawn(name, components);
    }

    pub fn target(&mut self, x: f32, floor: f32, z: f32) {
        self.targets += 1;
        self.mesh(
            format!("Course.Target.{:02}", self.targets),
            [x, floor + 0.9, z],
            [0.82, 1.78, 0.82],
            [0.14, 0.22, 0.29, 1.0],
            BOX,
            false,
        );
    }

    pub fn finish(self) -> WorldData {
        WorldData {
            next_id: *self.next_id,
            entities: self.entities,
            environment: self.environment,
            ..WorldData::default()
        }
    }
}

fn data<T: Component>(component: &T) -> ComponentData {
    ComponentData::from_component(component)
}

fn panel(min: [f32; 2], max: [f32; 2], color: Color) -> UiElement {
    UiElement {
        offset_min: min,
        offset_max: max,
        background: color,
        interactable: false,
        corner_radius: 3.0,
        ..UiElement::default()
    }
}

fn label(min: [f32; 2], max: [f32; 2], text: &str, size: f32, color: Color) -> UiElement {
    UiElement {
        kind: "text".into(),
        offset_min: min,
        offset_max: max,
        text: text.into(),
        text_size: size,
        text_color: color,
        wrap: false,
        interactable: false,
        ..UiElement::default()
    }
}
