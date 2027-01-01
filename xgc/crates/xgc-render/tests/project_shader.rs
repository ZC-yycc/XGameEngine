//! 原生材质以 GUID 引用作者 WGSL，同一网格一次绘制覆盖多个程序。
use std::{
    fs,
    path::{Path, PathBuf},
};
use xgc_asset::{AssetPaths, SearchPaths};
use xgc_render::{
    orthographic_rh, GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage, SceneShading,
    SceneView,
};
use xgc_world::{GlobalTransform, Material, MeshRenderer, World};

const RAIN: &str = "fn xgc_surface(s: XgcSurface) -> XgcMaterial {
    return XgcMaterial(vec3<f32>(s.strength,0.,0.), 0.2,0.3);
}";
const ROCK: &str = "fn xgc_surface(s: XgcSurface) -> XgcMaterial {
    return XgcMaterial(vec3<f32>(0.,0.,s.strength), 0.3,0.7);
}";

struct Root(PathBuf);
impl Drop for Root {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn fixture() -> (Root, World) {
    let path = std::env::temp_dir().join(format!(
        "xgc-surface-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&path).unwrap();
    let root = Root(path);
    fs::create_dir(root.0.join("Shaders")).unwrap();
    for (n, name, text) in [(1, "Rain", RAIN), (2, "Rock", ROCK)] {
        fs::write(root.0.join(format!("Shaders/{name}.wgsl")), text).unwrap();
        fs::write(
            root.0.join(format!("Shaders/{name}.wgsl.meta")),
            format!("(guid: \"{n:032x}\")"),
        )
        .unwrap();
    }
    let mut world = World::new();
    for (i, (n, strength)) in [(0, 1.), (1, 1.), (2, 1.), (1, 0.25)]
        .into_iter()
        .enumerate()
    {
        let asset = format!("{i}.mat");
        let text = if n == 0 {
            "(base_color:(0.0,1.0,0.0,1.0))".to_owned()
        } else {
            binding(n, strength)
        };
        fs::write(root.0.join(&asset), text).unwrap();
        world.spawn((
            GlobalTransform {
                position: [i as f32 - 1.5, 0., -2.],
                scale: [0.8; 3],
                ..Default::default()
            },
            MeshRenderer {
                model: "builtin://quad".into(),
            },
            Material {
                asset,
                ..Default::default()
            },
        ));
    }
    (root, world)
}

fn binding(n: u32, strength: f32) -> String {
    format!("(shader:Some((source:\"guid://{n:032x}\",strength:{strength:?})))")
}

fn paths(root: &Path) -> AssetPaths {
    AssetPaths::new(
        root,
        SearchPaths::default(),
        Some(xgc_asset::scan(root).unwrap()),
    )
    .with_shader_root(Some("Shaders"))
}

fn draw(gpu: &GpuContext, renderer: &mut Renderer, world: &World) -> Vec<u8> {
    draw_mode(gpu, renderer, world, SceneShading::BaseColor)
}

fn draw_mode(
    gpu: &GpuContext,
    renderer: &mut Renderer,
    world: &World,
    shading: SceneShading,
) -> Vec<u8> {
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "project-shader",
            "rgba8unorm",
            256,
            64,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let mut view = SceneView::new(
        texture,
        (orthographic_rh(-2., 2., -0.5, 0.5, 0.1, 5.), [0.; 3]),
    );
    view.shading = shading;
    let stats = renderer.render_view(gpu, world, view).unwrap();
    assert_eq!((stats.draws, stats.draw_calls), (4, 1));
    gpu.read_texture_rgba8(texture, 256, 64).unwrap()
}

fn png_file(root: &Path, n: u32, rgba: [u8; 4], side: u32) {
    let image = root.join(format!("{n}.png"));
    fs::write(
        root.join(format!("{n}.png.meta")),
        format!("(guid:\"{n:032x}\")"),
    )
    .unwrap();
    let mut encoder = png::Encoder::new(fs::File::create(image).unwrap(), side, side);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    encoder
        .write_header()
        .unwrap()
        .write_image_data(&rgba.repeat((side * side) as usize))
        .unwrap();
}

#[path = "project_shader/helpers.rs"]
mod helpers;
#[path = "project_shader/plan.rs"]
mod plan;
#[path = "project_shader/variants.rs"]
mod variants;

#[test]
fn linear_maps_and_normal_reach_lighting_in_one_draw() {
    let (root, world) = fixture();
    let gpu = GpuContext::headless().expect("需要硬件渲染设备");
    png_file(&root.0, 3, [128, 188, 255, 255], 8);
    png_file(&root.0, 4, [255, 128, 128, 255], 4);
    png_file(&root.0, 5, [17, 96, 196, 255], 4);
    let text=format!("(metallic:1.0,roughness:1.0,maps:Some((albedo:Some(\"guid://{:032x}\"),normal:Some(\"guid://{:032x}\"),metallic_roughness:Some(\"guid://{:032x}\"))))",3,4,5);
    fs::write(root.0.join("1.mat"), &text).unwrap();
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    let render = |r: &mut Renderer, shading| centers(&draw_mode(&gpu, r, &world, shading))[1];
    let color = render(&mut renderer, SceneShading::BaseColor);
    println!("基色 {color:?}");
    assert!(color[0].abs_diff(55) <= 1 && color[1].abs_diff(128) <= 1 && color[2] == 255);
    let metal = render(&mut renderer, SceneShading::Metallic);
    let rough = render(&mut renderer, SceneShading::Roughness);
    let normal = render(&mut renderer, SceneShading::Normals);
    println!("金属 {metal:?} 粗糙 {rough:?} 法线 {normal:?}");
    assert_eq!(metal, [196; 3]);
    assert_eq!(rough, [96; 3]);
    assert!(normal[0] >= 254 && normal[1].abs_diff(128) <= 2 && normal[2].abs_diff(128) <= 2);
    let installs = renderer.surface_installations();
    // 相同文件身份下更换贴图，不能重编程序或覆盖最后可用数据。
    fs::write(root.0.join("3.png"), b"broken").unwrap();
    assert!(renderer
        .reload_project_materials(&gpu)
        .unwrap_err()
        .contains("3.png"));
    assert_eq!(render(&mut renderer, SceneShading::BaseColor), color);
    png_file(&root.0, 3, [0, 255, 0, 255], 8);
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    assert_eq!(render(&mut renderer, SceneShading::BaseColor), [0, 255, 0]);
    assert_eq!(renderer.surface_installations(), installs);
    fs::write(root.0.join("1.mat"), "()").unwrap();
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    assert_eq!(render(&mut renderer, SceneShading::BaseColor), [255; 3]);
}

#[test]
fn texture_arrays_keep_layers_and_average_minified_linear_light() {
    let (root, mut world) = fixture();
    let gpu = GpuContext::headless().expect("需要硬件渲染设备");
    let side = 64;
    // 同一个黑白棋盘在近处可见方格，缩小时线性均值必须接近 0.5。
    png_file(&root.0, 3, [0; 4], side);
    png_file(&root.0, 4, [255, 0, 0, 255], side);
    png_file(&root.0, 5, [0, 255, 0, 255], side);
    let mut data = Vec::new();
    for y in 0..side {
        for x in 0..side {
            let c = if (x + y) % 2 == 0 { 255 } else { 0 };
            data.extend([c, c, c, 255]);
        }
    }
    {
        let mut encoder =
            png::Encoder::new(fs::File::create(root.0.join("3.png")).unwrap(), side, side);
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        encoder
            .write_header()
            .unwrap()
            .write_image_data(&data)
            .unwrap();
    }
    for (index, (id, scale)) in [(3, 0.125), (4, 1.), (5, 1.), (3, 16.)]
        .into_iter()
        .enumerate()
    {
        fs::write(
            root.0.join(format!("{index}.mat")),
            format!("(maps:Some((albedo:Some(\"guid://{id:032x}\"),uv_scale:{scale:?})))"),
        )
        .unwrap();
    }
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    let mut near = (255, 0);
    let mut far = (255, 0);
    for _ in 0..16 {
        let pixels = draw(&gpu, &mut renderer, &world);
        let colors = centers(&pixels);
        assert_eq!(colors[1], [255, 0, 0]);
        assert_eq!(colors[2], [0, 255, 0]);
        for y in 16..48 {
            for x in 16..48 {
                let offset = (y * 256 + x) * 4;
                let a = pixels[offset];
                let b = pixels[offset + 192 * 4];
                near = (near.0.min(a), near.1.max(a));
                far = (far.0.min(b), far.1.max(b));
            }
        }
        world.for_each_mut::<GlobalTransform>(|_, pose| pose.position[0] += 0.003);
    }
    println!(
        "16 帧棋盘近景范围 {near:?} 远景范围 {far:?} 纹理字节 {}",
        renderer.project_texture_bytes()
    );
    assert!(near.0 <= 20 && near.1 >= 235);
    assert!(far.0 >= 126 && far.1 <= 130);
    assert_eq!(renderer.project_texture_bytes(), 65540);
    // 同一纹理用于两套 UV 密度时仍只占一层。新增错误的层不能破坏先前映射。
    png_file(&root.0, 4, [0, 255, 0, 255], 8);
    assert!(renderer
        .reload_project_materials(&gpu)
        .unwrap_err()
        .contains("尺寸"));
    assert_eq!(centers(&draw(&gpu, &mut renderer, &world))[1], [255, 0, 0]);
    png_file(&root.0, 4, [0, 255, 0, 255], side);
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    assert_eq!(centers(&draw(&gpu, &mut renderer, &world))[1], [0, 255, 0]);
    let stats = renderer.material_update_stats();
    assert_eq!(
        (
            stats.decoded_layers,
            stats.copied_layers,
            stats.shared_arrays
        ),
        (1, 2, 2)
    );
    assert_eq!(stats.uploaded_bytes, 64 * 64 * 4);
    // 只改变密度时复用三组视图。再交换两层身份，验证复制的缩小级和层序。
    let material = |i: u32, id: u32, scale: f32| {
        fs::write(
            root.0.join(format!("{i}.mat")),
            format!("(maps:Some((albedo:Some(\"guid://{id:032x}\"),uv_scale:{scale:?})))"),
        )
        .unwrap()
    };
    material(0, 3, 16.);
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    let stats = renderer.material_update_stats();
    assert_eq!(
        (
            stats.decoded_layers,
            stats.uploaded_bytes,
            stats.shared_arrays
        ),
        (0, 0, 3)
    );
    material(0, 5, 1.);
    material(2, 3, 16.);
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    let stats = renderer.material_update_stats();
    assert_eq!((stats.decoded_layers, stats.copied_layers), (0, 3));
    let pixels = centers(&draw(&gpu, &mut renderer, &world));
    assert_eq!(pixels[0], [0, 255, 0]);
    assert!((126..=130).contains(&pixels[2][0]));
    assert_eq!(pixels[2], pixels[3]);
    assert_eq!(renderer.surface_installations(), 1);
}

#[test]
fn map_bindings_are_checked_before_gpu_use() {
    for fields in [
        "",
        "albedo:Some(\"../escape.png\")",
        "normal:Some(\"guid://00\")",
        "bad:None",
    ] {
        let text = format!("(maps:Some(({fields})))");
        assert!(xgc_asset::MaterialAsset::from_ron(&text).is_err());
    }
    for scale in [f32::NAN, 0., -1., f32::INFINITY, 4097.] {
        let text = format!(
            "(maps:Some((albedo:Some(\"guid://{:032x}\"),uv_scale:{scale:?})))",
            1
        );
        assert!(xgc_asset::MaterialAsset::from_ron(&text).is_err());
    }
}

fn centers(image: &[u8]) -> [[u8; 3]; 4] {
    std::array::from_fn(|i| {
        let at = (32 * 256 + 32 + 64 * i) * 4;
        image[at..at + 3].try_into().unwrap()
    })
}

fn finish_update(gpu: &GpuContext, renderer: &mut Renderer, id: u64) -> Result<bool, String> {
    let start = std::time::Instant::now();
    loop {
        if let Some((done, result)) = renderer.poll_material_update(gpu) {
            assert_eq!(done, id);
            return result;
        }
        assert!(start.elapsed().as_secs() < 30, "后台更新超时");
        std::thread::sleep(std::time::Duration::from_millis(1));
    }
}

#[test]
fn prewarming_already_read_assets_must_install_missing_gpu_state() {
    let (root, _) = fixture();
    let gpu = GpuContext::headless().unwrap();
    let mut cache = MeshCache::with_assets(paths(&root.0));
    assert!(cache.material("1.mat").unwrap().is_some());
    let mut renderer = Renderer::new(cache);
    let id = renderer.request_material_preload(&gpu, &["1.mat"]).unwrap();
    assert!(finish_update(&gpu, &mut renderer, id).unwrap());
    assert_eq!(renderer.surface_installations(), 1);
    assert!(!renderer
        .preload_project_materials(&gpu, &["1.mat"])
        .unwrap());
    renderer.set_surface_shader(&gpu, "override", RAIN).unwrap();
    assert!(renderer.clear_surface_shader());
    assert!(renderer
        .preload_project_materials(&gpu, &["1.mat"])
        .unwrap());
    assert_eq!(renderer.surface_installations(), 3);
}

#[test]
fn background_updates_publish_only_latest_complete_generation() {
    let (root, world) = fixture();
    let gpu = GpuContext::headless().unwrap();
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    renderer.set_sample_count(1);
    let id = renderer
        .request_material_preload(&gpu, &["0.mat", "1.mat", "2.mat", "3.mat"])
        .unwrap();
    assert!(finish_update(&gpu, &mut renderer, id).unwrap());
    let before = draw(&gpu, &mut renderer, &world);
    let rock = root.0.join("Shaders/Rock.wgsl");
    fs::write(&rock, ROCK.replace("s.strength", "missing")).unwrap();
    fs::write(root.0.join("3.mat"), binding(1, 0.75)).unwrap();
    let id = renderer.request_material_reload(&gpu).unwrap();
    assert!(finish_update(&gpu, &mut renderer, id)
        .unwrap_err()
        .contains("Rock.wgsl:2:"));
    assert_eq!(before, draw(&gpu, &mut renderer, &world));
    let mut id = renderer.request_material_reload(&gpu).unwrap();
    for i in 0..100 {
        fs::write(&rock, if i % 2 == 0 { "fn xgc_surface(" } else { RAIN }).unwrap();
        let next = renderer.request_material_reload(&gpu).unwrap();
        assert_ne!(next, id);
        id = next;
    }
    assert_eq!(before, draw(&gpu, &mut renderer, &world));
    assert!(finish_update(&gpu, &mut renderer, id).unwrap());
    assert_eq!(renderer.surface_installations(), 2);
    let after = draw(&gpu, &mut renderer, &world);
    assert_eq!(centers(&after)[2..], [[255, 0, 0], [191, 0, 0]]);
    fs::write(&rock, ROCK).unwrap();
    let id = renderer.request_material_reload(&gpu).unwrap();
    renderer.set_sample_count(4);
    assert!(finish_update(&gpu, &mut renderer, id)
        .unwrap_err()
        .contains("采样"));
    renderer.set_sample_count(1);
    assert_eq!(after, draw(&gpu, &mut renderer, &world));
    let second = GpuContext::headless().unwrap();
    let id = renderer.request_material_reload(&gpu).unwrap();
    assert!(finish_update(&second, &mut renderer, id)
        .unwrap_err()
        .contains("设备"));
    assert_eq!(after, draw(&gpu, &mut renderer, &world));
    // 新设备需新渲染器，无权接收旧设备已完成的候选。
    let mut replacement = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    let id = replacement
        .request_material_preload(&second, &["0.mat", "1.mat", "2.mat", "3.mat"])
        .unwrap();
    assert!(finish_update(&second, &mut replacement, id).unwrap());
    assert_eq!(
        centers(&draw(&second, &mut replacement, &world))[2],
        [0, 0, 255]
    );
    // 同步请求取消未发布的异步更新，即使同步操作没有引入新数据。
    renderer.request_material_reload(&gpu).unwrap();
    fs::write(&rock, RAIN).unwrap();
    assert!(!renderer.reload_project_materials(&gpu).unwrap());
    let id = renderer.request_material_reload(&gpu).unwrap();
    assert!(!finish_update(&gpu, &mut renderer, id).unwrap());
    assert_eq!(after, draw(&gpu, &mut renderer, &world));
}

#[test]
fn project_uv_keeps_adjacent_cells_distinct_at_signed_limits() {
    use xgc_world::WorldCell;

    let (root, mut world) = fixture();
    fs::write(
        root.0.join("Shaders/Rain.wgsl"),
        "fn xgc_surface(s: XgcSurface) -> XgcMaterial {
            return XgcMaterial(vec3<f32>(xgc_world_uv(s, 8), 1.), 0., 1.);
        }",
    )
    .unwrap();
    let gpu = GpuContext::headless().expect("需要硬件渲染设备");
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    let mut sample = |x, z| {
        world.rebase_coordinates(WorldCell { x, z });
        // 每个测点都放置同一组局部几何。避免将数十亿单元的传送距离加到顶点上。
        world.for_each_mut::<GlobalTransform>(|key, pose| {
            pose.position = [key.index() as f32 - 1.5, 0., -2.];
        });
        centers(&draw(&gpu, &mut renderer, &world))[1]
    };
    for (x, z) in [
        (i32::MIN, i32::MAX),
        (i32::MAX, i32::MIN),
        (i32::MAX - 1, i32::MIN + 3),
    ] {
        let far = sample(x, z);
        assert_eq!(far, sample(x % 8, z % 8));
        assert_ne!(far, sample((x % 8) + 1, z % 8));
        assert_ne!(far, sample(x % 8, (z % 8) - 1));
        let expected = |cell: i32, metres: f64| {
            (((f64::from(cell) + metres / 128.) / 8.).rem_euclid(1.) * 255.).round() as u8
        };
        assert!(far[0].abs_diff(expected(x, -0.5)) <= 1, "{far:?}");
        assert!(far[1].abs_diff(expected(z, -2.)) <= 1, "{far:?}");
        assert_eq!(far[2], 255);
    }
    assert_eq!(renderer.surface_installations(), 1);
}

#[test]
fn material_sources_share_a_single_draw() {
    let (root, world) = fixture();
    let gpu = GpuContext::headless().expect("需要硬件渲染设备");
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    let pixels = draw(&gpu, &mut renderer, &world);
    let colors = centers(&pixels);
    println!("实际中心像素 {colors:?}");
    assert_eq!(colors[0], [0, 255, 0]);
    assert_eq!(colors[1], [255, 0, 0]);
    assert_eq!(colors[2], [0, 0, 255]);
    assert_eq!(colors[3], [64, 0, 0]);
    assert_eq!(pixels, draw(&gpu, &mut renderer, &world));
    assert_eq!(renderer.surface_installations(), 1);
    assert!(!renderer.reload_project_materials(&gpu).unwrap());
    // 改强度只更新实例，不能重编或复用之前的静态数据。
    fs::write(root.0.join("3.mat"), binding(1, 0.5)).unwrap();
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    let half = draw(&gpu, &mut renderer, &world);
    let edited = centers(&half);
    assert_eq!(edited[..3], colors[..3]);
    // 0.5 映射到 8 位恰在两个码值中间。
    assert!(matches!(edited[3], [127 | 128, 0, 0]), "{edited:?}");
    assert_eq!(renderer.surface_installations(), 1);
    // 同次改坏一份源码、更新另一份材质时不能只提交一半。
    let rock = root.0.join("Shaders/Rock.wgsl");
    fs::write(&rock, ROCK.replace("s.strength", "missing")).unwrap();
    fs::write(root.0.join("3.mat"), binding(1, 0.75)).unwrap();
    let err = renderer.reload_project_materials(&gpu).unwrap_err();
    assert!(err.contains("Shaders/Rock.wgsl:2:"), "{err}");
    assert_eq!(draw(&gpu, &mut renderer, &world), half);
    assert_eq!(renderer.surface_installations(), 1);
    fs::write(
        &rock,
        ROCK.replace("0.,0.,s.strength", "0.,s.strength,s.strength"),
    )
    .unwrap();
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    let after = draw(&gpu, &mut renderer, &world);
    assert_eq!(
        centers(&after),
        [[0, 255, 0], [255, 0, 0], [0, 255, 255], [191, 0, 0]]
    );
    assert_eq!(renderer.surface_installations(), 2);
    renderer
        .set_surface_shader(
            &gpu,
            "override",
            include_str!("../src/surface_default.wgsl"),
        )
        .unwrap();
    assert_ne!(draw(&gpu, &mut renderer, &world), after);
    assert!(renderer.clear_surface_shader());
    assert_eq!(draw(&gpu, &mut renderer, &world), after);
    assert!(!renderer.clear_surface_shader());
    fs::remove_file(&rock).unwrap();
    assert!(renderer.reload_project_materials(&gpu).is_err());
    assert_eq!(draw(&gpu, &mut renderer, &world), after);
    // 不再有任何自定义材质时，须撤下项目管线。
    for i in 1..=3 {
        fs::write(root.0.join(format!("{i}.mat")), "()").unwrap();
    }
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    assert_eq!(
        centers(&draw(&gpu, &mut renderer, &world))[1..],
        [[255; 3]; 3]
    );
}

#[test]
fn failed_first_frame_can_be_fixed_on_disk() {
    let (root, world) = fixture();
    let gpu = GpuContext::headless().expect("需要 GPU");
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    let rain = root.0.join("Shaders/Rain.wgsl");
    fs::write(&rain, "fn invalid(").unwrap();
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "first",
            "rgba8unorm",
            256,
            64,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let view = SceneView::new(
        target.as_texture().unwrap(),
        (orthographic_rh(-2., 2., -0.5, 0.5, 0.1, 5.), [0.; 3]),
    );
    let err = renderer.render_view(&gpu, &world, view).unwrap_err();
    assert!(err.to_string().contains("Rain.wgsl"));
    assert_eq!(renderer.surface_installations(), 0);
    fs::write(&rain, RAIN).unwrap();
    assert_eq!(centers(&draw(&gpu, &mut renderer, &world))[1], [255, 0, 0]);
}

#[test]
fn shader_binding_rejects_bad_inputs_before_upload() {
    for strength in [f32::NAN, -0.01, 1.1, f32::INFINITY] {
        assert!(xgc_asset::MaterialAsset::from_ron(&binding(1, strength)).is_err());
    }
    for reference in ["../bad.wgsl", "Shaders/Wet.wgsl", "guid://1234"] {
        let text = format!("(shader:Some((source:\"{reference}\",strength:1.0)))");
        assert!(xgc_asset::MaterialAsset::from_ron(&text).is_err());
    }
    let (root, _) = fixture();
    let id = format!("guid://{:032x}", 1);
    for dir in ["Other", "Shaders/../Shaders", "Shade", "C:/Shaders", ""] {
        assert!(paths(&root.0)
            .with_shader_root(Some(dir))
            .read_surface(&id)
            .is_err());
    }
    fs::copy(
        root.0.join("Shaders/Rain.wgsl.meta"),
        root.0.join("Shaders/Duplicate.wgsl.meta"),
    )
    .unwrap();
    assert!(paths(&root.0)
        .read_surface(&id)
        .unwrap_err()
        .contains("重复"));
}
