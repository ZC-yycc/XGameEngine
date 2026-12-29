//! 三档窗口下复核真实长字段、只读状态和实例来源，打开和关闭都不能改动项目。
use super::{gpu, text, EditorApp, EditorState, EntityId};

#[test]
#[ignore = "只读打开 XGC_COMPONENT_PROJECT 指向的 XGame，需 wgpu 串行运行"]
fn property_panel_at_three_widths() {
    let root = std::path::PathBuf::from(std::env::var_os("XGC_COMPONENT_PROJECT").unwrap());
    let out = std::env::temp_dir().join("xgc-inspector");
    std::fs::create_dir_all(&out).unwrap();
    for width in [1280, 1440, 1920] {
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let mut frame = gpu::frames(width);
        for (tag, entity, query, field, expected) in [
            (
                "motion",
                25,
                "motion",
                "root_motion",
                "animation.animator.root_motion",
            ),
            ("blend", 25, "blend_from", "blend_from_looping", "Read only"),
            (
                "source",
                22,
                "core.transform",
                "position (m)",
                "Pillar.prefab.json",
            ),
        ] {
            app.state.select(Some(EntityId::from_raw(entity)));
            app.field_query = query.into();
            gpu::press(width, &mut frame, &mut app, field, None);
            let (start, _) = frame(&mut app, vec![], None);
            let anchor = text(&start, "Copy Path");
            for _ in 0..8 {
                let (view, _) = frame(&mut app, vec![], None);
                assert_eq!(text(&view, "Copy Path"), anchor);
                assert_eq!(text(&view, "Inspector"), text(&start, "Inspector"));
            }
            let path = out.join(format!("{tag}-{width}.png"));
            let (view, _) = frame(&mut app, vec![], Some(&path));
            text(&view, expected);
            text(&view, "Copy Value");
            gpu::press(width, &mut frame, &mut app, field, None);
            let (closed, _) = frame(&mut app, vec![], None);
            assert!(super::visible_text(&closed, "Copy Path").is_none());
            assert_eq!(app.state.world().world_data(), before);
            assert!(!app.state.can_undo());
        }
    }
}
