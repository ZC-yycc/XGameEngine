//! 收集关模板只在创建时运行。相机、起点、目标和背景都是可编辑的内建组件。
use xgc_base::EntityId;
use xgc_world::{
    Camera, ComponentData, EntityData, GlobalTransform, Material, MeshRenderer, Name, Parent,
    Script, Transform, World, WorldData,
};

const SCRIPT: &str = "Scripts/Collect.lua";
pub(super) const ASSETS: &[(&str, &[u8])] = &[
    (
        SCRIPT,
        include_bytes!("../../app/project_manager/Collect.lua"),
    ),
    (
        "locales.ron",
        include_bytes!("../../app/project_manager/locales.ron"),
    ),
];

fn node(data: &mut WorldData, name: &str, pose: Transform) -> EntityId {
    let id = EntityId::from_raw(data.next_id);
    data.next_id += 1;
    let mut node = EntityData::new(id);
    node.components.extend([
        ComponentData::from_component(&Name { value: name.into() }),
        ComponentData::from_component(&pose),
        ComponentData::from_component(&GlobalTransform::from_local(&pose)),
    ]);
    data.entities.push(node);
    id
}

fn shape(
    data: &mut WorldData,
    name: &str,
    model: &str,
    position: [f32; 3],
    size: [f32; 2],
    angle: f32,
    rgb: [f32; 3],
) -> EntityId {
    let (z, w) = (angle.to_radians() * 0.5).sin_cos();
    let pose = Transform {
        position,
        scale: [size[0], size[1], 1.],
        rotation: [0., 0., z, w],
    };
    let id = node(data, name, pose);
    let [r, g, b] = rgb;
    data.entities.last_mut().unwrap().components.extend([
        ComponentData::from_component(&MeshRenderer {
            model: format!("builtin://{model}"),
        }),
        ComponentData::from_component(&Material {
            base_color: [r, g, b, 1.],
            ..Default::default()
        }),
    ]);
    id
}

pub(super) fn level() -> Result<World, String> {
    let mut data = WorldData {
        next_id: 1,
        ..Default::default()
    };
    // 平面图形使用均匀照明，避免默认的斜向光让朝向相机的彩色面只剩暗色轮廓。
    data.environment.ambient = [1.; 3];
    data.environment.lights.clear();
    node(
        &mut data,
        "Camera",
        Transform {
            position: [0., 0., 7.],
            ..Default::default()
        },
    );
    data.entities
        .last_mut()
        .unwrap()
        .components
        .push(ComponentData::from_component(&Camera::default()));
    // 独立根节点便于在编辑器移动目标。脚本读取场景实际位置，不需要同步修改坐标表。
    let player = shape(
        &mut data,
        "Player",
        "triangle",
        [-2.8, -1.4, 0.],
        [0.55, 0.72],
        0.,
        [0.05, 0.96, 0.94],
    );
    data.entities
        .last_mut()
        .unwrap()
        .components
        .push(ComponentData::from_component(&Script {
            paths: vec![SCRIPT.into()],
        }));
    for (i, [x, y]) in [[-2.8, 1.4], [2.8, 1.4], [2.8, -1.4]]
        .into_iter()
        .enumerate()
    {
        let id = shape(
            &mut data,
            &format!("Star.{}", i + 1),
            "quad",
            [x, y, 0.],
            [0.37, 0.37],
            45.,
            [1., 0.52, 0.035],
        );
        // 光芒置于可编辑的星星背后。点中心选中目标本身，拖动时整颗星一起移动。
        for size in [[2.1, 0.12], [0.12, 2.1]] {
            shape(
                &mut data,
                "Ray",
                "quad",
                [0., 0., -0.02],
                size,
                -45.,
                [1., 0.8, 0.22],
            );
            attach(&mut data, id);
        }
    }
    shape(
        &mut data,
        "Cockpit",
        "triangle",
        [0., -0.245, 0.015],
        [0.55, 0.42],
        0.,
        [0.002, 0.018, 0.056],
    );
    attach(&mut data, player);
    shape(
        &mut data,
        "Jet",
        "triangle",
        [0., -0.68, 0.01],
        [0.34, 0.35],
        180.,
        [0.98, 0.45, 0.06],
    );
    attach(&mut data, player);
    sky(&mut data);
    let mut world = World::new();
    world.restore_world_data(&data)?;
    // 星光和驾驶舱的变换相对于各自父节点。保存和预览前先得到与打开工程相同的世界坐标。
    xgc_sim::HierarchySystem::refresh_scene_globals(&mut world);
    Ok(world)
}

fn attach(data: &mut WorldData, entity: EntityId) {
    data.entities
        .last_mut()
        .unwrap()
        .components
        .push(ComponentData::from_component(&Parent { entity }));
}

// 背景归到同一层级分支，全部位于游戏平面后方，不抢占前景拾取。
fn sky(data: &mut WorldData) {
    let group = node(data, "Sky", Transform::default());
    let mut piece = |name: &str, model: &str, pos, size, tint| {
        shape(data, name, model, pos, size, 0., tint);
        attach(data, group);
    };
    piece(
        "Dusk",
        "quad",
        [0., 0., -3.],
        [44., 16.],
        [0.003, 0.009, 0.044],
    );
    for i in 0..30 {
        let x = ((i * 47) % 113) as f32 * 0.15 - 8.4;
        let y = ((i * 71) % 83) as f32 * 0.085 - 2.4;
        let d = 0.012 + (i % 4) as f32 * 0.009;
        piece("Spark", "quad", [x, y, -2.8], [d, d], [0.32, 0.56, 0.78]);
    }
    piece(
        "Moon",
        "sphere",
        [0., 0.23, -2.5],
        [2.12, 2.12],
        [1., 0.33, 0.13],
    );
    for i in 0..2 {
        let (z, tint) = if i == 0 {
            (-1.9, [0.04, 0.072, 0.18])
        } else {
            (-1.1, [0.006, 0.022, 0.081])
        };
        for j in -4..=4 {
            let x = j as f32 * 2.9 + i as f32 * 1.4;
            let top = -0.9 - 0.95 * i as f32 + (j as f32 * 4.7 + i as f32).sin() * 0.8;
            piece("Peak", "triangle", [x, top - 3.6, z], [12., 7.2], tint);
            if i == 0 {
                piece(
                    "Snow",
                    "triangle",
                    [x, top - 0.16, z + 0.01],
                    [0.54, 0.32],
                    [0.32, 0.32, 0.55],
                );
            }
        }
    }
    piece(
        "Lake",
        "quad",
        [0., -5.7, -0.9],
        [36., 6.],
        [0.008, 0.063, 0.14],
    );
    for i in 0..8 {
        let x = (i as f32 * 4.1).sin() * 0.35;
        piece(
            "Ripple",
            "quad",
            [x, -2.76 - i as f32 * 0.16, -0.85],
            [1.42 - i as f32 * 0.13, 0.033],
            [0.84, 0.37, 0.21],
        );
    }
}
