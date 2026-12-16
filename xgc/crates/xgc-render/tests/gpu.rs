//! 真实 GPU 资源创建；没有适配器时测试直接跳过（不把 CI 绑在 GPU 上）。

use xgc_render::{
    build_draw_list, GpuContext, GpuResource, Mesh, MeshCache, RenderCache, ResourceDesc,
    ResourceTable, ResourceUsage,
};
use xgc_world::{GlobalTransform, Material, MeshRenderer, World};

#[test]
fn gpu_resources_are_created_when_adapter_available() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let texture = ResourceDesc::texture2d(
        "color",
        "rgba8unorm",
        4,
        4,
        vec![ResourceUsage::ColorAttachment, ResourceUsage::Sampled],
    );
    assert!(matches!(
        context.create_resource(&texture).unwrap(),
        GpuResource::Texture(_)
    ));

    let buffer = ResourceDesc::buffer("uniforms", "struct", 256, vec![ResourceUsage::Uniform]);
    assert!(matches!(
        context.create_resource(&buffer).unwrap(),
        GpuResource::Buffer(_)
    ));

    let mut table = ResourceTable::new();
    table.add(texture).unwrap();
    table.add(buffer).unwrap();
    let created = context.create_resources(&table).unwrap();
    assert_eq!(created.len(), 2);

    let readback = ResourceDesc::texture2d(
        "readback",
        "rgba8unorm",
        2,
        2,
        vec![ResourceUsage::ColorAttachment],
    );
    let resource = context.create_resource(&readback).unwrap();
    let texture = resource.as_texture().unwrap();
    context
        .clear_texture_rgba(texture, [1.0, 0.0, 0.0, 1.0])
        .unwrap();
    let pixels = context.read_texture_rgba8(texture, 2, 2).unwrap();
    assert_eq!(pixels.len(), 16);
    assert_eq!(&pixels[..4], &[255, 0, 0, 255]);
    assert_eq!(&pixels[12..16], &[255, 0, 0, 255]);

    context.draw_triangle(texture).unwrap();
    let pixels = context.read_texture_rgba8(texture, 2, 2).unwrap();
    assert!((pixels[0] as i32 - 26).abs() <= 1, "实际 {pixels:?}");
    assert!((pixels[1] as i32 - 204).abs() <= 1, "实际 {pixels:?}");
    assert!((pixels[2] as i32 - 51).abs() <= 1, "实际 {pixels:?}");
    assert_eq!(pixels[3], 255);

    let pipeline = context.create_triangle_pipeline(texture.format());
    pipeline
        .draw(&context, texture, [0.2, 0.4, 0.6, 1.0])
        .unwrap();
    let pixels = context.read_texture_rgba8(texture, 2, 2).unwrap();
    assert!((pixels[0] as i32 - 51).abs() <= 1, "实际 {pixels:?}");
    assert!((pixels[1] as i32 - 102).abs() <= 1, "实际 {pixels:?}");
    assert!((pixels[2] as i32 - 153).abs() <= 1, "实际 {pixels:?}");
    assert_eq!(pixels[3], 255);

    let mut world = World::new();
    world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "builtin://cube".to_string(),
        },
        Material {
            base_color: [0.0, 1.0, 0.0, 1.0],
            roughness: 0.5,
            roughness_override: true,
            ..Material::default()
        },
    ));
    world.spawn((
        GlobalTransform::default(),
        MeshRenderer {
            model: "builtin://cube".to_string(),
        },
        Material {
            base_color: [0.0, 0.0, 1.0, 1.0],
            roughness: 0.5,
            roughness_override: true,
            ..Material::default()
        },
    ));
    let list = build_draw_list(&world);
    context.draw_list(texture, &list).unwrap();
    let pixels = context.read_texture_rgba8(texture, 2, 2).unwrap();
    assert_eq!(&pixels[..4], &[0, 0, 255, 255]);

    let mut cache = RenderCache::new();
    cache.draw_list(&context, texture, &list).unwrap();
    let pixels = context.read_texture_rgba8(texture, 2, 2).unwrap();
    assert_eq!(&pixels[..4], &[0, 0, 255, 255]);
    cache.draw_list(&context, texture, &list).unwrap();
    let pixels = context.read_texture_rgba8(texture, 2, 2).unwrap();
    assert_eq!(&pixels[..4], &[0, 0, 255, 255]);

    let mut meshes = MeshCache::new(".");
    let mut cached_meshes = RenderCache::new();
    cached_meshes
        .draw_list_with_meshes(&context, texture, &list, &mut meshes)
        .unwrap();
    let pixels = context.read_texture_rgba8(texture, 2, 2).unwrap();
    assert_eq!(&pixels[..4], &[0, 0, 255, 255]);

    let quad_texture = ResourceDesc::texture2d(
        "quad",
        "rgba8unorm",
        4,
        4,
        vec![ResourceUsage::ColorAttachment],
    );
    let quad_resource = context.create_resource(&quad_texture).unwrap();
    let quad = quad_resource.as_texture().unwrap();
    let pipeline = context.create_triangle_pipeline(quad.format());
    pipeline
        .draw_mesh(&context, quad, &Mesh::quad(), [0.0, 1.0, 0.0, 1.0], true)
        .unwrap();
    let pixels = context.read_texture_rgba8(quad, 4, 4).unwrap();
    assert_eq!(&pixels[..4], &[0, 0, 0, 255], "角点应在四边形外");
    let center = 4 * (2 * 4 + 2);
    assert_eq!(&pixels[center..center + 4], &[0, 255, 0, 255]);
}

#[test]
fn unsupported_format_is_reported() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let texture = ResourceDesc::texture2d(
        "bad",
        "not-a-format",
        1,
        1,
        vec![ResourceUsage::ColorAttachment],
    );
    assert!(context.create_resource(&texture).is_err());
}
