//! 比较游戏相机的两次静态取景，按需回读。检查不占用游戏相机，不触发世界更新。
use super::{description, egui, light_slots, LightSlot, Ui, GOLD, MUTED};
use crate::app::{camera_preview::checked_view, EditorApp};
use eframe::wgpu;
use egui::{pos2, vec2, Color32, Pos2, Rect, TextureHandle};
use xgc_base::EntityId;
use xgc_world::{Camera, SceneEnvironment, World};

const W: usize = 512;
const H: usize = 288;
const SIZE: [u32; 2] = [W as u32, H as u32];

#[derive(Default)]
pub(super) struct Check {
    highlight: bool,
    camera: Option<EntityId>,
    area: Option<Rect>,
    pair: Option<Result<Pair, &'static str>>,
}

struct Pair {
    camera: EntityId,
    revision: u64,
    pictures: [TextureHandle; 3],
    // 二维前缀和，拖动选区只读四个位置，不重新渲染或回读。
    sums: Vec<u32>,
}

fn exclude(
    env: &SceneEnvironment,
    slots: &[Option<LightSlot>],
    selected: usize,
) -> SceneEnvironment {
    let mut masked = env.clone();
    // 关闭被测灯不应把候补灯带入画面，也不能让其他灯接替原来的阴影。
    for (i, (l, slot)) in masked.lights.iter_mut().zip(slots).enumerate() {
        if i == selected || slot.is_none() {
            l.intensity = 0.;
        }
        l.casts_shadow = slot.as_ref().is_some_and(|s| s.shadow);
    }
    masked
}

fn differences(a: &[u8], b: &[u8]) -> (Vec<u32>, Vec<u8>) {
    let mut mask = Vec::with_capacity(W * H * 4);
    let mut sums = vec![0; (W + 1) * (H + 1)];
    for y in 0..H {
        let mut row = 0;
        for x in 0..W {
            let i = (y * W + x) * 4;
            let changed = a[i..i + 4] != b[i..i + 4];
            row += u32::from(changed);
            mask.extend_from_slice(if changed {
                &[255, 182, 53, 255]
            } else {
                &[25, 29, 34, 255]
            });
            let p = (y + 1) * (W + 1) + x + 1;
            sums[p] = sums[p - (W + 1)] + row;
        }
    }
    (sums, mask)
}

fn count(sums: &[u32], area: Option<Rect>) -> (u32, usize) {
    let r = area.unwrap_or(Rect::from_min_max(Pos2::ZERO, pos2(W as f32, H as f32)));
    let x = r.left() as usize;
    let y = r.top() as usize;
    let w = r.right().ceil() as usize;
    let h = r.bottom().ceil() as usize;
    let get = |x: usize, y: usize| sums[y * (W + 1) + x];
    (
        get(w, h) + get(x, y) - get(w, y) - get(x, h),
        (w - x) * (h - y),
    )
}

fn capture(
    app: &EditorApp<'_>,
    ui: &Ui,
    id: EntityId,
    index: usize,
    slots: &[Option<LightSlot>],
) -> Result<Pair, &'static str> {
    let source = app.state.world();
    let camera = checked_view(source, id, SIZE)?;
    let gpu = &app
        .viewport
        .as_ref()
        .ok_or("Scene viewport unavailable. Restore the viewport and retry.")?
        .context;
    let mut world = source.empty_with_same_components();
    world
        .restore_world_data(&source.world_data())
        .map_err(|_| "Could not copy the scene.")?;
    let target = gpu.device().create_texture(&wgpu::TextureDescriptor {
        label: Some("xgc-light-check"),
        size: wgpu::Extent3d {
            width: SIZE[0],
            height: SIZE[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut renderer = app.project_renderer(gpu);
    let mut read = |world: &World| {
        renderer.reset_taa_history();
        renderer
            .render_view(gpu, world, xgc_render::SceneView::new(&target, camera))
            .map_err(|_| "Could not render camera.")?;
        gpu.read_texture_rgba8(&target, SIZE[0], SIZE[1])
            .map_err(|_| "Pixel readback failed.")
    };
    let before = read(&world)?;
    world.set_environment(exclude(source.environment(), slots, index));
    let after = read(&world)?;
    let (sums, mask) = differences(&before, &after);
    let pictures = [before, after, mask].map(|bytes| {
        ui.ctx().load_texture(
            "light-check",
            egui::ColorImage::from_rgba_unmultiplied([W, H], &bytes),
            egui::TextureOptions::LINEAR,
        )
    });
    Ok(Pair {
        camera: id,
        revision: source.revision(),
        pictures,
        sums,
    })
}

impl EditorApp<'_> {
    pub(in crate::app::windows) fn lighting_panel(&mut self, ui: &mut Ui) {
        let Some(mut check) = self.windows.lighting.check.take() else {
            self.windows.lighting.draw(ui, &mut self.state);
            return;
        };
        if check.draw(self, ui) {
            self.windows.lighting.check = Some(check);
        } else {
            ui.ctx().request_repaint();
        }
    }
}
impl Check {
    fn draw(&mut self, app: &mut EditorApp<'_>, ui: &mut Ui) -> bool {
        let world = app.state.world();
        let active = world.active_camera().map(|c| c.0);
        let mut close = false;
        ui.horizontal_wrapped(|ui| {
            close = ui.button("Back to Lights").clicked();
            ui.strong("Camera Check");
            if !app.state.is_playing() {
                let previous = self.camera;
                let game = active.map_or_else(
                    || "No game camera".into(),
                    |id| format!("Game camera   #{id}"),
                );
                let name = self
                    .camera
                    .map_or_else(|| game.clone(), |id| format!("Camera #{id}"));
                egui::ComboBox::from_id_salt("check-camera")
                    .selected_text(name)
                    .width(155.)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.camera, None, game);
                        for (id, k) in world.entity_keys() {
                            if world.get::<Camera>(k).is_some() {
                                ui.selectable_value(
                                    &mut self.camera,
                                    Some(id),
                                    format!("#{id}   {}", app.state.entity_row(id, k).name),
                                );
                            }
                        }
                    });
                let changed = self.camera != previous;
                if ui.button("Capture Again").clicked() || changed {
                    self.pair = None;
                }
                if changed {
                    self.area = None;
                }
            }
        });
        if close {
            return false;
        }
        if app.state.is_playing() {
            self.pair = None;
            ui.colored_label(MUTED, "Stop Play to check lighting.");
            return true;
        }
        let Some(id) = self.camera.or(active) else {
            ui.colored_label(GOLD, "Choose a camera or add one to the scene.");
            self.pair = None;
            return true;
        };
        let env = world.environment();
        let panel = &mut app.windows.lighting;
        if panel.source.as_deref() != Some(env) {
            self.pair = None;
            ui.colored_label(GOLD, "Lighting changed. Go back and select a light.");
            return true;
        }
        if env.lights.is_empty() {
            ui.colored_label(MUTED, "No lights in this scene.");
            return true;
        }
        let slots = light_slots(env);
        let start = panel.selected;
        let i = &mut panel.selected;
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(*i > 0, egui::Button::new("Previous Light"))
                .clicked()
            {
                *i -= 1;
            }
            if ui
                .add_enabled(*i + 1 < env.lights.len(), egui::Button::new("Next Light"))
                .clicked()
            {
                *i += 1;
            }
            let light = |i: usize| {
                format!(
                    "#{}   {}   {}",
                    i + 1,
                    env.lights[i].name,
                    description(&env.lights[i], slots[i].as_ref())
                )
            };
            egui::ComboBox::from_id_salt("check-light")
                .selected_text(light(*i))
                .width(212.)
                .show_ui(ui, |ui| {
                    for n in 0..env.lights.len() {
                        ui.selectable_value(i, n, light(n));
                    }
                });
            if ui
                .add_enabled(self.area.is_some(), egui::Button::new("Reset Area"))
                .clicked()
            {
                self.area = None;
            }
        });
        let selected = *i;
        if start != selected {
            self.pair = None;
        }
        let pair = self
            .pair
            .get_or_insert_with(|| capture(app, ui, id, selected, &slots));
        let pair = match pair {
            Ok(p) => p,
            Err(e) => {
                ui.colored_label(GOLD, *e);
                return true;
            }
        };
        if pair.camera != id || pair.revision != world.revision() {
            ui.colored_label(GOLD, "Scene changed. Capture again.");
            return true;
        }
        let (changed, total) = count(&pair.sums, self.area);
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Changed   {changed} / {total} px"));
            ui.checkbox(&mut self.highlight, "Highlight Changes");
            ui.colored_label(MUTED, "Drag to measure an area.")
                .on_hover_text(
                    "512 × 288   No HUD. No other light takes over the light or shadow slot.",
                );
        });
        let narrow = ui.available_width() < 730.;
        let rows = if narrow { 2. } else { 1. };
        let max_width =
            ((ui.available_height() / rows - 24.).max(90.) * W as f32 / H as f32).min(W as f32);
        egui::ScrollArea::vertical()
            .id_salt("camera-pair")
            .show(ui, |ui| {
                let beside = self.highlight
                    && !narrow
                    && ui.available_width() >= max_width * 3. + ui.spacing().item_spacing.x * 2.;
                let mut show = |ui: &mut Ui, n: usize| {
                    if n == 0 {
                        ui.label("Scene lighting");
                    } else if n == 2 {
                        ui.label("Changed pixels");
                    } else {
                        ui.label(format!("Without light #{}", selected + 1));
                    }
                    let w = ui.available_width().min(max_width);
                    region(ui, &pair.pictures[n], w, &mut self.area);
                };
                let second = if self.highlight && !beside { 2 } else { 1 };
                if narrow {
                    show(ui, 0);
                    show(ui, second);
                } else {
                    let w =
                        max_width.min((ui.available_width() - ui.spacing().item_spacing.x) / 2.);
                    ui.horizontal_top(|ui| {
                        for n in [Some(0), Some(second), beside.then_some(2)]
                            .into_iter()
                            .flatten()
                        {
                            ui.vertical(|ui| {
                                ui.set_width(w);
                                show(ui, n);
                            });
                        }
                    });
                }
            });
        true
    }
}

fn region(ui: &mut Ui, picture: &TextureHandle, w: f32, area: &mut Option<Rect>) {
    let size = vec2(w, w * H as f32 / W as f32);
    // 列布局有额外留白。像素与鼠标都以实际画出的矩形为准。
    let (id, space) = ui.allocate_space(size);
    let rect = Rect::from_min_size(space.min, size);
    ui.painter().image(
        picture.id(),
        rect,
        Rect::from_min_max(Pos2::ZERO, pos2(1., 1.)),
        Color32::WHITE,
    );
    let response = ui
        .interact(rect, id, egui::Sense::click_and_drag())
        .on_hover_cursor(egui::CursorIcon::Crosshair);
    let pixels = Rect::from_min_size(Pos2::ZERO, vec2(W as f32, H as f32));
    let project = egui::emath::RectTransform::from_to(pixels, rect);
    use crate::app::clicks::{plot_gesture, PlotPhase};
    let mut outline = *area;
    if let Some(hit) = plot_gesture(&response) {
        if matches!(hit.phase, PlotPhase::Drag | PlotPhase::Release) {
            let local = |p| pixels.clamp(project.inverse().transform_pos(p));
            let selection = Rect::from_two_pos(local(hit.origin), local(hit.pos));
            if selection.width() >= 1. && selection.height() >= 1. {
                outline = Some(selection);
                if hit.phase == PlotPhase::Release {
                    *area = outline;
                }
                ui.ctx().request_repaint();
            }
        }
    }
    if let Some(rect) = outline {
        let box_rect = project.transform_rect(rect);
        ui.painter().rect_stroke(box_rect, 0., (3., Color32::BLACK));
        ui.painter().rect_stroke(box_rect, 0., (1., GOLD));
    }
}

#[test]
fn light_check_pixel_area_counts_whole_pixels_on_all_edges() {
    let a = vec![0u8; W * H * 4];
    let mut b = a.clone();
    b[0..4].fill(1);
    b[W * H * 4 - 1] = 1;
    let (sums, mask) = differences(&a, &b);
    assert_eq!(mask.chunks_exact(4).filter(|px| px[0] == 255).count(), 2);
    assert_eq!(count(&sums, None), (2, W * H));
    assert_eq!(
        count(
            &sums,
            Some(Rect::from_min_max(pos2(1., 0.), pos2(512., 288.)))
        ),
        (1, 511 * 288)
    );
    assert_eq!(
        count(
            &sums,
            Some(Rect::from_min_max(pos2(0.1, 0.1), pos2(1.1, 2.)))
        ),
        (1, 4)
    );
}
