//! 在同一提交的双相机帧上比较逐像素结果。没有设备、工程或真实绘制时必须失败。
use crate::{
    gizmo::project,
    scene_view::{flags::Column, picking::SceneRay},
    EditorState,
};
use std::{fs, path::PathBuf};
use xgc_asset::localization::GameText;
use xgc_base::EntityId;
use xgc_render::{
    GpuContext, GpuResource, MeshCache, Renderer, ResourceDesc, ResourceUsage, SceneShading,
    ViewTargets,
};

struct Cameras<'a> {
    gpu: &'a GpuContext,
    renderer: Renderer,
    targets: ViewTargets,
    scene: GpuResource,
    game: GpuResource,
    text: GameText,
    size: [u32; 2],
}

fn changed(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    assert_eq!(a.len() % 4, 0);
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| x != y)
        .count()
}

impl<'a> Cameras<'a> {
    fn new(gpu: &'a GpuContext, state: &EditorState, size: [u32; 2]) -> Self {
        let mut renderer = Renderer::new(MeshCache::with_assets(state.asset_paths()));
        let project = state.project.as_ref().unwrap().manifest();
        renderer.apply_project_settings(gpu, project.render, project.quality);
        let texture = |label| {
            gpu.create_resource(&ResourceDesc::texture2d(
                label,
                "rgba8unorm-srgb",
                size[0],
                size[1],
                vec![ResourceUsage::ColorAttachment, ResourceUsage::Sampled],
            ))
            .unwrap()
        };
        Self {
            gpu,
            renderer,
            targets: ViewTargets::default(),
            scene: texture("edit"),
            game: texture("game"),
            text: crate::hud_ops::load_text(state, xgc_host::Language::English).unwrap(),
            size,
        }
    }
    fn read(&self, target: &GpuResource) -> Vec<u8> {
        let [w, h] = self.size;
        let data = self
            .gpu
            .read_texture_rgba8(target.as_texture().unwrap(), w, h)
            .unwrap();
        assert_eq!(data.len(), (w * h * 4) as usize);
        assert!(data.chunks_exact(4).any(|p| p != &data[..4]));
        data
    }
    fn draw(&mut self, state: &mut EditorState, game: &[u8]) -> Vec<u8> {
        state
            .with_scene_view(|state, view| {
                let scene = view
                    .scene_frame(state, &mut self.renderer, &self.scene)
                    .unwrap();
                let (play, edit) = self
                    .renderer
                    .render_preview(
                        self.gpu,
                        self.game.as_texture().unwrap(),
                        state.world(),
                        &self.text,
                        &mut self.targets,
                        Some(scene),
                    )
                    .unwrap();
                assert!(play.draws > 0 && edit.unwrap().draws > 0);
            })
            .unwrap();
        assert_eq!(
            changed(game, &self.read(&self.game)),
            0,
            "编辑操作改变了游戏视口"
        );
        self.read(&self.scene)
    }
    fn hit(&mut self, state: &mut EditorState) -> EntityId {
        state
            .with_scene_view(|state, view| {
                let extent = self.size.map(|v| v as f32);
                let pos = project(view.orbit.view(self.size).0, [0., 1., 0.], extent).unwrap();
                let ray = SceneRay::new(&view.orbit, self.size, [0.; 2], extent, pos).unwrap();
                ray.hit(state, &mut self.renderer, view.flags())
                    .unwrap()
                    .unwrap()
                    .entity
            })
            .unwrap()
    }
    fn verify(&mut self, state: &mut EditorState) {
        let id = EntityId::from_raw;
        let width = self.size[0];
        // 先单独渲染游戏相机，避免把双视口中的共同错误当成基准。
        self.renderer
            .render_game(
                self.gpu,
                self.game.as_texture().unwrap(),
                state.world(),
                &self.text,
            )
            .unwrap();
        let game = self.read(&self.game);
        let original = self.draw(state, &game);
        assert!(changed(&original, &game) > 100);
        assert_eq!(self.hit(state), id(16));
        state
            .scene_view()
            .unwrap()
            .toggle_flag(id(16), Column::Picking);
        assert_eq!(self.hit(state), id(12));
        assert_eq!(changed(&original, &self.draw(state, &game)), 0);
        state.scene_view().unwrap().reset_flags(Column::Picking);
        assert_eq!(self.hit(state), id(16));
        state
            .scene_view()
            .unwrap()
            .toggle_flag(id(16), Column::Visibility);
        let hidden = changed(&original, &self.draw(state, &game));
        assert!(hidden > 100);
        assert_eq!(self.hit(state), id(12));
        state
            .scene_view()
            .unwrap()
            .toggle_flag(id(16), Column::Visibility);
        assert_eq!(changed(&original, &self.draw(state, &game)), 0);
        assert_eq!(self.hit(state), id(16));

        let selected = vec![id(13), id(16)];
        state.select_many(selected.clone());
        let before = self.draw(state, &game);
        assert!(state.toggle_scene_isolation().unwrap());
        assert!(state.scene_view().unwrap().flags().pickable(id(14)));
        assert!(!state.scene_view().unwrap().flags().pickable(id(22)));
        assert_eq!(self.hit(state), id(16));
        let isolated = changed(&before, &self.draw(state, &game));
        assert!(isolated > 100);
        assert_eq!(state.selection(), selected);
        assert!(!state.toggle_scene_isolation().unwrap());
        assert_eq!(changed(&before, &self.draw(state, &game)), 0);
        eprintln!(
            "width={width} hidden={hidden} isolation={isolated} restore=0 game=0 pick=16/12/16"
        );

        state.select(Some(id(25)));
        let lit = self.draw(state, &game);
        let mut seen = Vec::<Vec<u8>>::new();
        use SceneShading::*;
        for mode in [BaseColor, Normals, Metallic, Roughness, UvChecker, Lit] {
            state.scene_view().unwrap().orbit.shading = mode;
            let frame = self.draw(state, &game);
            // 变化必须来自可见颜色。透明度的区别不能证明通道绘制正确。
            let rgb_changes = |other: &[u8]| {
                other
                    .chunks_exact(4)
                    .zip(frame.chunks_exact(4))
                    .filter(|(a, b)| a[..3] != b[..3])
                    .count()
            };
            let nearest = seen
                .iter()
                .map(|p| rgb_changes(p))
                .min()
                .unwrap_or_else(|| rgb_changes(&lit));
            let delta = rgb_changes(&lit);
            eprintln!("width={width} mode={mode:?} rgb={delta} nearest={nearest} game=0");
            if mode == Lit {
                assert_eq!(changed(&lit, &frame), 0);
            } else {
                assert!(delta > 100);
            }
            assert!(nearest > 100);
            seen.push(frame);
        }
        assert_eq!(state.selected(), Some(id(25)));
        state.select_many(vec![id(13), id(22)]);
        state.toggle_scene_isolation().unwrap();
        let before = self.draw(state, &game);
        state.frame_scene_selection().unwrap();
        let framed = changed(&before, &self.draw(state, &game));
        assert!(framed > 100);
        eprintln!("width={width} frame={framed} game=0");
    }
}

#[test]
#[ignore = "需要 GPU 与当前构建生成的只读 XGC_SAVE_PROJECT 工程"]
fn scene_isolation_picking_and_shading_leave_game_pixels_unchanged() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let file = root.join("scenes/showcase.json");
    let bytes = fs::read(&file).unwrap();
    let gpu = GpuContext::headless().unwrap();
    let info = gpu.adapter_info();
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    eprintln!("adapter={} backend={:?}", info.name, info.backend);
    for size in [[1280, 720], [1440, 900], [1920, 1080]] {
        let mut state = EditorState::load(&root, false).unwrap();
        assert_eq!(state.current_scene(), Some("scenes/showcase.json"));
        let world = state.world().world_data();
        Cameras::new(&gpu, &state, size).verify(&mut state);
        assert_eq!(state.world().world_data(), world);
        assert!(!state.is_dirty() && !state.can_undo() && !state.can_redo());
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
}
