//! 用实际 CLI 打包，移开源目录和烹制目录后，经运行时入口渲染同一个原生世界。
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use xgc_asset::game::{assemble, GameLaunch};
use xgc_host::{asset_paths, native::NativePluginTrust, CookedSession, ScriptedRunner};
use xgc_render::{GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_store::{save_project, DataScope, ProjectSession};
use xgc_world::{Camera, GlobalTransform, Material, MeshRenderer, Transform, World};

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
const WIDTH: u32 = 960;
const HEIGHT: u32 = 540;

fn render(gpu: &GpuContext, mut runner: ScriptedRunner, cache: MeshCache) -> Vec<u8> {
    runner.step().unwrap();
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "surfaces",
            "rgba8unorm-srgb",
            WIDTH,
            HEIGHT,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let mut renderer = Renderer::new(cache);
    renderer.set_clear_color([0.06, 0.095, 0.15, 1.0]);
    renderer.set_sample_count(1);
    let stats = renderer
        .render_game(gpu, texture, runner.world(), runner.game_text())
        .unwrap();
    assert_eq!(stats.draws, 4);
    assert_eq!(stats.draw_calls, 2);
    assert_eq!(renderer.surface_installations(), 1);
    let bytes = renderer.project_texture_bytes();
    println!("项目材质纹理 {bytes} 字节");
    assert!(bytes == 0 || bytes == 2097144);
    assert!(stats.directional_shadow_passes > 0);
    let pixels = gpu.read_texture_rgba8(texture, WIDTH, HEIGHT).unwrap();
    println!(
        "主绘制 {} 次，级联 {} 级，RGBA {}",
        stats.draw_calls,
        stats.directional_shadow_passes,
        xgc_asset::content_digest(&pixels)
    );
    pixels
}

fn package(gpu: &GpuContext, path: &Path) -> Vec<u8> {
    let (session, scene) = CookedSession::open(path, None, None).unwrap();
    assert_eq!(session.runtime().shaders.as_deref(), Some("Shaders"));
    let world = session.restore_world().unwrap();
    let (runner, cache, _) = session
        .runner(
            world,
            scene,
            NativePluginTrust::default(),
            false,
            DataScope::Automation,
        )
        .unwrap();
    render(gpu, runner, cache)
}

fn make_project(source: &Path, kit: &str) {
    let mut world = World::new();
    let mut env = xgc_world::SceneEnvironment::default();
    let sun = &mut env.lights[0];
    sun.direction = [0.65, -0.9, -0.55];
    sun.casts_shadow = true;
    sun.shadow_resolution = 1024;
    sun.intensity = 3.;
    env.ambient = [0.35; 3];
    world.set_environment(env);
    for (i, name) in ["", "Wet.mat", "Rock.mat"].into_iter().enumerate() {
        world.spawn((
            Transform {
                position: [(i as f32 - 1.) * 1.42, 0., 0.],
                scale: [1.25; 3],
                ..Default::default()
            },
            GlobalTransform::default(),
            MeshRenderer {
                model: "builtin://sphere".into(),
            },
            Material {
                base_color: [0.84, 0.86, 0.88, 1.],
                asset: name.into(),
                ..Default::default()
            },
        ));
    }
    world.spawn((
        Transform {
            position: [0., -0.7, 0.],
            scale: [12., 0.15, 8.],
            ..Default::default()
        },
        GlobalTransform::default(),
        MeshRenderer {
            model: "builtin://cube".into(),
        },
        Material {
            base_color: [0.24, 0.29, 0.34, 1.],
            ..Default::default()
        },
    ));
    world.spawn((
        Transform {
            position: [0., 0.55, 4.3],
            rotation: [-0.065, 0., 0., 0.997885],
            ..Default::default()
        },
        GlobalTransform::default(),
        Camera {
            active: true,
            fov_y_deg: 36.,
            near: 0.1,
            far: 50.,
        },
    ));
    let project = ProjectSession::create(source, "main", &world, &[]).unwrap();
    let mut manifest = project.manifest().clone();
    manifest.content.shaders = Some("Shaders".into());
    save_project(project.manifest_path(), &manifest).unwrap();
    fs::create_dir(source.join("Shaders")).unwrap();
    let root = Path::new("../xgc-render/examples").join(kit);
    for entry in fs::read_dir(&root).unwrap() {
        let path = entry.unwrap().path();
        if path.is_file() && path.extension().is_some_and(|e| e == "png" || e == "meta") {
            fs::copy(&path, source.join(path.file_name().unwrap())).unwrap();
        }
    }
    for stem in ["Wet", "Rock"] {
        for file in [
            format!("{stem}.mat"),
            format!("Shaders/{stem}.wgsl"),
            format!("Shaders/{stem}.wgsl.meta"),
        ] {
            fs::copy(root.join(&file), source.join(file)).unwrap();
        }
    }
    fs::write(source.join("Shaders/Unreferenced.wgsl"), "not a shader").unwrap();
}

#[test]
fn native_cooked_and_single_archive_use_identical_project_surfaces() {
    let original = compare("materials", "XGC_PROJECT_SHADER_CAPTURE", false);
    let mapped = compare("coast", "XGC_PROJECT_MAP_CAPTURE", false);
    let helpers = compare("coast", "XGC_PROJECT_HELPER_CAPTURE", true);
    assert!(mapped == helpers, "同名辅助函数改变了项目材质画面");
    let changed = original
        .chunks_exact(4)
        .zip(mapped.chunks_exact(4))
        .filter(|(a, b)| a != b)
        .count();
    println!("{changed} 个像素因贴图与作者表面变化");
    assert!(changed > 65000);
}

fn compare(kit: &str, capture: &str, helpers: bool) -> Vec<u8> {
    let path = std::env::temp_dir().join(format!("xgc-lit-materials-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let tmp = Temp(path);
    let source = tmp.0.join("SurfaceStudy");
    let out = tmp.0.join("cooked");
    make_project(&source, kit);
    if helpers {
        for stem in ["Wet", "Rock"] {
            let path = source.join(format!("Shaders/{stem}.wgsl"));
            let text = fs::read_to_string(&path).unwrap();
            let mut local = text.replace("fn xgc_surface(", "fn shade(");
            assert_ne!(local, text);
            local.push_str("\nfn xgc_surface(s: XgcSurface) -> XgcMaterial { return shade(s); }\n");
            fs::write(path, local).unwrap();
        }
    }
    let gpu = GpuContext::headless().expect("需要 GPU");
    let project = ProjectSession::open(&source).unwrap();
    let mut world = World::new();
    project
        .restore_scene(project.entry_scene(), &mut world)
        .unwrap();
    let native = asset_paths(Some(&source), &project.manifest().search_paths)
        .with_shader_root(project.manifest().content.shaders.as_deref());
    let (runner, cache) = ScriptedRunner::with_assets(world, native);
    let expected = render(&gpu, runner, cache);
    let pack = || {
        Command::new(env!("CARGO_BIN_EXE_xgc"))
            .arg("pack")
            .args([&source, &out])
            .output()
            .unwrap()
    };
    let result = pack();
    assert!(
        result.status.success(),
        "{}",
        String::from_utf8_lossy(&result.stderr)
    );
    let manifest = out.join("cook.json");
    let saved = fs::read(&manifest).unwrap();
    assert!(!out.join("Shaders/Unreferenced.wgsl").exists());
    if kit == "coast" {
        for stem in ["Copper", "Stone"] {
            for role in ["Base", "Normal", "MR"] {
                let name = format!("{stem}{role}.png");
                assert_eq!(
                    fs::read(source.join(&name)).unwrap(),
                    fs::read(out.join(&name)).unwrap()
                );
                assert!(out.join(format!("{name}.meta")).is_file());
            }
        }
        let path = source.join("StoneMR.png");
        let original = fs::read(&path).unwrap();
        fs::write(&path, b"invalid").unwrap();
        let failed = pack();
        assert!(
            !failed.status.success()
                && String::from_utf8_lossy(&failed.stderr).contains("StoneMR.png")
        );
        fs::remove_file(&path).unwrap();
        assert!(!pack().status.success());
        assert_eq!(saved, fs::read(&manifest).unwrap());
        assert_eq!(original, fs::read(out.join("StoneMR.png")).unwrap());
        fs::write(path, &original).unwrap();
    }
    let rock = "Shaders/Rock.wgsl";
    let old = fs::read(source.join(rock)).unwrap();
    fs::write(
        source.join(rock),
        "fn xgc_surface(s:XgcSurface)->XgcMaterial {\n return invalid;\n}",
    )
    .unwrap();
    let result = pack();
    let error = String::from_utf8_lossy(&result.stderr);
    assert!(
        !result.status.success() && error.contains("Rock.wgsl:2:"),
        "{error}"
    );
    assert_eq!(saved, fs::read(&manifest).unwrap());
    assert_eq!(old, fs::read(out.join(rock)).unwrap());
    fs::remove_file(source.join(rock)).unwrap();
    assert!(!pack().status.success());
    assert_eq!(saved, fs::read(&manifest).unwrap());
    fs::write(source.join(rock), &old).unwrap();
    fs::remove_file(source.join("Shaders/Unreferenced.wgsl")).unwrap();
    #[cfg(windows)]
    if let Some(dir) = std::env::var_os(capture) {
        let dir = PathBuf::from(dir);
        fs::create_dir(&dir).unwrap();
        let file = fs::File::create_new(dir.join("surfaces.png")).unwrap();
        let mut png = png::Encoder::new(file, WIDTH, HEIGHT);
        png.set_color(png::ColorType::Rgba);
        png.set_depth(png::BitDepth::Eight);
        png.write_header()
            .unwrap()
            .write_image_data(&expected)
            .unwrap();
        fs::rename(&source, dir.join("SurfaceStudy")).unwrap();
    }
    if source.exists() {
        fs::rename(&source, tmp.0.join("offline")).unwrap();
    }
    assert!(expected == package(&gpu, &out));
    let mut app = GameLaunch {
        name: "Study".into(),
        version: "1.0.0".into(),
        diagnostics: false,
        icon: false,
        package: String::new(),
        index: String::new(),
        publisher: None,
        grants: Vec::new(),
    };
    assemble(&out, &tmp.0, &mut app, String::new(), None, |exe, _| {
        fs::write(exe, b"test template").map_err(|e| e.to_string())
    })
    .unwrap();
    fs::rename(&out, tmp.0.join("unmounted")).unwrap();
    let archive = tmp.0.join("Study.xgpak");
    assert!(expected == package(&gpu, &archive));
    let mut bytes = fs::read(&archive).unwrap();
    let damaged = if kit == "coast" {
        fs::read(tmp.0.join("unmounted/StoneBase.png")).unwrap()
    } else {
        old
    };
    let pos = bytes
        .windows(damaged.len())
        .position(|b| b == damaged)
        .unwrap();
    bytes[pos] ^= 1;
    fs::write(&archive, bytes).unwrap();
    assert!(CookedSession::open(&archive, None, None).is_err());
    expected
}
