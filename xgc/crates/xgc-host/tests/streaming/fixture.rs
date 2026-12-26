use std::fs;
use std::path::Path;

use xgc_base::EntityId;
use xgc_world::{
    Camera, GlobalTransform, LodGroup, LodLevel, SceneEnvironment, Script, Transform, World,
    WorldData,
};

const ZONE_SPACING: f32 = 16.0;
pub(super) const CAMERA_Z: f32 = 4.0;
const LOD_RADIUS: f32 = 7.0;
const CAMERA_SCRIPT: &str = "camera.lua";
const READY_FILE: &str = "fixture-ready";
const FIXTURE_VERSION: &str = "xgc-s5-rgba8-v1\n";
pub(super) const FULL_RGBA8_BYTES: u64 = 2 * 1024 * 1024 * 1024;

#[derive(Clone, Copy)]
pub(super) struct Profile {
    pub(super) zones: usize,
    texture_edge: usize,
    pub(super) steps: i32,
    steps_per_zone: i32,
}

pub(super) const SMOKE: Profile = Profile {
    zones: 3,
    texture_edge: 32,
    steps: 48,
    steps_per_zone: 8,
};
pub(super) const FULL: Profile = Profile {
    zones: 128,
    texture_edge: 2048,
    steps: 3_600,
    steps_per_zone: 14,
};

impl Profile {
    fn turn_step(self) -> i32 {
        (self.zones as i32 - 1) * self.steps_per_zone
    }

    pub(super) fn camera_x(self, frame: i32) -> f32 {
        let outbound = frame + 1 - self.steps_per_zone;
        let step = outbound.min((2 * self.turn_step() - outbound).max(0));
        step as f32 * ZONE_SPACING / self.steps_per_zone as f32
    }

    pub(super) fn outbound_center(self, frame: i32) -> Option<usize> {
        let outbound = frame + 1 - self.steps_per_zone;
        ((0..=self.turn_step()).contains(&outbound) && outbound % self.steps_per_zone == 0)
            .then_some((outbound / self.steps_per_zone) as usize)
    }

    pub(super) fn zone_at(self, x: f32) -> Option<usize> {
        let zone = (x / ZONE_SPACING).round() as i32;
        let dx = x - zone as f32 * ZONE_SPACING;
        ((0..self.zones as i32).contains(&zone)
            && dx * dx + CAMERA_Z * CAMERA_Z <= LOD_RADIUS.powi(2))
        .then_some(zone as usize)
    }

    fn camera_script(self) -> String {
        format!(
            r#"local frame = 0
function update(ctx)
    frame = frame + 1
    local outbound = frame - {steps_per_zone}
    local step = math.min(outbound, math.max(0, {return_step} - outbound))
    set_pos(ctx, step * {ZONE_SPACING} / {steps_per_zone}, 0, {CAMERA_Z})
end
"#,
            steps_per_zone = self.steps_per_zone,
            return_step = 2 * self.turn_step(),
        )
    }

    pub(super) fn rgba8_bytes(self) -> u64 {
        self.zones as u64 * self.texture_edge as u64 * self.texture_edge as u64 * 4
    }
}

#[path = "../../../xgc-render/tests/support/textured_glb.rs"]
mod textured_glb;
use textured_glb::{model, verify_models, write_models};

pub(super) fn write_assets(root: &Path, profile: Profile) {
    fs::create_dir(root).expect("夹具目录必须尚不存在");
    write_models(root, profile.zones, profile.texture_edge);
    fs::write(root.join(CAMERA_SCRIPT), profile.camera_script()).unwrap();
    fs::write(root.join(READY_FILE), FIXTURE_VERSION).unwrap();
}

pub(super) fn verify_assets(root: &Path, profile: Profile) -> u64 {
    assert_eq!(
        fs::read_to_string(root.join(READY_FILE)).unwrap(),
        FIXTURE_VERSION
    );
    assert_eq!(
        fs::read_to_string(root.join(CAMERA_SCRIPT)).unwrap(),
        profile.camera_script()
    );
    verify_models(root, profile.zones, profile.texture_edge)
}

pub(super) fn scene(profile: Profile) -> (WorldData, EntityId) {
    let mut world = World::new();
    // 方向光的阴影包围盒会提前导入全部分区。均匀光照也让探针区分不同贴图。
    world.set_environment(SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    let camera_transform = Transform {
        position: [-ZONE_SPACING, 0.0, CAMERA_Z],
        ..Transform::default()
    };
    let camera = world.spawn((
        camera_transform,
        GlobalTransform::from_local(&camera_transform),
        Camera::default(),
        Script {
            paths: vec![CAMERA_SCRIPT.into()],
        },
    ));
    let camera_id = world.entity(camera).unwrap();
    for zone in 0..profile.zones {
        let transform = Transform {
            position: [zone as f32 * ZONE_SPACING, 0.0, 0.0],
            ..Transform::default()
        };
        world.spawn((
            transform,
            GlobalTransform::from_local(&transform),
            LodGroup {
                levels: vec![LodLevel {
                    model: model(zone),
                    max_distance: LOD_RADIUS,
                }],
            },
        ));
    }
    (world.world_data(), camera_id)
}

pub(super) fn restore(data: &WorldData) -> World {
    let mut world = World::new();
    world.restore_world_data(data).unwrap();
    world
}
