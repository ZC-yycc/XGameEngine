//! 显卡读回与交互测试走正式面板的选择、排版、合成与输入路径。
use super::*;
use crate::workspace::{Place, Side};
use xgc_ui::{input::MouseButton as Button, layout::Pixels, native::ViewInput};
use xgc_world::{UiElement, UiInteraction, UiLayout, World};

impl Snapshot<'_> {
    fn open_game(&mut self, split: bool) {
        let game = self.workspace.primary(Kind::Game);
        if split {
            let scene = self.workspace.primary(Kind::Scene);
            self.workspace
                .place(game, Place::Split(scene, Side::Right))
                .unwrap();
        } else {
            self.workspace.show(game).unwrap();
        }
        self.dock
            .sync(
                &mut self.tree,
                &mut self.workspace,
                &mut |s, h| self.fonts.measure(s, h),
                |_, _| true,
            )
            .unwrap();
        self.rgba().unwrap();
    }
    fn tools(&self) -> &super::super::game_display::Tools {
        self.workspace
            .state(self.workspace.primary(Kind::Game))
            .game
            .as_ref()
            .unwrap()
    }
    pub(super) fn click(&mut self, rect: Pixels) {
        let p = std::array::from_fn(|i| (rect.min[i] + rect.max[i]) as f32 / 2.);
        self.tree.press(Button::Left, p);
        self.tree.release(Button::Left, p, 1., None);
        self.tree.finish_input_batch(None);
        self.doc
            .input(&mut self.tree, &self.dock, &mut self.workspace, self.fonts)
            .unwrap();
    }
    pub(super) fn choose(&mut self, id: Id, index: usize) {
        self.click(self.tree.geometry(id).unwrap().visible);
        self.click(self.tree.menu_layout().unwrap().row(index).unwrap());
        self.rgba().unwrap();
    }
    pub(super) fn game_pixels(&self) -> Vec<u8> {
        let image = self.doc.game.texture.as_ref().unwrap();
        let [w, h] = image.size();
        assert_eq!([w, h], self.doc.game_size());
        self.doc
            .gpu
            .read_texture_rgba8(image.texture(), w, h)
            .unwrap()
    }
    pub(super) fn inspect_pixels(&mut self) {
        self.choose(self.tools().zoom, 4);
        self.click(self.tree.geometry(self.tools().safe).unwrap().visible);
        self.rgba().unwrap();
        assert!(self
            .tree
            .get::<xgc_ui::Label>(self.tools().status)
            .unwrap()
            .text
            .contains("5% inset"));
        assert_eq!(
            self.doc.game.placement.as_ref().unwrap().image[2..],
            [1280., 720.]
        );
    }
}

#[test]
#[ignore = "需要显卡与 XGC_RIDGE 指定的独立工程副本"]
fn game_display_ridge_checks_texture_and_guides_at_three_widths() {
    let project = PathBuf::from(std::env::var_os("XGC_RIDGE").unwrap());
    let mut gpu = GpuContext::headless().unwrap();
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    let fonts = fonts::install(fonts::Sources::WithSystem).unwrap();
    for size in [[1280, 720], [1440, 900], [1920, 1080]] {
        let state = EditorState::load(&project, false).unwrap();
        let before = state.world().world_data();
        let mut frame = Snapshot::new(state, gpu, &fonts, size).unwrap();
        let selection = frame.doc.state.selected();
        let orbit = frame.doc.state.scene_view().unwrap().orbit.view(size);
        frame.open_game(false);
        let original = frame.game_pixels();
        frame.inspect_pixels();
        assert_eq!(
            frame
                .tree
                .get::<xgc_ui::Label>(frame.tools().status)
                .unwrap()
                .text,
            "6 outside  5% inset  1152×648"
        );
        assert!(original == frame.game_pixels(), "检查线写入了游戏纹理");
        frame.choose(frame.tools().zoom, 0);
        let safe = frame.rgba().unwrap();
        let canvas = frame.tree.geometry(frame.tools().canvas).unwrap().visible;
        let legend = frame.tree.geometry(frame.tools().status).unwrap().visible;
        assert!(legend.max[1] <= canvas.min[1]);
        let label = &frame
            .tree
            .get::<xgc_ui::Label>(frame.tools().status)
            .unwrap()
            .text;
        let (_, scale, theme) = frame.tree.view_metrics().unwrap();
        // 按正式绘制的左右内边距、下拉箭头和开关轨道检查完整文字。
        let fits = |id, text: &str, extra: f64| {
            let width = fonts.measure(text, theme.font_size * scale)[0];
            let required = (width + (2. * theme.text_padding + extra) * scale).ceil();
            let available = frame.tree.geometry(id).unwrap().visible.size()[0];
            assert!(
                required <= f64::from(available),
                "width={} {text:?} needs {required}, available={available}",
                size[0]
            );
            (required, available)
        };
        let (required, available) = fits(frame.tools().status, label, 0.);
        for id in [frame.tools().size, frame.tools().zoom] {
            for caption in &frame.tree.get::<xgc_ui::Choice>(id).unwrap().items {
                fits(id, caption, 18.);
            }
        }
        let toggle = frame.tools().safe;
        let caption = &frame.tree.get::<xgc_ui::Toggle>(toggle).unwrap().label;
        fits(toggle, caption, 30. + theme.text_padding);
        frame.click(frame.tree.geometry(frame.tools().safe).unwrap().visible);
        let clear = frame.rgba().unwrap();
        assert!(original == frame.game_pixels());
        let row = |p: u32| p as usize * size[0] as usize * 4;
        let changed = (canvas.min[1]..canvas.max[1])
            .map(|y| {
                let start = row(y) + canvas.min[0] as usize * 4;
                let end = row(y) + canvas.max[0] as usize * 4;
                safe[start..end]
                    .chunks_exact(4)
                    .zip(clear[start..end].chunks_exact(4))
                    .filter(|(a, b)| a != b)
                    .count()
            })
            .sum::<usize>();
        assert!(changed > 1000);
        frame.choose(frame.tools().size, 7);
        assert_eq!(frame.doc.game_size(), [720, 1560]);
        assert_eq!(frame.game_pixels().len(), 720 * 1560 * 4);
        frame.choose(frame.tools().size, 0);
        assert!(original == frame.game_pixels());
        assert_eq!(frame.doc.state.world().world_data(), before);
        assert_eq!(frame.doc.state.selected(), selection);
        assert_eq!(
            frame.doc.state.scene_view().unwrap().orbit.view(size),
            orbit
        );
        assert!(
            !frame.doc.state.is_dirty()
                && !frame.doc.state.can_undo()
                && !frame.doc.state.is_playing()
        );
        eprintln!(
            "ridge width={} changed={changed} outside=6 portrait=720x1560 restored=true legend={required}/{available}",
            size[0]
        );
        gpu = frame.doc.gpu;
    }
}

#[test]
#[ignore = "需要显卡，核对目标纹理、裁剪和实际 HUD 命中"]
fn game_display_zoom_handles_clipped_controls_without_leaking_to_scene() {
    use super::super::game_input::Route;
    use std::time::Duration;
    let gpu = GpuContext::headless().unwrap();
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    let fonts = fonts::install(fonts::Sources::WithSystem).unwrap();
    let mut world = World::new();
    let target = world.spawn((
        UiElement {
            kind: "button".into(),
            interactable: true,
            anchor_min: [0.4, 0.5],
            anchor_max: [0.4, 0.5],
            offset_min: [-30., -20.],
            offset_max: [30., 20.],
            background: [0.05, 0.66, 0.23, 1.],
            text: "Test".into(),
            ..Default::default()
        },
        UiLayout::default(),
        UiInteraction::default(),
    ));
    let id = world.entity(target).unwrap();
    let mut f = Snapshot::new(EditorState::new(world), gpu, &fonts, [1440, 900]).unwrap();
    let orbit = f.doc.state.scene_view().unwrap().orbit.view([800, 600]);
    f.open_game(true);
    let canvas = f.tools().canvas;
    f.doc.control(Control::PlayStop).unwrap();
    f.rgba().unwrap();
    let now = Instant::now();
    f.doc.update(now, &mut f.bar.feedback);
    let dt = Duration::from_secs_f32(1. / 60.);
    let mut steps = 0;
    for (idx, resolution) in [(6, [720, 1280]), (0, [1280, 720])] {
        f.choose(f.tools().size, idx);
        assert_eq!(f.doc.game_size(), resolution);
        for pixels in [false, true] {
            if pixels {
                f.choose(f.tools().zoom, 5);
                let p = f.doc.game.placement.as_ref().unwrap();
                let [x, y, w, h] = p.visible;
                let center = [x + w / 2., y + h / 2.];
                let moved = [center[0] + resolution[0] as f32 * 0.2, center[1]];
                for event in [
                    ViewInput::Button(Button::Middle, true, Some(center)),
                    ViewInput::Move(Some(moved)),
                    ViewInput::Button(Button::Middle, false, Some(moved)),
                ] {
                    assert!(f.doc.game.navigate(&f.tree, canvas, event));
                }
                f.rgba().unwrap();
            }
            let p = f.doc.game.placement.as_ref().unwrap();
            let [x, y, w, h] = p.image;
            let point = [x + 0.4 * w, y + h / 2.];
            let scene = f.scene_area();
            let outside = if pixels {
                [scene.min[0] as f32 + 5., scene.min[1] as f32 + 5.]
            } else {
                let area = f.tree.geometry(canvas).unwrap().visible;
                [area.min[0] as f32 + 1., area.min[1] as f32 + 1.]
            };
            assert!(p.pixel(outside).is_none());
            let input = &mut f.doc.playback.input;
            let press = |down, at| ViewInput::Button(Button::Left, down, Some(at));
            assert_eq!(
                input.route(MAIN, &mut f.tree, Some(p), press(true, outside)),
                Route::Pass
            );
            assert_eq!(input.owner, None);
            for down in [true, false] {
                assert_eq!(
                    input.route(MAIN, &mut f.tree, Some(p), press(down, point)),
                    Route::Consumed
                );
            }
            steps += 1;
            f.doc.update(now + dt * steps, &mut f.bar.feedback);
            let world = f.doc.state.world();
            let hit = world.get::<UiInteraction>(world.key(id).unwrap()).unwrap();
            assert!(
                hit.clicked,
                "size={resolution:?} pixels={pixels} at={point:?}"
            );
            assert_eq!(f.doc.state.play_log.step, u64::from(steps));
            eprintln!("hud size={resolution:?} pixels={pixels} step={steps} clicked=true");
            f.choose(f.tools().zoom, 0);
        }
    }
    f.doc.control(Control::PlayStop).unwrap();
    assert_eq!(
        f.doc.state.scene_view().unwrap().orbit.view([800, 600]),
        orbit
    );
}
