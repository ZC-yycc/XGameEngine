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
    fn game_frame(&mut self, state: &EditorState) -> Vec<u8> {
        self.renderer
            .render_game(
                self.gpu,
                self.game.as_texture().unwrap(),
                state.world(),
                &self.text,
            )
            .unwrap();
        self.read(&self.game)
    }
    fn verify(&mut self, state: &mut EditorState) {
        let id = EntityId::from_raw;
        let width = self.size[0];
        // 先单独渲染游戏相机，避免把双视口中的共同错误当成基准。
        let game = self.game_frame(state);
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

/// 这里只核对工程操作和真正的 Scene / Game 画面。窗口中的模板入口与鼠标分发另验。
#[test]
#[ignore = "需要 GPU 和空的 XGC_COLLECT_OUTPUT，输出三个原生收集关供独立回放"]
fn collect_level_pick_play_and_restore_at_three_widths() {
    use crate::scene_ops::{form::ProjectForm, project::Template};
    use xgc_host::window::WindowInput;
    use xgc_sim::KeyCode;
    let out = PathBuf::from(std::env::var_os("XGC_COLLECT_OUTPUT").unwrap());
    assert!(out.is_absolute() && fs::read_dir(&out).unwrap().next().is_none());
    let gpu = GpuContext::headless().unwrap();
    let info = gpu.adapter_info();
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    eprintln!("adapter={} backend={:?}", info.name, info.backend);
    let mut games = std::collections::HashSet::new();
    for size @ [width, height] in [[1280, 720], [1440, 900], [1920, 1080]] {
        let root = out.join(format!("拾光 {width}"));
        fs::create_dir(&root).unwrap();
        let mut form = ProjectForm::default();
        form.drop_path(&root);
        form.set_template(Template::Collect);
        form.refresh();
        assert_eq!(form.preview().unwrap().unwrap().scene(), "scenes/Main.json");
        let request = form.submit(form.press().unwrap()).unwrap();
        assert!(fs::read_dir(&root).unwrap().next().is_none());
        let mut state = EditorState::default();
        request.open_clean(&mut state).unwrap();
        assert_eq!(state.current_scene(), Some("scenes/Main.json"));
        let manifest = xgc_store::load_project(&root.join("project.xgc")).unwrap();
        assert!(games.insert(manifest.game_id.clone()));
        let scene = fs::read(root.join("scenes/Main.json")).unwrap();
        let before = state.world().world_data();
        let star = state
            .entities()
            .into_iter()
            .find(|row| row.name == "Star.1")
            .unwrap()
            .id;
        let mut cameras = Cameras::new(&gpu, &state, size);
        let game = cameras.game_frame(&state);
        let edit = cameras.draw(&mut state, &game);
        // 用模板的固定相机和首颗星位置独立求出中心，避免从拾取结果反推测试输入。
        let scale = height as f32 / (14. * 30f32.to_radians().tan());
        let point = [
            width as f32 * 0.5 - 2.8 * scale,
            height as f32 * 0.5 - 1.4 * scale,
        ];
        let offset = (point[1] as usize * width as usize + point[0] as usize) * 4;
        let sample = |bytes: &[u8]| [bytes[offset], bytes[offset + 1], bytes[offset + 2]];
        for frame in [&game, &edit] {
            let [r, g, b] = sample(frame);
            assert!(r > g && g > b, "{width} unlit {r} {g} {b}");
        }
        let (ray, hit) = state
            .with_scene_view(|state, view| {
                let ray = SceneRay::new(&view.orbit, size, [0.; 2], size.map(|n| n as f32), point)
                    .unwrap();
                let hit = ray
                    .hit(state, &mut cameras.renderer, view.flags())
                    .unwrap()
                    .unwrap();
                (ray, hit.entity)
            })
            .unwrap();
        assert_eq!(hit, star);
        assert!(state.reveal_object(Some(hit)));
        assert_eq!(state.selected(), Some(star));
        let home = crate::scratch::Scratch::new();
        let profile =
            xgc_store::UserData::at(&home.0, xgc_store::DataScope::Preview, &manifest.game_id);
        state.play(Default::default()).unwrap();
        let runner = &mut state.play.as_mut().unwrap().runner;
        runner.set_user_data(profile.clone());
        let dt = std::time::Duration::from_secs_f32(runner.fixed_dt());
        let mut input = WindowInput::default();
        input.resize(size);
        input.key(KeyCode::KeyW, true);
        // 飞船经过时机身和尾焰都会遮挡星心。沿同一条射线核对前景，再采样星星。
        for frame in 1..=68 {
            state
                .advance_play_with_io(dt, Some(&mut input), |_, _| {})
                .unwrap();
            if frame == 58 || frame == 68 {
                let surface = ray
                    .hit(&state, &mut cameras.renderer, &Default::default())
                    .unwrap()
                    .unwrap()
                    .entity;
                if frame == 68 {
                    assert_eq!(surface, star);
                }
                let object = state
                    .entities()
                    .into_iter()
                    .find(|e| e.id == surface)
                    .unwrap();
                eprintln!("frame={frame} foreground={}", object.name);
            }
        }
        let play = cameras.game_frame(&state);
        let [r, g, b] = sample(&play);
        assert!(g > r && b > r, "{width} lit {r} {g} {b}");
        let saved = xgc_store::read_save(&profile.root().unwrap(), "collect").unwrap();
        let lit: Vec<_> = saved
            .entities
            .iter()
            .filter(|e| matches!(e.vars.get("lit"), Some(xgc_world::SaveValue::Bool(true))))
            .map(|e| e.id)
            .collect();
        assert_eq!(lit, [star.raw()]);
        state.stop();
        assert_eq!(state.selected(), Some(star));
        assert_eq!(state.world().world_data(), before);
        assert!(!state.is_dirty() && !state.can_undo());
        assert_eq!(fs::read(root.join("scenes/Main.json")).unwrap(), scene);
        assert_eq!(changed(&game, &cameras.game_frame(&state)), 0);
        eprintln!(
            "width={width} height={height} picked={} unlit={:?} lit={:?} saved=1 restored=0",
            star.raw(),
            sample(&game),
            sample(&play)
        );
    }
}
