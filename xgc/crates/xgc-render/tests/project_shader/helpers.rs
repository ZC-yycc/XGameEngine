//! 不同作者可各自定义同名辅助函数。用同一批四个物体核对绑定和热更新。
use super::*;

fn shader(rgb: &str) -> String {
    format!(
        "fn tint(k: f32) -> vec3<f32> {{ return vec3<f32>({rgb}); }}
fn xgc_surface(s: XgcSurface) -> XgcMaterial {{
    return XgcMaterial(tint(s.strength), 0.2, 0.3);
}}"
    )
}

#[test]
fn independent_helpers_share_a_draw_and_reload_in_isolation() {
    let (root, world) = fixture();
    let gpu = GpuContext::headless().unwrap();
    let mut renderer = Renderer::new(MeshCache::with_assets(paths(&root.0)));
    let original = draw(&gpu, &mut renderer, &world);
    let rain = root.0.join("Shaders/Rain.wgsl");
    let rock = root.0.join("Shaders/Rock.wgsl");
    fs::write(&rain, shader("k,0.,0.")).unwrap();
    fs::write(&rock, shader("0.,0.,k")).unwrap();
    assert!(renderer.reload_project_materials(&gpu).unwrap());
    assert_eq!(draw(&gpu, &mut renderer, &world), original);
    assert!(!renderer.reload_project_materials(&gpu).unwrap());

    fs::write(&rock, shader("unknown,k,k")).unwrap();
    let err = renderer.reload_project_materials(&gpu).unwrap_err();
    assert!(
        err.contains("Rock.wgsl:1:") && err.contains("unknown"),
        "{err}"
    );
    assert_eq!(draw(&gpu, &mut renderer, &world), original);

    fs::write(&rock, shader("0.,k,k")).unwrap();
    let id = renderer.request_material_reload(&gpu).unwrap();
    assert!(finish_update(&gpu, &mut renderer, id).unwrap());
    let mut colors = centers(&original);
    colors[2] = [0, 255, 255];
    assert_eq!(centers(&draw(&gpu, &mut renderer, &world)), colors);
    assert_eq!(renderer.surface_installations(), 3);
}

#[test]
fn independent_helpers_resolve_nested_calls_without_renaming_fields() {
    let source = r#"
fn /* x /* x */ x */ x(v: f32) -> f32 { return v * 0.5; }
fn touch() {}
fn xgc_surface_noise(s: XgcSurface) -> f32 {
    var v = s.normal.x;
    if v > 0.0 { touch(); v = x(x(v)); }
    switch u32(v) {
        case 0u: { v = x(xgc_world_uv(s, 1).x); }
        default: { for (var i = 0; i < 2; i++) { v = x(v); } }
    }
    return v;
}
fn xgc_surface(s: XgcSurface) -> XgcMaterial {
    return XgcMaterial(s.material.albedo, xgc_surface_noise(s), s.material.roughness);
}"#;
    let mut sources = vec![
        ("A.wgsl".into(), source.into()),
        ("B.wgsl".into(), source.replace("0.5", "0.3")),
    ];
    let validate = |sources: &[(String, String)]| {
        xgc_render::validate_project_surfaces(sources, &Default::default())
    };
    validate(&sources).unwrap();
    sources[1].1 = RAIN.replace("s.strength", "xgc_surface_noise(s)");
    let err = validate(&sources).unwrap_err();
    assert!(
        err.contains("B.wgsl:2:") && err.contains("xgc_surface_noise"),
        "{err}"
    );
}
