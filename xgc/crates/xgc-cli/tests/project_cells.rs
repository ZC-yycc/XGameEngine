//! 仅由场景声明流送。启动、跨区、存档与读档不在测试中手动调用分区接口。
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
};
use xgc_asset::game::{assemble, GameLaunch};
use xgc_base::EntityId;
use xgc_host::{
    asset_paths,
    cells::{CellCatalog, CellFile, CellLimits},
    native::NativePluginTrust,
    CookedSession, ScriptedRunner,
};
use xgc_store::{save_project, DataScope, ProjectSession, UserData};
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, PhysicsBody, RaycastQuery, Script,
    StreamingSource, Transform, World, WorldCell,
};

#[path = "project_cells/route.rs"]
mod route;
#[path = "project_cells/town.rs"]
mod town;

struct Temp(PathBuf);
impl Drop for Temp {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
const INDEX: &str = "Cells/Ridge.xgcells";
const ROUTE: &str = r#"
local n=0
function update(ctx)
    n=n+1
    if n==1 and has_save(ctx,"ride") then
        assert(load_game(ctx,"ride")==nil)
        n=7
    elseif n==2 or n==4 then
        set_pos(ctx,110,0.55,8)
    elseif n==3 or n==5 or n==6 then
        set_pos(ctx,136,0.55,8)
        if n==5 then
            assert(save_set(ctx,"leg",2))
            assert(save_game(ctx,"ride")==nil)
        end
    elseif n==7 then
        assert(load_game(ctx,"ride")==nil)
    elseif n==8 then
        assert(save_get(ctx,"leg")==2)
        set_pos(ctx,-248,0.55,8)
    end
end
"#;
fn attach_global(world: &mut World, key: xgc_base::EntityKey, pose: &Transform) {
    let plan = world.plan(vec![xgc_world::Command::AddComponent {
        entity: world.entity(key).unwrap(),
        component: xgc_world::ComponentData::from_component(&GlobalTransform::from_local(pose)),
    }]);
    world.apply(&plan).unwrap();
}
fn cell(root: &Path, x: i32) -> CellFile {
    let mut world = World::new();
    let first = 10 + x as u64 * 10;
    world.reserve_entity_ids(first);
    let pose = Transform {
        position: [8., -0.76, 3.7],
        scale: [14., 0.18, 9.],
        ..Default::default()
    };
    let key = world.spawn((
        pose,
        MeshRenderer {
            model: "builtin://cube".into(),
        },
        Material {
            base_color: [0.24, 0.29, 0.34, 1.],
            ..Default::default()
        },
        PhysicsBody {
            kind: "static".into(),
            shape: "cuboid".into(),
            half_extents: [0.5; 3],
            ..Default::default()
        },
    ));
    attach_global(&mut world, key, &pose);
    for i in 0..3 {
        let pose = Transform {
            position: [6.6 + i as f32 * 1.4, 0., 3.7],
            scale: [1.25; 3],
            ..Default::default()
        };
        world.spawn((
            pose,
            GlobalTransform::from_local(&pose),
            MeshRenderer {
                model: if i == x {
                    "builtin://cube"
                } else {
                    "builtin://sphere"
                }
                .into(),
            },
            Material {
                asset: match x {
                    2 => "Wet.mat",
                    1 => "Rock.mat",
                    _ => "",
                }
                .into(),
                base_color: [0.85, 0.6 + 0.09 * x as f32, 0.88, 1.],
                ..Default::default()
            },
        ));
    }
    let path = format!("Cells/{x}.json");
    let bytes = xgc_store::save_world_with_bytes(&root.join(&path), &world.world_data()).unwrap();
    CellFile {
        cell: WorldCell { x, z: 0 },
        first: EntityId::from_raw(first),
        count: 4,
        path,
        bytes: bytes.len() as u64,
        digest: xgc_asset::content_digest(&bytes),
    }
}
fn make_project(root: &Path) {
    let mut world = World::new();
    let mut env = xgc_world::SceneEnvironment::default();
    let sun = &mut env.lights[0];
    sun.direction = [0.65, -0.9, -0.55];
    sun.casts_shadow = true;
    sun.shadow_resolution = 1024;
    sun.intensity = 3.;
    env.ambient = [0.35; 3];
    world.set_environment(env);
    let pose = Transform {
        position: [8., 0.55, 8.],
        // 使用单位四元数，排除读档归一化在边缘像素上引入的差异。
        rotation: [-0.06500002, 0., 0., 0.9978853],
        ..Default::default()
    };
    let key = world.spawn((
        pose,
        Camera {
            active: true,
            fov_y_deg: 36.,
            near: 0.1,
            far: 50.,
        },
        Script {
            paths: vec!["Scripts/drive.lua".into()],
        },
        StreamingSource {
            catalog: INDEX.into(),
        },
    ));
    attach_global(&mut world, key, &pose);
    let project = ProjectSession::create(root, "main", &world, &[]).unwrap();
    let mut manifest = project.manifest().clone();
    manifest.next_entity_id = 1000;
    manifest.content.shaders = Some("Shaders".into());
    save_project(project.manifest_path(), &manifest).unwrap();
    for path in ["Scripts", "Shaders", "Cells"] {
        fs::create_dir_all(root.join(path)).unwrap();
    }
    fs::write(root.join("Scripts/drive.lua"), ROUTE).unwrap();
    let kit = Path::new(env!("CARGO_MANIFEST_DIR")).join("../xgc-render/examples/materials");
    for stem in ["Wet", "Rock"] {
        for file in [
            format!("{stem}.mat"),
            format!("Shaders/{stem}.wgsl"),
            format!("Shaders/{stem}.wgsl.meta"),
        ] {
            fs::copy(kit.join(&file), root.join(file)).unwrap();
        }
    }
    let catalog = CellCatalog {
        materials: vec!["Rock.mat".into(), "Wet.mat".into()],
        radius: 1,
        limits: CellLimits {
            workers: 2,
            slots: 8,
            entities: 64,
            source_bytes: 1 << 20,
        },
        files: (0..4).map(|x| cell(root, x)).collect(),
    };
    fs::write(
        root.join(INDEX),
        serde_json::to_vec_pretty(&catalog).unwrap(),
    )
    .unwrap();
}
fn native(source: &Path) -> ScriptedRunner {
    let project = ProjectSession::open(source).unwrap();
    let mut world = World::new();
    project
        .restore_scene(project.entry_scene(), &mut world)
        .unwrap();
    let manifest = project.manifest();
    let paths = asset_paths(Some(source), &manifest.search_paths)
        .with_shader_root(manifest.content.shaders.as_deref());
    let mut runner = ScriptedRunner::with_assets(world, paths).0;
    runner.set_scene_source(
        manifest.scene_catalog.clone(),
        project.entry_scene().into(),
        manifest.next_entity_id,
        |_| Err("意外切关".into()),
    );
    runner
}
fn mounted(source: &Path) -> ScriptedRunner {
    let (session, scene) = CookedSession::open(source, None, None).unwrap();
    let world = session.restore_world().unwrap();
    session
        .runner(
            world,
            scene,
            NativePluginTrust::default(),
            false,
            DataScope::Automation,
        )
        .unwrap()
        .0
}
fn check(r: &mut ScriptedRunner, expected: i32) {
    let errors: Vec<_> = r.drain_save_errors().collect();
    assert!(errors.is_empty(), "{errors:?}");
    assert_eq!(r.world().origin(), WorldCell { x: expected, z: 0 });
    let camera = r.world().key(EntityId::from_raw(0)).unwrap();
    assert_eq!(
        r.world().get::<Transform>(camera).unwrap().position,
        r.world().get::<GlobalTransform>(camera).unwrap().position,
        "步末渲染须使用刚恢复的相机世界坐标"
    );
    let cells: Vec<_> = r.cell_stream().unwrap().resident().map(|c| c.x).collect();
    assert_eq!(
        cells,
        ((expected - 1).max(0)..=(expected + 1).min(3)).collect::<Vec<_>>()
    );
    for x in 0..4 {
        let id = EntityId::from_raw(10 + x as u64 * 10);
        assert_eq!(r.world().key(id).is_some(), cells.contains(&x));
    }
    // 左球的 6.6 米在邻区经历 128 米加减后不能直接用 f32 抵消。
    let model = r
        .world()
        .key(EntityId::from_raw(11 + expected as u64 * 10))
        .unwrap();
    assert_eq!(r.world().get::<Transform>(model).unwrap().position[0], 6.6);
    assert_eq!(
        r.world().get::<GlobalTransform>(model).unwrap().position[0],
        6.6
    );
    let hit = r
        .world()
        .raycast(&RaycastQuery {
            origin: [8., 5., 4.],
            direction: [0., -1., 0.],
            max_distance: 8.,
            layer_mask: None,
            exclude_entity: None,
        })
        .unwrap();
    assert_eq!(hit.entity.unwrap().raw(), 10 + expected as u64 * 10);
}
fn begin(profile: &Path, mut r: ScriptedRunner) -> ScriptedRunner {
    r.set_user_data(UserData::at(
        profile,
        DataScope::Automation,
        &"ab1234567890abcdeffedcba09876543".parse().unwrap(),
    ));
    r.prepare_streaming().unwrap();
    check(&mut r, 0);
    r
}
fn drive(profile: &Path, open: impl Fn() -> ScriptedRunner) {
    let mut r = begin(profile, open());
    for (step, x) in [0, 0, 1, 1, 2, 3, 2, 0].into_iter().enumerate() {
        r.step().unwrap();
        check(&mut r, x);
        if step == 1 {
            assert_eq!(
                r.cell_stream().unwrap().stats().jobs,
                3,
                "越界前应发出预取请求"
            );
        }
    }
    drop(r);
    let mut r = begin(profile, open());
    r.step().unwrap();
    check(&mut r, 2);
    r.step().unwrap();
    check(&mut r, 0);
}
#[test]
fn project_and_relocated_packages_follow_the_same_anchor() {
    let path = std::env::temp_dir().join(format!("xgc-ride-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let tmp = Temp(path);
    let source = tmp.0.join("Ridge");
    let out = tmp.0.join("cooked");
    make_project(&source);
    if let Some(root) = std::env::var_os("XGC_CELL_PROJECT") {
        assert!(!Path::new(&root).exists());
        make_project(Path::new(&root));
    }
    // 只改本次临时工程。跨分区的两份材质各自拥有同名辅助函数。
    for (name, expression) in [("Wet", "k * k"), ("Rock", "sqrt(k)")] {
        let path = source.join(format!("Shaders/{name}.wgsl"));
        let text = fs::read_to_string(&path).unwrap();
        assert!(text.contains("s.strength"));
        let body = text.replace("s.strength", "amount(s.strength)");
        fs::write(
            path,
            format!("fn amount(k: f32) -> f32 {{ return {expression}; }}\n{body}"),
        )
        .unwrap();
    }
    drive(&tmp.0.join("native"), || native(&source));
    let build = |ok: bool| {
        for verb in ["check", "pack"] {
            let mut cmd = Command::new(env!("CARGO_BIN_EXE_xgc"));
            cmd.arg(verb).arg(&source);
            if verb == "pack" {
                cmd.arg(&out);
            }
            let output = cmd.output().unwrap();
            assert_eq!(
                output.status.success(),
                ok,
                "{verb} {} {}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
        }
    };
    build(true);
    let published = fs::read(out.join("cook.json")).unwrap();
    for file in [
        INDEX,
        "Cells/2.json",
        "Wet.mat",
        "Shaders/Wet.wgsl",
        "Shaders/Rock.wgsl",
    ] {
        assert_eq!(
            fs::read(out.join(file)).unwrap(),
            fs::read(source.join(file)).unwrap()
        );
    }
    let item = source.join("Cells/3.json");
    let original = fs::read(&item).unwrap();
    let mut damaged = original.clone();
    damaged[0] ^= 1;
    fs::write(&item, damaged).unwrap();
    build(false);
    assert_eq!(fs::read(out.join("cook.json")).unwrap(), published);
    fs::write(&item, original).unwrap();
    let index = source.join(INDEX);
    let old = fs::read(&index).unwrap();
    for names in [
        vec!["Wet.mat"],
        vec!["Rock.mat", "Wet.mat", "extra.mat"],
        vec!["Wet.mat", "Rock.mat"],
        vec!["Rock.mat", "Rock.mat", "Wet.mat"],
        vec![""],
    ] {
        let mut catalog: CellCatalog = serde_json::from_slice(&old).unwrap();
        catalog.materials = names.into_iter().map(str::to_owned).collect();
        fs::write(&index, serde_json::to_vec(&catalog).unwrap()).unwrap();
        build(false);
    }
    for field in ["first", "path", "cell"] {
        let mut catalog: serde_json::Value = serde_json::from_slice(&old).unwrap();
        catalog["files"][2][field] = catalog["files"][1][field].clone();
        fs::write(&index, serde_json::to_vec(&catalog).unwrap()).unwrap();
        build(false);
        assert!(native(&source).prepare_streaming().is_err());
    }
    fs::write(index, old).unwrap();
    assert_eq!(fs::read(out.join("cook.json")).unwrap(), published);
    fs::rename(&source, tmp.0.join("unavailable")).unwrap();
    drive(&tmp.0.join("dir"), || mounted(&out));
    // 首次验包后再改磁盘内容。预取与读档都必须拒绝，不得部分发布。
    let item = out.join("Cells/2.json");
    let bytes = fs::read(&item).unwrap();
    let mut load = begin(&tmp.0.join("dir"), mounted(&out));
    let mut ride = begin(&tmp.0.join("tampered"), mounted(&out));
    fs::write(&item, &bytes[..bytes.len() - 1]).unwrap();
    load.step().unwrap();
    assert!(load
        .drain_save_errors()
        .any(|e| e.contains("ride") && e.contains("Cells/2.json")));
    check(&mut load, 0);
    ride.step().unwrap();
    ride.step().unwrap();
    check(&mut ride, 0);
    assert!(ride.step().unwrap_err().contains("Cells/2.json"));
    check(&mut ride, 0);
    drop((ride, load));
    fs::write(item, bytes).unwrap();
    archive(&out, &tmp.0);
    fs::rename(&out, tmp.0.join("unmounted")).unwrap();
    fs::create_dir(tmp.0.join("Cells")).unwrap();
    fs::write(tmp.0.join("Cells/2.json"), b"decoy").unwrap();
    drive(&tmp.0.join("archive"), || {
        mounted(&tmp.0.join("Ridge.xgpak"))
    });
}

fn archive(out: &Path, root: &Path) {
    let mut app = GameLaunch {
        name: "Ridge".into(),
        version: "1.0.0".into(),
        diagnostics: false,
        icon: false,
        package: String::new(),
        index: String::new(),
        publisher: None,
        grants: Vec::new(),
    };
    assemble(out, root, &mut app, String::new(), None, |exe, _| {
        fs::write(exe, b"test template").map_err(|e| e.to_string())
    })
    .unwrap();
}
