//! 海岸材质帧间更新。仅操作由调用方复制到临时目录的独立样例。
use std::{fs, path::Path, time::Instant};
use xgc_asset::{content_digest, AssetPaths, SearchPaths};
use xgc_render::{
    orthographic_rh, GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage, SceneShading,
    SceneView, TextureData,
};
use xgc_world::{GlobalTransform, Material, MeshRenderer, World};

const MAT: [&str; 2] = ["Wet.mat", "Rock.mat"];

fn prepare(root: &Path, side: usize) {
    assert!(matches!(side, 256 | 1024));
    let source = Path::new(env!("CARGO_MANIFEST_DIR")).join("examples/coast");
    fs::create_dir(root).unwrap();
    fs::create_dir(root.join("Shaders")).unwrap();
    for dir in ["", "Shaders"] {
        for file in fs::read_dir(source.join(dir)).unwrap().flatten() {
            if !file.path().is_file() {
                continue;
            }
            let path = root.join(dir).join(file.file_name());
            if side == 256 || path.extension().unwrap() != "png" {
                fs::copy(file.path(), path).unwrap();
                continue;
            }
            // 大图压力样本按行平铺，耗时不计入测量。
            let image = TextureData::from_png(&fs::read(file.path()).unwrap()).unwrap();
            assert_eq!((image.width, image.height), (256, 256));
            let bytes: Vec<_> = image
                .rgba
                .chunks_exact(1024)
                .cycle()
                .take(side)
                .flat_map(|row| row.repeat(side / 256))
                .collect();
            let mut encoder =
                png::Encoder::new(fs::File::create(path).unwrap(), side as u32, side as u32);
            encoder.set_color(png::ColorType::Rgba);
            encoder.set_depth(png::BitDepth::Eight);
            encoder
                .write_header()
                .unwrap()
                .write_image_data(&bytes)
                .unwrap();
        }
    }
}

fn scene(root: &Path) -> (World, Renderer) {
    let mut world = World::new();
    for (i, name) in MAT.into_iter().enumerate() {
        world.spawn((
            GlobalTransform {
                position: [i as f32 - 0.5, 0., -2.],
                scale: [0.98; 3],
                ..Default::default()
            },
            MeshRenderer {
                model: "builtin://quad".into(),
            },
            Material {
                asset: name.into(),
                ..Default::default()
            },
        ));
    }
    let paths = AssetPaths::new(
        root,
        SearchPaths::default(),
        Some(xgc_asset::scan(root).unwrap()),
    )
    .with_shader_root(Some("Shaders"));
    (world, Renderer::new(MeshCache::with_assets(paths)))
}

fn draw(gpu: &GpuContext, renderer: &mut Renderer, world: &World) -> Vec<u8> {
    let target = gpu
        .create_resource(&ResourceDesc::texture2d(
            "update",
            "rgba8unorm",
            256,
            128,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let mut view = SceneView::new(
        texture,
        (orthographic_rh(-1., 1., -0.5, 0.5, 0.1, 5.), [0.; 3]),
    );
    view.shading = SceneShading::BaseColor;
    let stats = renderer.render_view(gpu, world, view).unwrap();
    assert_eq!((stats.draws, stats.draw_calls), (2, 1));
    gpu.read_texture_rgba8(texture, 256, 128).unwrap()
}

fn main() {
    let args: Vec<_> = std::env::args().collect();
    let root = Path::new(&args[2]);
    let size: usize = args[3].parse().unwrap();
    if args[1] == "prepare" {
        return prepare(root, size);
    }
    let background = args[1] == "async" || args[1] == "stress";
    let stress = matches!(args[1].as_str(), "stress" | "reference");
    assert!(background || stress || args[1] == "sync");
    let work = Path::new(&args[4]);
    fs::create_dir(work).unwrap();
    fs::create_dir(work.join("Shaders")).unwrap();
    for dir in ["", "Shaders"] {
        for file in fs::read_dir(root.join(dir)).unwrap().flatten() {
            if file.path().is_file() {
                fs::copy(file.path(), work.join(dir).join(file.file_name())).unwrap();
            }
        }
    }
    let gpu = GpuContext::headless().unwrap();
    let (world, mut renderer) = scene(work);
    let mut previous: Option<Vec<u8>> = None;
    let mut base = Vec::new();
    let mut run = |op: &str, step: usize| {
        let start = Instant::now();
        let mut waiting_frames = 0;
        let mut waiting_max_us = 0;
        let (result, host) = if background {
            if stress && op == "shader" {
                renderer.request_material_reload(&gpu).unwrap();
            }
            let id = if op == "preload" {
                renderer.request_material_preload(&gpu, &MAT)
            } else {
                renderer.request_material_reload(&gpu)
            }
            .unwrap();
            let mut cpu = start.elapsed().as_micros();
            loop {
                assert!(start.elapsed().as_secs() < 15, "材质发布超时");
                let poll = Instant::now();
                let status = renderer.poll_material_update(&gpu);
                cpu += poll.elapsed().as_micros();
                if let Some((done, result)) = status {
                    assert_eq!(id, done);
                    break (result, cpu);
                }
                if let Some(old) = previous.as_ref() {
                    let frame = Instant::now();
                    let current = draw(&gpu, &mut renderer, &world);
                    waiting_max_us = waiting_max_us.max(frame.elapsed().as_micros());
                    assert!(old == &current, "后台准备期间旧帧改变");
                    waiting_frames += 1;
                } else {
                    std::thread::sleep(std::time::Duration::from_millis(1));
                }
            }
        } else {
            let result = if op == "preload" {
                renderer.preload_project_materials(&gpu, &MAT)
            } else {
                renderer.reload_project_materials(&gpu)
            };
            (result, start.elapsed().as_micros())
        };
        gpu.queue().submit([]);
        gpu.device().poll(wgpu::Maintain::Wait);
        let ready = start.elapsed().as_micros();
        let stats = renderer.material_update_stats();
        let pixels = draw(&gpu, &mut renderer, &world);
        let visible = start.elapsed().as_micros();
        if op.starts_with("bad") {
            assert!(result.is_err());
        } else {
            assert_eq!(result.unwrap(), op != "same");
        }
        if let Some(old) = previous.as_ref() {
            let mut right = false;
            for (a, b) in old.chunks_exact(1024).zip(pixels.chunks_exact(1024)) {
                assert_eq!(&a[..512], &b[..512]);
                right |= a[512..] != b[512..];
            }
            assert_eq!(right, matches!(op, "map" | "uv" | "shader"), "{op}");
            if !stress && step % 2 == 1 {
                assert!(pixels == base);
            }
        } else {
            base = pixels.clone();
        }
        println!(
            "{}",
            serde_json::json!({"waiting_frames":waiting_frames,"waiting_max_us":waiting_max_us,"op":op,"step":step,"side":size,"host_us":host,"ready_us":ready,"visible_us":visible,"stats":stats,"hash":content_digest(&pixels),"installs":renderer.surface_installations(),"resident":renderer.project_texture_bytes(),"gpu":gpu.adapter_info().name,"backend":format!("{:?}",gpu.adapter_info().backend)})
        );
        previous = Some(pixels);
    };
    run("preload", 0);
    run("same", 0);
    let repeats: usize = args[5].parse().unwrap();
    if stress {
        let file = "Shaders/Rock.wgsl";
        let source = fs::read_to_string(root.join(file)).unwrap();
        for i in 0..repeats {
            let factor = 0.1 + 0.008 * i as f32;
            let text = source.replace("(tint,", &format!("({factor:.3} * tint,"));
            fs::write(work.join(file), text).unwrap();
            run("shader", i);
            fs::write(work.join(file), "fn xgc_surface(").unwrap();
            run("bad_shader", i);
        }
        return;
    }
    assert!(repeats > 0 && repeats.is_multiple_of(2));
    for (op, file, from, to) in [
        ("uv", "Rock.mat", "uv_scale: 2.0", "uv_scale: 1.0"),
        ("map", "StoneBase.png", "", ""),
        ("shader", "Shaders/Rock.wgsl", "(tint,", "(0.5 * tint,"),
    ] {
        let original = fs::read(root.join(file)).unwrap();
        let changed = if op == "map" {
            fs::read(root.join("CopperBase.png")).unwrap()
        } else {
            String::from_utf8(original.clone())
                .unwrap()
                .replace(from, to)
                .into_bytes()
        };
        for i in 0..repeats {
            fs::write(
                work.join(file),
                if i % 2 == 0 { &changed } else { &original },
            )
            .unwrap();
            run(op, i);
        }
        if op != "uv" {
            fs::write(work.join(file), b"broken").unwrap();
            run(&format!("bad_{op}"), 0);
            fs::write(work.join(file), original).unwrap();
        }
    }
}
