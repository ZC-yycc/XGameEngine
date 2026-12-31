//! 远区的着色器已登记，纹理仍未读取。进入后与直接装入的像素比对。
use super::*;

#[test]
fn cell_plan_compiles_before_appearance_without_reading_remote_images() {
    use std::sync::Arc;
    let (root, mut world) = fixture();
    let gpu = GpuContext::headless().expect("需要硬件渲染设备");
    let list: Arc<[String]> = (0..4).map(|i| format!("{i}.mat")).collect();
    let mut remote = vec![];
    world.for_each_mut::<Material>(|key, mat| {
        remote.push((key, std::mem::replace(&mut mat.asset, "0.mat".into())));
    });
    png_file(&root.0, 4, [255, 0, 0, 255], 8);
    let mapped = format!("(maps:Some((albedo:Some(\"guid://{:032x}\"))))", 4);
    fs::write(root.0.join("3.mat"), mapped).unwrap();
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    let png = root.0.join("4.png");
    let bytes = fs::read(&png).unwrap();
    fs::remove_file(&png).unwrap();
    renderer.plan_project_materials(Some(&list)).unwrap();
    let initial = draw(&gpu, &mut renderer, &world);
    assert_eq!(renderer.project_texture_bytes(), 12);
    assert_eq!(renderer.material_update_stats().uploaded_bytes, 0);
    assert_eq!(renderer.surface_installations(), 1);
    assert!(renderer.meshes().cached_material("3.mat").is_none());
    assert!(!renderer.reload_project_materials(&gpu).unwrap());
    let invalid: Arc<[String]> = vec!["missing.mat".into()].into();
    assert!(renderer.plan_project_materials(Some(&invalid)).is_err());
    fs::write(root.0.join("Shaders/Rain.wgsl"), "bad shader").unwrap();
    assert!(renderer.reload_project_materials(&gpu).is_err());
    assert_eq!(draw(&gpu, &mut renderer, &world), initial);
    fs::write(root.0.join("Shaders/Rain.wgsl"), RAIN).unwrap();
    fs::write(&png, bytes).unwrap();
    for (key, name) in remote {
        world.get_mut::<Material>(key).unwrap().asset = name;
    }
    renderer.plan_project_materials(Some(&list)).unwrap();
    let actual = draw(&gpu, &mut renderer, &world);
    assert_eq!(renderer.material_update_stats().uploaded_bytes, 256);
    assert_eq!(renderer.surface_installations(), 1);
    assert_ne!(initial, actual);
    let mut direct = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    assert_eq!(draw(&gpu, &mut direct, &world), actual);
    renderer.plan_project_materials(None).unwrap();
    assert_eq!(draw(&gpu, &mut renderer, &world), actual);
}
