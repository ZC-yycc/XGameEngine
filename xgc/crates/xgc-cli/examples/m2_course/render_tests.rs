use std::fs;
use std::path::{Path, PathBuf};

use xgc_render::{build_draw_list, camera_view_projection_with_eye, transform_point};
use xgc_sim::{HierarchySystem, System, UiLayoutSystem, DEFAULT_UI_VIEWPORT};
use xgc_store::ProjectSession;
use xgc_world::{MeshRenderer, Name, Transform, UiLayout, World};

struct Scratch(PathBuf);

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

#[test]
fn authored_stages_have_a_follow_camera_visible_geometry_and_controls() {
    let root = std::env::temp_dir().join(format!("xgc-m2-course-{}", std::process::id()));
    fs::create_dir(&root).unwrap();
    let scratch = Scratch(root);
    let original = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let migrated = scratch.0.join("migrated");
    let generated = scratch.0.join("generated");
    xgc_migrate::migrate_old_project(&original, &migrated, false).unwrap();
    super::generate(&migrated, &generated).unwrap();

    let project = ProjectSession::open(&generated).unwrap();
    assert_eq!(project.manifest().scene_catalog.files.len(), 3);
    for scene in &project.manifest().scene_catalog.files {
        let mut world = World::new();
        world
            .restore_world_data(&project.load_scene(&scene.world).unwrap())
            .unwrap();
        let [width, height] = DEFAULT_UI_VIEWPORT;
        let (projection, original_eye) = camera_view_projection_with_eye(&world, width, height)
            .expect("相机需要全局变换才能进入实际视口");
        let mut player = None;
        let mut controls = None;
        world.for_each::<Name>(|key, name| match name.value.as_str() {
            "Player" => player = Some(key),
            "HUD.Controls" => controls = Some(key),
            _ => {}
        });
        let player = player.unwrap();
        let local = world.get::<Transform>(player).unwrap();
        let [x, y, z] = local.position;
        let [x_clip, y_clip, z_clip, w] = transform_point(projection, [x, y + 0.9, z, 1.0]);
        assert!(w > 0.0 && x_clip.abs() < w && y_clip.abs() < w && z_clip > 0.0 && z_clip < w);

        let mut meshes = 0;
        world.for_each::<MeshRenderer>(|_, _| meshes += 1);
        assert!(meshes > 1);
        assert_eq!(build_draw_list(&world).items.len(), meshes);

        world.get_mut::<Transform>(player).unwrap().position[2] -= 10.0;
        HierarchySystem::default().run(&mut world, 1.0 / 60.0);
        let (_, eye) = camera_view_projection_with_eye(&world, width, height).unwrap();
        assert!((eye[2] - original_eye[2] + 10.0).abs() < 1e-4);

        UiLayoutSystem::default().run(&mut world, 1.0 / 60.0);
        let layout = world
            .get::<UiLayout>(controls.unwrap())
            .expect("按键提示需要布局结果");
        assert!(layout.visible && layout.rect[2] > 300.0 && layout.rect[3] > 0.0);
    }
}
