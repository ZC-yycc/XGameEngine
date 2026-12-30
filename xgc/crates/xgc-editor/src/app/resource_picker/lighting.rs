//! 两个固定尺寸的原生渲染目标只在首次打开材质时分配。连续换候选复用独立世界，
//! 不让高亮、游戏时间或观察相机的历史帧进入材质对照。
use super::{egui, vec2, EditorApp, EditorState, Picker, Preview, Tab, Ui, FIELD, GOLD, MUTED};
use eframe::{egui_wgpu, wgpu};
use xgc_base::EntityId;
use xgc_render::{GpuContext, MaterialAsset, Renderer};
use xgc_world::{GlobalTransform, Material, MeshRenderer, World};

mod scene;

const SIZE: [u32; 2] = [384, 240];

type Image = (wgpu::Texture, egui::TextureId);
pub(in crate::app) struct Targets {
    pub(in crate::app) sphere: Image,
    pub(in crate::app) mesh: Image,
    pub(in crate::app) scene: Option<[Image; 2]>,
    session: Option<Box<Session>>,
}
pub(in crate::app) struct Comparison {
    scene: Option<Result<scene::Capture, &'static str>>,
    sphere: Result<egui::TextureId, &'static str>,
    mesh: Option<Result<egui::TextureId, &'static str>>,
}

struct Subject {
    model: String,
    material: Material,
    transform: GlobalTransform,
}

impl Subject {
    fn target(state: &EditorState, id: EntityId) -> Result<Self, &'static str> {
        let w = state.world();
        let key = w.key(id).ok_or("Target removed")?;
        let model = w
            .primary_model(key)
            .filter(|s| !s.is_empty())
            .ok_or("No primary mesh")?;
        let mut transform = *w.get::<GlobalTransform>(key).ok_or("No world transform")?;
        transform.position = [0.; 3];
        if transform.scale.iter().any(|s| !s.is_finite() || *s == 0.)
            || transform.rotation.iter().any(|s| !s.is_finite())
        {
            return Err("Invalid mesh transform");
        }
        Ok(Self {
            model: model.into(),
            material: w.get::<Material>(key).ok_or("Material removed")?.clone(),
            transform,
        })
    }
}

struct Session {
    renderer: Renderer,
    world: World,
}
struct Studio<'a> {
    gpu: &'a GpuContext,
    renderer: &'a mut Renderer,
    world: &'a mut World,
    path: &'a str,
    candidate: &'a MaterialAsset,
}
impl Studio<'_> {
    fn paint(&mut self, dst: &Image, subject: Subject) -> Result<egui::TextureId, &'static str> {
        let mut material = subject.material;
        material.asset = self.path.into();
        let key = self.world.spawn((
            subject.transform,
            MeshRenderer {
                model: subject.model,
            },
            material,
        ));
        self.renderer.reset_taa_history();
        let result = self.render(dst);
        // 结构变更使上一幅的静态绘制列表失效。不能把两个新世界的相同版本号当成缓存命中。
        self.world.despawn(key);
        result
    }

    fn render(&mut self, dst: &Image) -> Result<egui::TextureId, &'static str> {
        let stats = self
            .renderer
            .render_shot(self.gpu, &dst.0, self.world, &Default::default())
            .map_err(|_| "Cannot render mesh")?;
        let id = self.world.entity_keys().next().unwrap().0;
        if stats.draws == 0
            || self
                .renderer
                .resident_view_model(self.world, id, None)
                .is_none()
        {
            return Err("Mesh unavailable");
        }
        if self.renderer.meshes().cached_material(self.path) != Some(self.candidate) {
            return Err("Material changed. Refresh.");
        }
        Ok(dst.1)
    }
}

impl EditorApp<'_> {
    pub(in crate::app) fn release_material_renderer(&mut self) {
        if let Some(targets) = &mut self.material_targets {
            targets.session = None;
        }
    }

    pub(in crate::app) fn prepare_material_preview(&mut self, painter: &mut egui_wgpu::Renderer) {
        if self.immersive || !self.windows.visible(Tab::Resources) {
            return;
        }
        let Some(picker) = self.windows.picker.as_deref() else {
            return;
        };
        if picker.lit.is_some() {
            self.capture_material_scene(painter);
            return;
        }
        let (Some(Ok(Preview::Material(candidate))), Some(path), Some(view)) =
            (&picker.preview, picker.path.as_deref(), &self.viewport)
        else {
            return;
        };
        let gpu = &view.context;
        // 渲染器只在同一工程的连续预览中复用。文件可能在两次选择之间被重写，
        // 缓存与当前解析出的材质不同就重建，不能把旧值当成刚选中的文件。
        let reuse = self
            .material_targets
            .as_ref()
            .and_then(|t| t.session.as_ref())
            .is_some_and(|s| {
                s.renderer
                    .meshes()
                    .cached_material(path)
                    .is_none_or(|old| old == candidate)
            });
        let fresh = (!reuse).then(|| {
            Box::new(Session {
                renderer: self.project_renderer(gpu),
                world: World::new(),
            })
        });
        let outputs = self.material_targets.get_or_insert_with(|| Targets {
            sphere: Self::viewport_texture(gpu, painter, SIZE),
            mesh: Self::viewport_texture(gpu, painter, SIZE),
            scene: None,
            session: None,
        });
        if fresh.is_some() {
            outputs.session = fresh;
        }
        let session = outputs.session.as_mut().unwrap();
        let mut studio = Studio {
            gpu,
            renderer: &mut session.renderer,
            world: &mut session.world,
            path,
            candidate,
        };
        let sphere = studio.paint(
            &outputs.sphere,
            Subject {
                model: "builtin://sphere".into(),
                material: Material::default(),
                transform: GlobalTransform::default(),
            },
        );
        let mesh = picker.target.entity().map(|id| {
            Subject::target(&self.state, id).and_then(|target| studio.paint(&outputs.mesh, target))
        });
        self.windows.picker.as_mut().unwrap().lit = Some(Comparison {
            sphere,
            mesh,
            scene: None,
        });
        self.capture_material_scene(painter);
    }
}

impl Picker {
    pub(super) fn material_preview(&mut self, ui: &mut Ui, state: &EditorState) {
        if self.material_mode(ui, state) {
            return;
        }
        let Some(Ok(Preview::Material(asset))) = &self.preview else {
            return;
        };
        let target = self.target.entity();
        let shared = self.lit.as_ref().map(|l| l.sphere);
        if shared.is_none() {
            ui.ctx().request_repaint();
        }
        let sample = |ui: &mut Ui| {
            let title = "Shared sphere";
            image(ui, title, shared, asset.base_color);
            ui.label(format!("Metallic {:.2}", asset.metallic));
            ui.label(format!("Roughness {:.2}", asset.roughness));
        };
        if let Some(id) = target {
            ui.columns(2, |cols| {
                sample(&mut cols[0]);
                let target = state.material(id);
                let valid = self
                    .binding
                    .as_ref()
                    .is_some_and(|b| b.current(state, self.slot, id));
                let result = if valid {
                    self.lit.as_ref().and_then(|l| l.mesh)
                } else {
                    Some(Err("Reopen material field"))
                };
                let color = target
                    .map(|m| std::array::from_fn(|i| asset.base_color[i] * m.base_color[i]))
                    .unwrap_or(asset.base_color);
                let ui = &mut cols[1];
                image(ui, &format!("Target #{id}"), result, color);
                if let Some(t) = target.filter(|_| valid) {
                    for (name, value, local, flag) in [
                        ("Metallic", asset.metallic, t.metallic, t.metallic_override),
                        (
                            "Roughness",
                            asset.roughness,
                            t.roughness,
                            t.roughness_override,
                        ),
                    ] {
                        if flag {
                            ui.colored_label(GOLD, format!("Entity override {local:.2}"))
                                .on_hover_text(format!("{name} from entity #{id}"));
                        } else {
                            ui.colored_label(MUTED, format!("Shared {name} {value:.2}"));
                        }
                    }
                }
            });
        } else {
            ui.allocate_ui(vec2(ui.available_width().min(290.), 220.), |ui| {
                ui.set_max_width(ui.available_width().min(290.));
                sample(ui);
            });
        }
    }
}

// 保留标题与参数的高度。滚动时使用裁剪区域高度，不让图片跟着滚动量改变尺寸。
fn image_width(ui: &Ui, max: f32, rows: usize) -> f32 {
    let row = ui.text_style_height(&egui::TextStyle::Body) + ui.spacing().item_spacing.y;
    let height = (ui.clip_rect().height() - row * rows as f32 - 17.).max(82.);
    ui.available_width()
        .min(max)
        .min(height * SIZE[0] as f32 / SIZE[1] as f32)
}

fn image(
    ui: &mut Ui,
    title: &str,
    result: Option<Result<egui::TextureId, &str>>,
    [r, g, b, a]: [f32; 4],
) {
    ui.horizontal(|ui| {
        let (swatch, response) = ui.allocate_exact_size(vec2(16., 16.), egui::Sense::hover());
        ui.painter()
            .rect_filled(swatch, 2., egui::Rgba::from_rgba_unmultiplied(r, g, b, a));
        response.on_hover_text(format!(
            "Base color factor    {r:.2}  {g:.2}  {b:.2}  {a:.2}"
        ));
        ui.strong(title);
    });
    let width = image_width(ui, 320., 7);
    let (rect, response) = ui.allocate_exact_size(
        vec2(width, width * SIZE[1] as f32 / SIZE[0] as f32),
        egui::Sense::hover(),
    );
    match result {
        Some(Ok(id)) => {
            ui.painter().image(
                id,
                rect,
                egui::Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)),
                egui::Color32::WHITE,
            );
            response.on_hover_text(
                "Default lighting and project quality. Target uses its primary mesh at rest.",
            );
        }
        _ => {
            ui.painter().rect_filled(rect, 2., FIELD);
            ui.painter().text(
                rect.center(),
                egui::Align2::CENTER_CENTER,
                result.and_then(Result::err).unwrap_or("Rendering…"),
                egui::FontId::proportional(13.),
                MUTED,
            );
        }
    }
}
