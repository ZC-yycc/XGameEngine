//! 显示模式必须改变 Scene 的 GPU 纹理。Game 和切回 Lit 后的纹理要与原始帧完全一致。
use super::{
    game::pixels,
    gpu::{frames_at, press},
    EditorApp, EditorState, EntityId,
};
use std::path::PathBuf;

pub(super) fn scene(app: &EditorApp<'_>) -> Vec<u8> {
    let vp = app.viewport.as_ref().unwrap();
    vp.context
        .read_texture_rgba8(&vp.texture, vp.size[0], vp.size[1])
        .unwrap()
}
fn different(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(p, q)| p != q)
        .count()
}

#[test]
#[ignore = "读取 XGC_FOCUS_PROJECT，逐档对照两台相机和预览通道"]
fn scene_shading_modes_change_real_pixels_in_the_editor_camera_only() {
    let root = PathBuf::from(std::env::var_os("XGC_FOCUS_PROJECT").unwrap());
    let dir = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |tag: &str| dir.join(format!("{tag}-{width}.png"));
        let mut frame = frames_at(width, height, std::time::Instant::now);
        let mut app = EditorApp::new(EditorState::load(&root, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let fox = EntityId::from_raw(25);
        app.state.select(Some(fox));
        for label in ["Window", "Game"] {
            press(width, &mut frame, &mut app, label, None);
        }
        frame(&mut app, vec![], Some(&shot("original")));
        let lit = scene(&app);
        let game = pixels(&app);
        let mut seen = vec![];
        for (name, tag) in [
            ("Base Color", "base"),
            ("Normals", "normal"),
            ("Metallic", "metal"),
            ("Roughness", "rough"),
            ("UV Checker", "uv"),
            ("Lit", "lit"),
        ] {
            press(width, &mut frame, &mut app, "View", None);
            press(width, &mut frame, &mut app, name, Some(&shot("modes")));
            frame(&mut app, vec![], Some(&shot(tag)));
            let output = scene(&app);
            let count = different(&lit, &output);
            assert_eq!(different(&game, &pixels(&app)), 0);
            if name == "Lit" {
                assert_eq!(count, 0);
            } else {
                assert!(count > 100, "{name} 未改变场景像素");
            }
            assert!(seen
                .iter()
                .all(|other: &Vec<u8>| different(&output, other) > 100));
            seen.push(output);
            println!("{width} {name}: Scene {count}, Game 0");
        }
        assert_eq!(app.state.selected(), Some(fox));
        assert_eq!(app.state.world().world_data(), before);
        assert!(!app.state.is_dirty() && !app.state.can_undo());
    }
}
