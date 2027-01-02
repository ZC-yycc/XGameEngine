//! UI07 显卡机验收。只读当前工程，在实窗逐组变更两张真实视口纹理。
#[path = "ui_composite/checks.rs"]
mod checks;

use std::{path::PathBuf, time::Instant};
use xgc_asset::localization::GameText;
use xgc_editor::{
    hud_ops,
    native::{self, capture, Viewport},
    EditorState,
};
use xgc_render::{GpuContext, Renderer, ViewTargets};
use xgc_ui::{
    draw::{Color, DrawList, Icon, Painter},
    layout::Pixels,
    native::{Application, Event, Frame, PhysicalSize, Window, WindowEvent, Windows},
};

const SIZE: [u32; 2] = [664, 232];
const VIEW: [u32; 2] = [320, 180];
const ORIGINS: [[u32; 2]; 2] = [[8, 44], [336, 44]];
const HALF: [u32; 2] = [160, 90];
const LARGE: [u32; 2] = [480, 270];
const CASES: [[[u32; 2]; 2]; 6] = [
    [VIEW, VIEW],
    [HALF, VIEW],
    [HALF, LARGE],
    [LARGE, HALF],
    [VIEW, HALF],
    [VIEW, VIEW],
];
const FRAMES: usize = 24;
const SHOTS: usize = 8;

fn box_at(min: [u32; 2], size: [u32; 2]) -> Pixels {
    Pixels {
        min,
        max: [min[0] + size[0], min[1] + size[1]],
    }
}

struct CameraPair {
    scene: Viewport,
    game: Viewport,
}
impl CameraPair {
    fn ordered(&self, swap: bool) -> [&Viewport; 2] {
        if swap {
            [&self.game, &self.scene]
        } else {
            [&self.scene, &self.game]
        }
    }
    fn list(&self, swap: bool) -> DrawList<'_> {
        let mut list = DrawList::new(SIZE);
        list.rect(box_at([0, 0], SIZE), Color::rgb(28, 31, 37));
        list.rect(box_at([0, 0], [SIZE[0], 36]), Color::rgb(43, 47, 55));
        for (i, icon) in [Icon::Cube, Icon::Camera].into_iter().enumerate() {
            let slot = if swap { 1 - i } else { i };
            list.icon(
                box_at([ORIGINS[slot][0] + 4, 8], [20, 20]),
                icon,
                Color::rgb(213, 220, 231),
            );
        }
        list.line([332., 40.], [332., 228.], 1., Color::rgb(68, 73, 80));
        for (i, view) in self.ordered(swap).into_iter().enumerate() {
            let rect = box_at(ORIGINS[i], VIEW);
            list.clipped(rect, |list| list.viewport(rect, view.image()));
        }
        list
    }
}

struct Resources {
    gpu: GpuContext,
    painter: Painter,
    renderer: Renderer,
    targets: ViewTargets,
    text: GameText,
    pair: Option<CameraPair>,
    snapshot: Option<wgpu::Texture>,
}

impl Resources {
    fn prepare(&mut self, state: &mut EditorState, step: usize) -> Result<(), String> {
        let [scene, game] = CASES[step];
        let gpu = &self.gpu;
        let painter = &self.painter;
        if step == 3 {
            // 释放整对后立即重建，并交换前一组的尺寸。
            self.pair = None;
            self.targets = ViewTargets::default();
        }
        if let Some(pair) = &mut self.pair {
            assert_eq!(
                pair.scene.resize(gpu, painter, scene)?,
                scene != CASES[step - 1][0]
            );
            assert_eq!(
                pair.game.resize(gpu, painter, game)?,
                game != CASES[step - 1][1]
            );
        } else {
            self.pair = Some(CameraPair {
                scene: Viewport::new(gpu, painter, scene)?,
                game: Viewport::new(gpu, painter, game)?,
            });
        }
        let pair = self.pair.as_mut().unwrap();
        assert!(pair.scene.resize(gpu, painter, [0, 16]).is_err());
        assert_eq!(pair.scene.size(), scene);
        let (play, edit) = state
            .with_scene_view(|state, view| {
                let edit = view.scene_frame(state, &mut self.renderer, pair.scene.target())?;
                self.renderer.render_preview(
                    gpu,
                    pair.game.texture(),
                    state.world(),
                    &self.text,
                    &mut self.targets,
                    Some(edit),
                )
            })
            .ok_or("Missing scene camera.")?
            .map_err(|e| e.to_string())?;
        let edit = edit.ok_or("Missing scene pass.")?;
        assert!(play.draws > 0 && edit.draws > 0);
        println!(
            "case={step} swap={} scene_draws={} game_draws={}",
            step % 2 != 0,
            edit.draws,
            play.draws
        );
        Ok(())
    }

    fn copy_window(&mut self, frame: &mut Frame<'_>) -> Result<(), String> {
        if !frame.target.usage().contains(wgpu::TextureUsages::COPY_SRC) {
            return Err("This surface cannot be read back.".into());
        }
        let target = self.gpu.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("ui-window-check"),
            size: frame.target.size(),
            dimension: wgpu::TextureDimension::D2,
            format: frame.target.format(),
            usage: wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
            mip_level_count: 1,
            sample_count: 1,
            view_formats: &[],
        });
        frame.encoder.copy_texture_to_texture(
            frame.target.as_image_copy(),
            target.as_image_copy(),
            frame.target.size(),
        );
        self.snapshot = Some(target);
        Ok(())
    }

    fn compare(&mut self, step: usize) -> Result<(), String> {
        let texture = self.snapshot.take().ok_or("Missing window capture.")?;
        let pixels = self
            .gpu
            .read_texture_rgba8(&texture, SIZE[0], SIZE[1])
            .map_err(|e| e.to_string())?;
        let pair = self.pair.as_ref().unwrap();
        let swap = step % 2 != 0;
        let (offscreen, stats) = capture(&self.gpu, &mut self.painter, &pair.list(swap))?;
        let mismatch = pixels
            .chunks_exact(4)
            .zip(offscreen.chunks_exact(4))
            .filter(|(a, b)| a != b)
            .count();
        assert_eq!(pixels.len(), offscreen.len());
        println!(
            "surface={:?} offscreen=Rgba8UnormSrgb pixels={} mismatch={mismatch} stats={stats:?}",
            texture.format(),
            pixels.len() / 4
        );
        assert_eq!(mismatch, 0);
        checks::validate(&self.gpu, pair.ordered(swap), &pixels)?;
        if let Some(dir) = std::env::var_os("XGC_WINDOWS_OUTPUT") {
            std::fs::write(PathBuf::from(dir).join(format!("pair-{step}.rgba")), pixels)
                .map_err(|e| e.to_string())?;
        }
        Ok(())
    }
}

struct Probe {
    state: EditorState,
    data: Option<Resources>,
    step: usize,
    start: Option<Instant>,
    record_ns: Vec<u128>,
}
impl Application for Probe {
    type Message = ();
    fn event(&mut self, windows: &mut Windows<'_, ()>, event: Event<()>) -> Result<(), String> {
        match event {
            Event::Started => {
                windows.open(
                    Window::default_attributes()
                        .with_active(false)
                        .with_resizable(false)
                        .with_title("XGC Viewport Test")
                        .with_inner_size(PhysicalSize::new(SIZE[0], SIZE[1])),
                )?;
                let gpu = native::scene_gpu(windows.graphics().unwrap());
                println!("adapter={:?}", gpu.adapter_info());
                assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
                let mut painter = Painter::new(gpu.device());
                checks::color(&gpu, &mut painter)?;
                self.data = Some(Resources {
                    renderer: native::viewport_renderer(&self.state, &gpu),
                    targets: ViewTargets::default(),
                    text: hud_ops::load_text(&self.state, xgc_host::Language::English)?,
                    gpu,
                    painter,
                    pair: None,
                    snapshot: None,
                });
                let sender = windows.sender();
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_secs(90));
                    let _ = sender.send(());
                });
            }
            Event::Message(()) => return Err("The viewport test timed out.".into()),
            Event::Window(_, WindowEvent::CloseRequested | WindowEvent::Destroyed) => {
                return Err("The viewport test was interrupted.".into())
            }
            Event::Presented(key) => {
                let data = self.data.as_mut().unwrap();
                if self.step < CASES.len() {
                    data.compare(self.step)?;
                }
                self.step += 1;
                if self.step == CASES.len() {
                    let _ = data.gpu.device().poll(wgpu::Maintain::Wait);
                    self.start = Some(Instant::now());
                }
                if self.step < CASES.len() + FRAMES {
                    windows.redraw(key);
                } else {
                    let _ = data.gpu.device().poll(wgpu::Maintain::Wait);
                    let wall = self.start.unwrap().elapsed().as_nanos();
                    assert_eq!(self.record_ns.len(), FRAMES);
                    assert!(data.snapshot.is_none());
                    println!(
                        "display frames={FRAMES} wall_ns={wall} record_ns={:?}",
                        self.record_ns
                    );
                    let pair = data.pair.as_ref().unwrap();
                    let mut samples = Vec::new();
                    let mut bytes = 0;
                    for _ in 0..SHOTS {
                        let start = Instant::now();
                        let (rgba, _) = capture(&data.gpu, &mut data.painter, &pair.list(true))?;
                        samples.push(start.elapsed().as_nanos());
                        bytes += rgba.len();
                    }
                    assert_eq!(bytes, SHOTS * SIZE[0] as usize * SIZE[1] as usize * 4);
                    println!("capture frames={SHOTS} bytes={bytes} capture_ns={samples:?}");
                    windows.close(key);
                }
            }
            _ => {}
        }
        Ok(())
    }

    fn draw(&mut self, mut frame: Frame<'_>) -> Result<(), String> {
        let data = self.data.as_mut().unwrap();
        if self.step == 0 {
            println!(
                "request={:?} latency={}",
                frame.configuration.present_mode, frame.configuration.desired_maximum_frame_latency
            );
        }
        let verifying = self.step < CASES.len();
        if verifying {
            data.prepare(&mut self.state, self.step)?;
        }
        let start = Instant::now();
        let list = data
            .pair
            .as_ref()
            .unwrap()
            .list(!verifying || self.step % 2 != 0);
        let stats = frame.paint(&mut data.painter, &list)?;
        assert_eq!((stats.batches, stats.image_batches), (3, 2));
        if verifying {
            data.copy_window(&mut frame)?;
        } else {
            self.record_ns.push(start.elapsed().as_nanos());
        }
        Ok(())
    }
}
fn main() -> Result<(), String> {
    let root = std::env::var_os("XGC_SAVE_PROJECT")
        .ok_or("Set XGC_SAVE_PROJECT to a prepared project copy.")?;
    let state = EditorState::open_snapshot(PathBuf::from(root))?;
    assert_eq!(state.current_scene(), Some("scenes/showcase.json"));
    let before = state.world().world_data();
    let mut probe = Probe {
        state,
        data: None,
        step: 0,
        start: None,
        record_ns: Vec::new(),
    };
    native::run(&mut probe)?;
    assert_eq!(probe.step, CASES.len() + FRAMES);
    assert_eq!(before, probe.state.world().world_data());
    assert!(!probe.state.is_dirty() && !probe.state.can_undo() && !probe.state.can_redo());
    println!("unchanged_world=true history=empty");
    Ok(())
}
