#[test]
#[ignore = "需要 GPU，用 render-frame 实际像素核对词条、参数与绑定"]
fn localized_shot_matches_the_displayed_text() {
    let root = super::scratch::Scratch::new();
    let world = xgc_world::World::new();
    xgc_store::ProjectSession::create(&root.0, "main", &world, &[]).unwrap();
    let path = root.0.join("project.xgc");
    let mut manifest = xgc_store::load_project(&path).unwrap();
    manifest.input = Some("input.ron".into());
    xgc_store::save_project(&path, &manifest).unwrap();
    std::fs::write(
        root.0.join("input.ron"),
        r#"InputMap(actions:{"Use":[Key(KeyJ)]})"#,
    )
    .unwrap();
    let translations =
        xgc_host::Language::ALL.map(|l| format!(r#""{}":"{{key:Use}} {{n}}""#, l.code()));
    std::fs::write(
        root.0.join("locales.ron"),
        format!(r#"{{"title":{{{}}}}}"#, translations.join(",")),
    )
    .unwrap();
    let gpu = xgc_render::GpuContext::headless().unwrap();
    let draw = |text: &str| {
        let mut world = xgc_world::World::new();
        world.spawn((
            xgc_world::UiElement {
                kind: "text".into(),
                text: text.into(),
                offset_max: [260., 76.],
                ..Default::default()
            },
            xgc_world::UiLayout::default(),
        ));
        super::render_world_rgba(&gpu, root.0.to_str(), &world, vec![], 288, 96)
            .unwrap()
            .0
    };
    let expected = draw("J 42");
    assert!(expected != draw("J 43"), "参考图没有绘制文字");
    assert!(expected == draw("loc://title?n=42"), "截图未解析词条和按键");
}

// 通过与 render-frame 相同的项目读取边界传入设置，确保默认值及消毒语义都在。
fn frame_settings(fields: &str) -> xgc_asset::CookRuntime {
    let root = super::scratch::Scratch::new();
    let manifest = format!(
        r#"(
        format_version: {}, game_id: "ab1234567890abcdeffedcba09876543", next_entity_id: 1, name: "Frame",
        scene_catalog: (
            entry_scene: "scenes/main.json", build_order: [],
            files: [(scene: "scenes/main.json", world: "scenes/main.json")],
        ),
        content: (
            models: "Resources", textures: "Resources", audio: "Resources",
            prefabs: "Prefabs", scripts: "Scripts",
        ),
        {fields}
    )"#,
        xgc_store::PROJECT_FORMAT_VERSION
    );
    std::fs::write(root.0.join("project.xgc"), manifest).unwrap();
    super::load_runtime(&root.0).unwrap().0.unwrap()
}

#[test]
fn reads_exposure_and_sanitizes_invalid_values() {
    assert_eq!(
        frame_settings("render: (exposure: 2.5)").render.exposure,
        2.5
    );
    let zero = frame_settings("render: (exposure: 0.0)").render;
    assert_eq!(
        xgc_render::sanitize_exposure(zero.exposure),
        xgc_render::EXPOSURE_DEFAULT
    );
    assert_eq!(
        frame_settings("").render.exposure,
        xgc_render::EXPOSURE_DEFAULT
    );
}

#[test]
fn reads_lod_bias_and_quality_through_the_project_entry() {
    for (fields, expected) in [
        ("", 1.0),
        ("render: (lod_bias: 2.0)", 2.0),
        ("quality: (preset: Some(Low))", 0.6),
        (
            "render: (lod_bias: 2.0), quality: (preset: Some(High))",
            2.5,
        ),
        ("quality: (preset: Some(High), lod_scale: Some(0.75))", 0.75),
        ("quality: (preset: Some(High), lod_scale: Some(NaN))", 1.25),
        ("quality: (lod_scale: Some(-1.0))", 0.05),
        ("quality: (lod_scale: Some(11.0))", 10.0),
        ("render: (lod_bias: 0.0), quality: (preset: Some(Low))", 0.0),
    ] {
        let runtime = frame_settings(fields);
        assert_eq!(
            runtime.render.lod_bias * runtime.quality.resolve(4).lod_scale,
            expected,
            "{fields}"
        );
    }
}

#[test]
fn reads_postprocessing_through_the_project_entry() {
    let settings = frame_settings("render: (shadow: (softness: 0.5, cascade_blend: 0.05))").render;
    assert_eq!(settings.shadow.softness, 0.5);
    assert_eq!(settings.shadow.cascade_blend, 0.05);
    assert!(settings.shadow.is_enabled());
    // 没写的节保持缺省，曝光 1.0，其余全关。
    assert_eq!(settings.exposure, xgc_render::EXPOSURE_DEFAULT);
    assert!(!settings.bloom.is_enabled());
    assert!(!settings.taa.is_enabled());
    assert!(!settings.fxaa.is_enabled());

    // 按渲染器消费时的规则处理，负数归零，合法的 `cascade_blend: 2.0` 保留。
    let settings = frame_settings("render: (shadow: (softness: -0.5, cascade_blend: 2.0))")
        .render
        .sanitized();
    assert_eq!(settings.shadow.softness, 0.0);
    assert_eq!(settings.shadow.cascade_blend, 2.0);

    // 缺 `render.shadow` 节 = 关。
    let settings = frame_settings("render: ()").render;
    assert_eq!(settings.shadow, xgc_render::ShadowSettings::default());
    assert!(!settings.shadow.is_enabled());
    assert!(!settings.taa.is_enabled());

    // 显式开 TAA：历史权重真的被读出来并夹进 [0, 0.98]。
    let settings = frame_settings("render: (taa: (enabled: true, history_weight: 0.95))").render;
    assert!(settings.taa.is_enabled());
    assert_eq!(settings.taa.history_weight, 0.95);
    let settings = frame_settings("render: (taa: (enabled: true, history_weight: 3.0))")
        .render
        .sanitized();
    assert_eq!(settings.taa.history_weight, xgc_render::MAX_HISTORY_WEIGHT);

    // 显式开 SSAO：三个画质旋钮都从入口读出来，非法值在消费边界消毒。
    let settings =
        frame_settings("render: (ssao: (enabled: true, strength: 2.0, radius: 3.0, bias: 0.1))")
            .render;
    assert!(settings.ssao.is_enabled());
    assert_eq!(settings.ssao.strength, 2.0);
    assert_eq!(settings.ssao.radius, 3.0);
    assert_eq!(settings.ssao.bias, 0.1);
    let settings =
        frame_settings("render: (ssao: (enabled: true, strength: 9.0, radius: 99.0, bias: 9.0))")
            .render
            .sanitized();
    assert_eq!(
        settings.ssao.strength,
        xgc_render::SsaoSettings::MAX_STRENGTH
    );
    assert_eq!(settings.ssao.radius, xgc_render::SsaoSettings::MAX_RADIUS);
    assert_eq!(settings.ssao.bias, xgc_render::SsaoSettings::MAX_BIAS);
    // 缺省时强度有默认值，但不启用。
    let settings = frame_settings("render: ()").render;
    assert_eq!(settings.ssao, xgc_render::SsaoSettings::default());
}
