//! 用同一条山路驱动真实工程。生成物可以直接交给播放器，不依赖测试专用运行时。
use super::*;
use route::fixture::{route, COUNT, SIDE};
#[path = "stone.rs"]
mod stone;

fn block(root: &Path, x: i32, z: i32) -> CellFile {
    let mut w = World::new();
    let first = 1 + (z * SIDE + x) as u64 * COUNT;
    w.reserve_entity_ids(first);
    let floor = Transform {
        position: [64., -0.5, 64.],
        scale: [128., 1., 128.],
        ..Default::default()
    };
    let key = w.spawn((
        floor,
        GlobalTransform::from_local(&floor),
        MeshRenderer {
            model: "builtin://cube".into(),
        },
        PhysicsBody {
            kind: "static".into(),
            shape: "cuboid".into(),
            half_extents: [0.5; 3],
            ..Default::default()
        },
    ));
    let plan = w.plan(vec![xgc_world::Command::AddComponent {
        entity: w.entity(key).unwrap(),
        component: xgc_world::ComponentData::from_component(&Material {
            asset: "Road.mat".into(),
            ..Default::default()
        }),
    }]);
    w.apply(&plan).unwrap();
    let copper = if x >= 4 { "Wet.mat" } else { "Rock.mat" };
    let mut place = |name: &str, mat: &str, px: f32, pz: f32, scale: f32, tint: [f32; 4]| {
        let pose = Transform {
            position: [px + 0.1, 0., pz + 0.1],
            scale: [scale; 3],
            ..Default::default()
        };
        w.spawn((
            pose,
            GlobalTransform::from_local(&pose),
            MeshRenderer {
                model: format!("Resources/{name}.glb"),
            },
            Material {
                asset: mat.into(),
                base_color: tint,
                ..Default::default()
            },
        ));
    };
    for i in 0..21 {
        let px = [10., 29., 46., 82., 99., 118.][i % 6];
        let pz = [10., 32., 96., 118.][i / 6];
        let seed = first + (i as u64) * 13;
        let scale = 0.75 + (seed % 19) as f32 * 0.032;
        let stone = [0.8 + (seed % 7) as f32 * 0.055, 0.86, 0.72, 1.];
        place("Tower", "Rock.mat", px, pz, scale, stone);
        place("Gallery", "Rock.mat", px, pz, scale, stone);
        place(
            if x >= 4 { "Spire" } else { "Dome" },
            copper,
            px,
            pz,
            scale,
            [1.; 4],
        );
    }
    for i in 0..16 {
        for px in [56., 72.] {
            let pz = 4. + 8. * i as f32;
            place("Post", "Rock.mat", px, pz, 1., [1.; 4]);
            place("Cap", copper, px, pz, 1., [1.; 4]);
        }
    }
    let path = format!("Cells/{x}-{z}.json");
    let data = w.world_data();
    assert_eq!(data.entities.len(), COUNT as usize);
    let bytes = xgc_store::save_world_with_bytes(&root.join(&path), &data).unwrap();
    CellFile {
        cell: WorldCell { x, z },
        first: EntityId::from_raw(first),
        count: COUNT as usize,
        path,
        bytes: bytes.len() as u64,
        digest: xgc_asset::content_digest(&bytes),
    }
}

#[test]
#[ignore = "按指定路径创建跨区 GPU 验收工程"]
fn create() {
    let root = PathBuf::from(std::env::var_os("XGC_TOWN").unwrap());
    assert!(!root.exists());
    let mut w = World::new();
    let mut env = xgc_world::SceneEnvironment::default();
    let sun = &mut env.lights[0];
    sun.direction = [0.52, -0.7, -0.67];
    sun.casts_shadow = true;
    sun.shadow_resolution = 1024;
    sun.intensity = 3.35;
    sun.color = [1., 0.87, 0.71];
    env.ambient = [0.14, 0.17, 0.22];
    w.set_environment(env);
    let pose = Transform {
        position: [192., 6., 192.],
        rotation: [-0.063, 0., 0., 0.99801356],
        ..Default::default()
    };
    let key = w.spawn((
        pose,
        Camera {
            active: true,
            fov_y_deg: 58.,
            near: 0.1,
            far: 175.,
        },
        Script {
            paths: vec!["Scripts/tour.lua".into()],
        },
        StreamingSource {
            catalog: INDEX.into(),
        },
    ));
    attach_global(&mut w, key, &pose);
    let p = ProjectSession::create(&root, "main", &w, &[]).unwrap();
    let mut m = p.manifest().clone();
    m.content.shaders = Some("Shaders".into());
    m.next_entity_id = 1 + COUNT * (SIDE as u64).pow(2);
    m.render.sky.enabled = true;
    m.render.fxaa.enabled = true;
    m.quality.msaa = Some(1);
    m.quality.shadow_resolution = Some(1024);
    save_project(p.manifest_path(), &m).unwrap();
    for dir in ["Resources", "Shaders", "Cells", "Scripts"] {
        fs::create_dir_all(root.join(dir)).unwrap();
    }
    let kit = Path::new(env!("CARGO_MANIFEST_DIR")).join("../xgc-render/examples/coast");
    for (base, dest) in [("", "Resources"), ("Shaders", "Shaders")] {
        for entry in fs::read_dir(kit.join(base)).unwrap() {
            let path = entry.unwrap().path();
            if path.is_file() {
                let target = if path.extension().unwrap() == "mat" {
                    ""
                } else {
                    dest
                };
                fs::copy(&path, root.join(target).join(path.file_name().unwrap())).unwrap();
            }
        }
    }
    let rock = fs::read_to_string(kit.join("Rock.mat")).unwrap();
    assert!(rock.contains("uv_scale: 2.0"));
    fs::write(
        root.join("Road.mat"),
        rock.replace("uv_scale: 2.0", "uv_scale: 32.0"),
    )
    .unwrap();
    stone::build(&root.join("Resources"));
    let mut lua = String::from("local n=1\nlocal tour={\n");
    let mut last = [1, 1];
    for [x, z] in route().into_iter().step_by(8) {
        lua.push_str(&format!(
            "{{{}, {}}},\n",
            x - last[0] * 128,
            z - last[1] * 128
        ));
        last = [x / 128, z / 128];
    }
    lua.push_str("}\nfunction update(ctx)\n local p=tour[n]\n if p then set_pos(ctx,p[1],6,p[2]) n=n+1 end\nend\n");
    fs::write(root.join("Scripts/tour.lua"), lua).unwrap();
    let mut files = vec![];
    for z in 0..SIDE {
        for x in 0..SIDE {
            files.push(block(&root, x, z));
        }
    }
    let catalog = CellCatalog {
        materials: vec!["Road.mat".into(), "Rock.mat".into(), "Wet.mat".into()],
        radius: 1,
        limits: CellLimits {
            workers: 4,
            slots: 12,
            entities: 12 * COUNT as usize,
            source_bytes: 2 << 20,
        },
        files,
    };
    fs::write(root.join(INDEX), serde_json::to_vec(&catalog).unwrap()).unwrap();
}
