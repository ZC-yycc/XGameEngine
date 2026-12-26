//! Morph target 端到端回归：GLB 解析、权重动画采样与真实 GPU 离屏绘制。
//!
//! 这里用合成 GLB 构造「四边形 + 一个把顶点整体移出视野的目标」，离屏渲染
//! 对比默认权重与权重 1 的像素，证明形变不是只解析进了数据却没走渲染路径。

use std::path::PathBuf;

use serde_json::{json, Value};
use xgc_render::{load_glb, GpuContext, MeshCache, Renderer, ResourceDesc, ResourceUsage};
use xgc_world::{
    Animator, Camera, GlobalTransform, Material, MeshRenderer, Morph, SceneEnvironment, World,
};

fn glb_container(json: &Value, mut bin: Vec<u8>) -> Vec<u8> {
    let mut json_bytes = serde_json::to_vec(json).unwrap();
    while json_bytes.len() % 4 != 0 {
        json_bytes.push(b' ');
    }
    while bin.len() % 4 != 0 {
        bin.push(0);
    }
    let total = 12 + 8 + json_bytes.len() + 8 + bin.len();
    let mut glb = Vec::with_capacity(total);
    glb.extend_from_slice(&0x4654_6C67u32.to_le_bytes());
    glb.extend_from_slice(&2u32.to_le_bytes());
    glb.extend_from_slice(&(total as u32).to_le_bytes());
    glb.extend_from_slice(&(json_bytes.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x4E4F_534Au32.to_le_bytes());
    glb.extend_from_slice(&json_bytes);
    glb.extend_from_slice(&(bin.len() as u32).to_le_bytes());
    glb.extend_from_slice(&0x004E_4942u32.to_le_bytes());
    glb.extend_from_slice(&bin);
    glb
}

fn write_glb(tag: &str, json: &Value, bin: Vec<u8>) -> PathBuf {
    let path = std::env::temp_dir().join(format!(
        "xgc_morph_{tag}_{}_{}.glb",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos()
    ));
    std::fs::write(&path, glb_container(json, bin)).unwrap();
    path
}

fn push_vec3(bin: &mut Vec<u8>, values: &[[f32; 3]]) {
    for value in values {
        for component in value {
            bin.extend_from_slice(&component.to_le_bytes());
        }
    }
}

fn morph_fixture(tag: &str) -> (PathBuf, PathBuf) {
    let mut bin = Vec::new();
    // 基础四边形（XY 平面，面向 z=+ 相机）与法线。
    let quad = [
        [-1.0f32, -1.0, 0.0],
        [1.0, -1.0, 0.0],
        [1.0, 1.0, 0.0],
        [-1.0, 1.0, 0.0],
    ];
    push_vec3(&mut bin, &quad);
    push_vec3(&mut bin, &[[0.0, 0.0, 1.0]; 4]);
    push_vec3(
        &mut bin,
        &[
            [4.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
            [4.0, 0.0, 0.0],
        ],
    );
    let indices: [u16; 6] = [0, 1, 2, 0, 2, 3];
    let index_offset = bin.len();
    for index in indices {
        bin.extend_from_slice(&index.to_le_bytes());
    }
    let times = [0.0f32, 1.0];
    let time_offset = bin.len();
    for value in times {
        bin.extend_from_slice(&value.to_le_bytes());
    }
    let weights = [0.0f32, 1.0];
    let weight_offset = bin.len();
    for value in weights {
        bin.extend_from_slice(&value.to_le_bytes());
    }
    let json = json!({
        "meshes": [{
            "weights": [0.0],
            "extras": {"targetNames": ["MoveAway"]},
            "primitives": [{
                "attributes": {"POSITION": 0, "NORMAL": 1},
                "indices": 2,
                "targets": [{"POSITION": 3}],
                "mode": 4
            }]
        }],
        "materials": [{"pbrMetallicRoughness": {
            "baseColorFactor": [0.0, 1.0, 0.0, 1.0],
            "metallicFactor": 0.0,
            "roughnessFactor": 1.0
        }}],
        "meshes_material": null,
        "nodes": [{"name": "face", "mesh": 0}],
        "animations": [{
            "name": "Talk",
            "samplers": [{"input": 4, "output": 5, "interpolation": "LINEAR"}],
            "channels": [{"sampler": 0, "target": {"node": 0, "path": "weights"}}]
        }],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": 2, "componentType": 5123, "count": 6, "type": "SCALAR"},
            {"bufferView": 3, "componentType": 5126, "count": 4, "type": "VEC3"},
            {"bufferView": 4, "componentType": 5126, "count": 2, "type": "SCALAR"},
            {"bufferView": 5, "componentType": 5126, "count": 2, "type": "SCALAR"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 48},
            {"buffer": 0, "byteOffset": 48, "byteLength": 48},
            {"buffer": 0, "byteOffset": index_offset, "byteLength": 12},
            {"buffer": 0, "byteOffset": 108, "byteLength": 48},
            {"buffer": 0, "byteOffset": time_offset, "byteLength": 8},
            {"buffer": 0, "byteOffset": weight_offset, "byteLength": 8}
        ]
    });
    // 让 primitive 引用绿色材质：load_glb 只看 primitive.material。
    let mut json = json;
    json["meshes"][0]["primitives"][0]["material"] = json!(0);
    json.as_object_mut().unwrap().remove("meshes_material");
    let dir = std::env::temp_dir().join(format!("xgc_morph_fixture_{tag}_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("morph.glb");
    std::fs::write(&path, glb_container(&json, bin)).unwrap();
    (dir, path)
}

#[test]
fn glb_morph_targets_and_weight_animation_parse_and_sample() {
    let (dir, path) = morph_fixture("parse");
    let mesh = load_glb(&path).unwrap();
    let morph = mesh.morph.as_ref().expect("应解析出形变目标");
    assert_eq!(morph.names, vec!["MoveAway"]);
    assert_eq!(morph.defaults, vec![0.0]);
    assert_eq!(morph.positions.len(), 1);
    assert_eq!(morph.positions[0][0], [4.0, 0.0, 0.0]);
    assert!(morph.normals.is_empty());

    let animations = mesh.animations.as_ref().expect("应解析出权重动画");
    let start = animations.morph_weights("Talk", 0.0, true).unwrap();
    assert_eq!(start, vec![0.0]);
    let end = animations.morph_weights("Talk", 1.0, false).unwrap();
    assert_eq!(end, vec![1.0]);
    let wrapped = animations.morph_weights("Talk", 1.0, true).unwrap();
    assert_eq!(wrapped, vec![0.0], "循环到剪辑终点应回绕到第 0 帧");
    let middle = animations.morph_weights("Talk", 0.25, true).unwrap();
    assert!((middle[0] - 0.25).abs() < 1e-5);
    assert!(animations.morph_weights("Talk", f32::NAN, true).is_none());
    assert!(animations.morph_weights("Missing", 0.0, true).is_none());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn glb_morph_target_names_fallback_and_bad_shape_rejected() {
    let mut bin = Vec::new();
    push_vec3(
        &mut bin,
        &[[0.0, 0.0, 0.0], [1.0, 0.0, 0.0], [0.0, 1.0, 0.0]],
    );
    push_vec3(
        &mut bin,
        &[[0.0, 0.0, 0.0], [0.0, 0.0, 0.0], [0.0, 0.0, 0.0]],
    );
    let json = json!({
        "meshes": [{"primitives": [{
            "attributes": {"POSITION": 0},
            "targets": [{"POSITION": 1}],
            "mode": 4
        }]}],
        "accessors": [
            {"bufferView": 0, "componentType": 5126, "count": 3, "type": "VEC3"},
            {"bufferView": 1, "componentType": 5126, "count": 3, "type": "VEC3"}
        ],
        "bufferViews": [
            {"buffer": 0, "byteOffset": 0, "byteLength": 36},
            {"buffer": 0, "byteOffset": 36, "byteLength": 36}
        ]
    });
    let bin_for_bad = bin.clone();
    let path = write_glb("fallback", &json, bin);
    let mesh = load_glb(&path).unwrap();
    let morph = mesh.morph.as_ref().unwrap();
    assert_eq!(morph.names, vec!["Target 0"]);
    assert_eq!(morph.defaults, vec![0.0]);
    std::fs::remove_file(&path).unwrap();

    // 目标顶点数比基础网格少：必须拒绝，不能悄悄错位。
    let mut bad = json.clone();
    bad["accessors"][1]["count"] = json!(2);
    let path = write_glb("bad-shape", &bad, bin_for_bad);
    let err = load_glb(&path).unwrap_err();
    assert!(err.to_string().contains("形变目标 POSITION"), "{err}");
    std::fs::remove_file(&path).unwrap();
}

#[test]
fn morph_deformation_changes_rendered_pixels() {
    let (dir, _path) = morph_fixture("render");
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        std::fs::remove_dir_all(&dir).unwrap();
        return;
    };
    let target = context
        .create_resource(&ResourceDesc::texture2d(
            "morph-render",
            "rgba8unorm",
            64,
            64,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let mut cache = MeshCache::new(&dir);
    cache.get("morph.glb").unwrap();
    let mut renderer = Renderer::new(cache);
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "morph.glb".into(),
        },
        Material::default(),
    ));
    world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, 3.0],
            ..GlobalTransform::default()
        },
        Camera::default(),
    ));
    renderer.render(&context, texture, &world).unwrap();
    let base = context.read_texture_rgba8(texture, 64, 64).unwrap();
    let center = 4 * (32 * 64 + 32);
    let before = [base[center], base[center + 1], base[center + 2]].map(i32::from);
    assert!(
        before[1] > before[0] && before[1] > before[2],
        "权重 0 时绿色四边形应覆盖画面中心，实际 {before:?}"
    );

    // 同一世界加权重 1：目标把整片四边形推出视野，中心必须不再是绿色。
    let mut morphed = World::new();
    morphed.set_environment(SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    let entity = morphed.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "morph.glb".into(),
        },
        Material::default(),
        Morph { weights: vec![1.0] },
    ));
    morphed.spawn((
        GlobalTransform {
            position: [0.0, 0.0, 3.0],
            ..GlobalTransform::default()
        },
        Camera::default(),
    ));
    // 重新用一个缓存构造 Renderer，避免共享缓存对 Key 的跨世界缓存干扰。
    let mut cache = MeshCache::new(&dir);
    cache.get("morph.glb").unwrap();
    let mut renderer = Renderer::new(cache);
    renderer.render(&context, texture, &morphed).unwrap();
    let after = context.read_texture_rgba8(texture, 64, 64).unwrap();
    let moved = [after[center], after[center + 1], after[center + 2]].map(i32::from);
    assert!(
        moved.iter().zip(&before).any(|(a, b)| (a - b).abs() > 30),
        "实体权重 1 必须走 CPU 形变路径并移动像素（实体 {entity:?}，前 {before:?} 后 {moved:?}）"
    );
    assert!(
        moved[1] < before[1],
        "权重 1 时目标已把四边形移出视野，中心绿色通道应下降：前 {before:?} 后 {moved:?}"
    );

    // 动画权重优先于实体组件：实体权重写 0，剪辑播到末帧权重 1 仍应移出视野。
    let mut animated = World::new();
    animated.set_environment(SceneEnvironment {
        lights: Vec::new(),
        ambient: [1.0; 3],
    });
    animated.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "morph.glb".into(),
        },
        Morph { weights: vec![0.0] },
        Animator {
            clip: "Talk".into(),
            time: 1.0,
            looping: false,
            autoplay: false,
            ..Animator::default()
        },
    ));
    animated.spawn((
        GlobalTransform {
            position: [0.0, 0.0, 3.0],
            ..GlobalTransform::default()
        },
        Camera::default(),
    ));
    let mut cache = MeshCache::new(&dir);
    cache.get("morph.glb").unwrap();
    let mut renderer = Renderer::new(cache);
    renderer.render(&context, texture, &animated).unwrap();
    let clip = context.read_texture_rgba8(texture, 64, 64).unwrap();
    let animated_pixel = [clip[center], clip[center + 1], clip[center + 2]].map(i32::from);
    assert!(
        animated_pixel[1] < before[1],
        "动画权重 1 应覆盖实体权重 0，把四边形移出中心：前 {before:?} 后 {animated_pixel:?}"
    );
    std::fs::remove_dir_all(&dir).unwrap();
}

#[test]
fn zero_weight_does_not_hide_the_next_instances_deformation() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let (dir, _) = morph_fixture("mixed");
    let target = context
        .create_resource(&ResourceDesc::texture2d(
            "mixed-morph",
            "rgba8unorm",
            64,
            64,
            vec![ResourceUsage::ColorAttachment],
        ))
        .unwrap();
    let texture = target.as_texture().unwrap();
    let mut world = World::new();
    world.set_environment(SceneEnvironment {
        lights: vec![xgc_world::SceneLight {
            casts_shadow: true,
            shadow_resolution: 128,
            ..xgc_world::SceneLight::directional("Sun", [0.2, -1.0, 0.5], [1.0; 3], 0.8)
        }],
        ambient: [1.0; 3],
    });
    world.spawn((
        GlobalTransform {
            position: [0.0, 0.0, 3.0],
            ..Default::default()
        },
        Camera::default(),
    ));
    // 同模型的零权重实例在视野外。中间一行的形变应把绿色方块移出画面。
    for (x, weight) in [(-5.0, 0.0), (0.0, 1.0), (5.0, 0.0)] {
        world.spawn((
            GlobalTransform {
                position: [x, 0.0, 0.0],
                ..Default::default()
            },
            MeshRenderer {
                model: "morph.glb".into(),
            },
            Morph {
                weights: vec![weight],
            },
        ));
    }
    let mut renderer = Renderer::new(MeshCache::new(&dir));
    let stats = renderer.render(&context, texture, &world).unwrap();
    let pixels = context.read_texture_rgba8(texture, 64, 64).unwrap();
    let center = 4 * (32 * 64 + 32);
    let rgb = &pixels[center..center + 3];
    println!(
        "mixed main={} shadow={} center={rgb:?}",
        stats.draw_calls, stats.directional_shadow_draw_calls
    );
    assert_eq!(stats.draw_calls, 2, "主通道必须按是否形变分组");
    assert_eq!(stats.directional_shadow_passes, 4);
    assert_eq!(
        stats.directional_shadow_draw_calls, 12,
        "阴影只能合并连续的同网格槽位"
    );
    assert!(rgb[1] <= rgb[0].max(rgb[2]));
    std::fs::remove_dir_all(&dir).unwrap();
}
