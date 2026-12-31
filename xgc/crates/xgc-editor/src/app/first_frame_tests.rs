//! 同一套首帧断言还须验证实际窗口初始化时选择的观察机位和网格。
use super::{EditorApp, EditorState, Renderer};
use crate::{
    fixtures::{showcase, static_project, SCENE},
    scene_view::first_frame::check_projection,
    scratch::Scratch,
};
use std::fs;

#[test]
fn viewport_pick_and_gizmo_match_both_branches_before_play() {
    let scratch = static_project();
    let state = EditorState::load(&scratch.0, false).unwrap();
    let app = EditorApp::new(state, Default::default());
    check_projection(&app.state, &app.orbit, Renderer::new(app.viewport_meshes()));

    // 再用原场景相机和真实模型复核，避免只在替换过网格的隔离场景通过。
    let scratch = Scratch::new();
    let path = scratch.0.join(SCENE);
    fs::copy(showcase(), &path).unwrap();
    let app = EditorApp::new(EditorState::load(&path, false).unwrap(), Default::default());
    let root = showcase().parent().unwrap().parent().unwrap();
    let meshes = super::MeshCache::with_assets(xgc_host::asset_paths(Some(root), &[]));
    check_projection(&app.state, &app.orbit, Renderer::new(meshes));
}
