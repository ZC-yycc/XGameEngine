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
    view.shading = SceneShading::BaseColor;
    let stats = renderer.render_view(gpu, world, view).unwrap();
    assert_eq!((stats.draws, stats.draw_calls), (4, 1));
    gpu.read_texture_rgba8(texture, 256, 64).unwrap()
}

fn centers(image: &[u8]) -> [[u8; 3]; 4] {
    std::array::from_fn(|i| {
        let at = (32 * 256 + 32 + 64 * i) * 4;
        image[at..at + 3].try_into().unwrap()
    })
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
