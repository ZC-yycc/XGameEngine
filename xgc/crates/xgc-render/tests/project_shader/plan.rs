//! 目录不读远区贴图。预取结果只有在原文一致且材质进入画面时才能提交。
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

#[test]
fn predicted_maps_require_matching_bytes_and_current_request() {
    use std::{sync::Arc, time::Instant};
    let (root, world) = fixture();
    let gpu = GpuContext::headless().expect("需要硬件渲染设备");
    let list: Arc<[String]> = vec!["3.mat".into()].into();
    fs::write(
        root.0.join("3.mat"),
        format!("(maps:Some((albedo:Some(\"guid://{:032x}\"))))", 4),
    )
    .unwrap();
    let mut pictures = Vec::new();
    for case in ["确认", "取消", "重载", "改图", "损坏"] {
        png_file(&root.0, 4, [255, 0, 0, 255], 8);
        let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
        renderer.plan_project_materials(Some(&list)).unwrap();
        let start = Instant::now();
        while renderer.prefetch_project_maps(Some(&list)) == 0 {
            assert!(start.elapsed().as_secs() < 10);
            std::thread::yield_now();
        }
        assert_eq!(renderer.project_texture_bytes(), 0);
        assert!(renderer.meshes().cached_material("3.mat").is_none());
        assert_eq!(renderer.surface_installations(), 0);
        match case {
            "取消" => assert_eq!(renderer.prefetch_project_maps(None), 0),
            "重载" => {
                renderer.reload_project_materials(&gpu).unwrap();
            }
            "改图" => png_file(&root.0, 4, [0, 255, 0, 255], 8),
            "损坏" => {
                fs::write(root.0.join("4.png"), b"bad").unwrap();
                assert!(renderer
                    .preload_project_materials(&gpu, &["3.mat"])
                    .is_err());
                assert_eq!(renderer.project_texture_bytes(), 0);
                png_file(&root.0, 4, [255, 0, 0, 255], 8);
            }
            _ => {}
        }
        let actual = draw(&gpu, &mut renderer, &world);
        let stats = renderer.material_update_stats();
        assert_eq!(
            stats.prefetched_layers,
            usize::from(case == "确认"),
            "{case}"
        );
        assert_eq!((stats.decoded_layers, stats.uploaded_bytes), (1, 256));
        let mut direct = Renderer::new(MeshCache::with_assets(paths(&root.0)));
        assert_eq!(draw(&gpu, &mut direct, &world), actual);
        pictures.push(actual);
    }
    assert_eq!(pictures[0], pictures[1]);
    assert_ne!(pictures[0], pictures[3]);
}

#[test]
fn prediction_limits_count_and_combined_png_and_pixel_bytes() {
    use std::{sync::Arc, time::Instant};
    let (root, _) = fixture();
    let mut names = Vec::new();
    for i in 4..=16 {
        let name = format!("{i}.mat");
        // 第一张仅 RGBA 就占满 16 MiB，连同 PNG 必须排除。末张超过请求张数。
        png_file(&root.0, i, [0, 128, 0, 255], if i == 4 { 2048 } else { 8 });
        fs::write(
            root.0.join(&name),
            format!("(maps:Some((albedo:Some(\"guid://{i:032x}\"))))"),
        )
        .unwrap();
        names.push(name);
    }
    let names: Arc<[String]> = names.into();
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    renderer.plan_project_materials(Some(&names)).unwrap();
    let start = Instant::now();
    loop {
        let count = renderer.prefetch_project_maps(Some(&names));
        if count > 0 {
            assert_eq!(count, 11);
            break;
        }
        assert!(start.elapsed().as_secs() < 10);
        std::thread::yield_now();
    }
    assert_eq!(renderer.prefetch_project_maps(None), 0);
    assert_eq!(renderer.project_texture_bytes(), 0);
}
