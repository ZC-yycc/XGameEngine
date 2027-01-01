use super::*;

fn check_variant(renderer: &Renderer, hit: bool, compiled: bool) {
    let stats = renderer.material_update_stats();
    assert_eq!((stats.variant_hit, stats.variant_compiled), (hit, compiled));
    if hit {
        assert_eq!((stats.validate_us, stats.pipeline_us), (0, 0));
    }
}

#[test]
fn variants_use_only_successfully_published_versions_in_recency_order() {
    let (root, world) = fixture();
    let gpu = GpuContext::headless().unwrap();
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    renderer.set_sample_count(1);
    let path = root.0.join("Shaders/Rain.wgsl");
    let first = draw(&gpu, &mut renderer, &world);
    check_variant(&renderer, false, true);

    let source = |n| RAIN.replace("s.strength", &format!("s.strength * 0.{n}"));
    for n in 1..=3 {
        fs::write(&path, source(n)).unwrap();
        assert!(renderer.reload_project_materials(&gpu).unwrap());
        check_variant(&renderer, false, true);
    }
    fs::write(&path, RAIN).unwrap();
    let id = renderer.request_material_reload(&gpu).unwrap();
    assert!(finish_update(&gpu, &mut renderer, id).unwrap());
    check_variant(&renderer, true, false);
    assert_eq!(first, draw(&gpu, &mut renderer, &world));

    // 候选完成后，当前采样数已变。它既不能替换现有管线，也不能占据一个缓存槽。
    fs::write(&path, source(4)).unwrap();
    let id = renderer.request_material_reload(&gpu).unwrap();
    renderer.set_sample_count(4);
    assert!(finish_update(&gpu, &mut renderer, id)
        .unwrap_err()
        .contains("采样"));
    renderer.set_sample_count(1);
    fs::write(&path, "fn broken(").unwrap();
    assert!(renderer.reload_project_materials(&gpu).is_err());
    check_variant(&renderer, false, false);
    assert_eq!(first, draw(&gpu, &mut renderer, &world));

    // 第五组挤掉 1，刚刚回访的初始版和 2 都应保留。
    for (text, hit) in [
        (source(4), false),
        (RAIN.to_owned(), true),
        (source(2), true),
        (source(1), false),
    ] {
        fs::write(&path, text).unwrap();
        assert!(renderer.reload_project_materials(&gpu).unwrap());
        check_variant(&renderer, hit, !hit);
    }
    fs::write(root.0.join("1.mat"), binding(1, 0.5)).unwrap();
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    check_variant(&renderer, false, false);
    assert_eq!(centers(&draw(&gpu, &mut renderer, &world))[1], [13, 0, 0]);
}

#[test]
fn variants_keep_layout_and_fresh_data_separate() {
    let (root, world) = fixture();
    let gpu = GpuContext::headless().unwrap();
    png_file(&root.0, 3, [255, 0, 0, 255], 8);
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    renderer.set_sample_count(1);
    let plain = draw(&gpu, &mut renderer, &world);
    let mat = root.0.join("0.mat");
    let mapped = format!("(maps:Some((albedo:Some(\"guid://{:032x}\"))))", 3);
    fs::write(&mat, &mapped).unwrap();
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    check_variant(&renderer, false, true);
    assert_eq!(centers(&draw(&gpu, &mut renderer, &world))[0], [255, 0, 0]);
    fs::write(&mat, "(base_color:(0.0,1.0,0.0,1.0))").unwrap();
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    check_variant(&renderer, true, false);
    assert_eq!(plain, draw(&gpu, &mut renderer, &world));

    fs::write(&mat, &mapped).unwrap();
    fs::write(root.0.join("3.png"), b"broken").unwrap();
    assert!(renderer.reload_project_materials(&gpu).is_err());
    check_variant(&renderer, false, false);
    assert_eq!(plain, draw(&gpu, &mut renderer, &world));

    png_file(&root.0, 3, [0, 0, 255, 255], 8);
    fs::write(root.0.join("1.mat"), binding(1, 0.75)).unwrap();
    let id = renderer.request_material_reload(&gpu).unwrap();
    assert!(finish_update(&gpu, &mut renderer, id).unwrap());
    check_variant(&renderer, true, false);
    assert_eq!(renderer.material_update_stats().uploaded_bytes, 8 * 8 * 4);
    assert_eq!(
        centers(&draw(&gpu, &mut renderer, &world))[..2],
        [[0, 0, 255], [191, 0, 0]]
    );
}

#[test]
fn samples_device_and_host_override_are_not_interchangeable() {
    let (root, world) = fixture();
    let gpu = GpuContext::headless().unwrap();
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    renderer.set_sample_count(1);
    let one = draw(&gpu, &mut renderer, &world);
    let other = GpuContext::headless().unwrap();
    assert!(renderer
        .reload_project_materials(&other)
        .unwrap_err()
        .contains("设备"));
    assert!(renderer
        .request_material_reload(&other)
        .unwrap_err()
        .contains("设备"));
    assert!(renderer
        .set_surface_shader(&other, "rain", RAIN)
        .unwrap_err()
        .contains("设备"));
    assert_eq!(one, draw(&gpu, &mut renderer, &world));
    for (samples, hit) in [
        (gpu.scene_sample_count(), gpu.scene_sample_count() == 1),
        (1, true),
    ] {
        assert!(renderer.set_surface_shader(&gpu, "rain", RAIN).unwrap());
        assert!(renderer.clear_surface_shader());
        renderer.set_sample_count(samples);
        let image = draw(&gpu, &mut renderer, &world);
        check_variant(&renderer, hit, !hit);
        assert_eq!(centers(&image), centers(&one));
    }
}
