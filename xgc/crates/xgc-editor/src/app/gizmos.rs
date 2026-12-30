//! 可选项由当前工程组件目录与实际绘制入口相交得到。灯光属于全局环境，不生成假实体。
use super::{egui, theme::*, EditorApp};
use egui::{RichText, Ui};
use xgc_reflect::Component;
use xgc_world::{
    AudioListener, AudioSource, Camera, CharacterController, LodGroup, MeshRenderer,
    ParticleEmitter, PhysicsBody, Slope,
};

mod draw;
mod edges;

#[derive(Clone, Copy)]
struct Mark {
    icon: bool,
    guide: bool,
}

impl Default for Mark {
    fn default() -> Self {
        Self {
            icon: true,
            guide: false,
        }
    }
}

pub(super) struct Gizmos {
    query: String,
    icons: bool,
    size: f32,
    fade: bool,
    distance: f32,
    pub handles: bool,
    pub tint: bool,
    outline: bool,
    wire: bool,
    mesh: Mark,
    camera: Mark,
    audio: Mark,
    listener: Mark,
    body: Mark,
    character: Mark,
    slope: Mark,
    particles: Mark,
    lights: Mark,
    lod: Mark,
}

impl Default for Gizmos {
    fn default() -> Self {
        // 打开图标时优先标出没有可见几何的对象。密集网格和碰撞体按需开启。
        let opt_in = Mark {
            icon: false,
            guide: false,
        };
        Self {
            query: String::new(),
            icons: false,
            size: 19.,
            fade: false,
            distance: 30.,
            handles: true,
            tint: true,
            outline: false,
            wire: false,
            mesh: opt_in,
            camera: Mark {
                icon: true,
                guide: true,
            },
            audio: Mark::default(),
            listener: Mark::default(),
            body: opt_in,
            character: opt_in,
            slope: opt_in,
            particles: Mark::default(),
            lights: Mark::default(),
            lod: opt_in,
        }
    }
}

impl Gizmos {
    pub(super) fn frustum(&mut self) -> &mut bool {
        &mut self.camera.guide
    }

    pub(super) fn show_frustum(&self) -> bool {
        self.camera.guide
    }

    fn display(&mut self, ui: &mut Ui, selected_collider: &mut bool) {
        ui.horizontal(|ui| {
            ui.strong("Scene overlays");
            if ui.button("Reset Gizmos").clicked() {
                *self = Self::default();
                *selected_collider = false;
            }
        });
        ui.separator();
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.icons, "Scene Icons");
            ui.add(
                egui::Slider::new(&mut self.size, 12.0..=36.0)
                    .suffix(" px")
                    .step_by(1.),
            );
        });
        ui.horizontal_wrapped(|ui| {
            ui.checkbox(&mut self.fade, "Fade Icons");
            ui.add_enabled(
                self.fade,
                egui::Slider::new(&mut self.distance, 1.0..=500.0)
                    .logarithmic(true)
                    .suffix(" m"),
            )
            .on_hover_text("Icons fade over the last half of this distance from the Scene camera");
        });
        ui.separator();
        egui::Grid::new("overlay-controls")
            .num_columns(2)
            .spacing([12., 4.])
            .show(ui, |ui| {
                ui.checkbox(&mut self.handles, "Handles")
                    .on_hover_text("Show transform handles while editing");
                ui.checkbox(selected_collider, "Selected Collider")
                    .on_hover_text("Show selected colliders in Scene and active pairs when paused");
                ui.end_row();
                ui.checkbox(&mut self.tint, "Selection Tint")
                    .on_hover_text("Apply selection color in Lit mode");
                ui.checkbox(&mut self.outline, "Selection Outline")
                    .on_hover_text("Trace silhouette and open edges through occluders");
                ui.end_row();
                ui.checkbox(&mut self.wire, "Selection Wire").on_hover_text(
                    "Draw triangle edges of the selected branch, including back faces",
                );
                ui.end_row();
            });
    }

    fn entry(&mut self, id: u32) -> Option<(&mut Mark, Option<&'static str>)> {
        let colliders = Some(
            "Show all shapes of this type in Edit mode. For paused contacts use Selected Collider.",
        );
        let audio = Some(
            "Spatial gain at 50% and 25% of source volume, with a line to the active listener",
        );
        let level = Some("Show the LOD level selected by Scene distance and quality settings");
        Some(match id {
            x if x == Camera::ID.0 => (&mut self.camera, Some("Show the camera preview frustum")),
            x if x == AudioSource::ID.0 => (&mut self.audio, audio),
            x if x == AudioListener::ID.0 => (&mut self.listener, None),
            x if x == MeshRenderer::ID.0 => (&mut self.mesh, None),
            x if x == ParticleEmitter::ID.0 => (&mut self.particles, None),
            x if x == PhysicsBody::ID.0 => (&mut self.body, colliders),
            x if x == CharacterController::ID.0 => (&mut self.character, colliders),
            x if x == Slope::ID.0 => (&mut self.slope, colliders),
            x if x == LodGroup::ID.0 => (&mut self.lod, level),
            _ => return None,
        })
    }
    fn row(ui: &mut Ui, name: &str, entry: Option<(&mut Mark, Option<&str>)>) -> bool {
        let mut enable_icons = false;
        ui.horizontal(|ui| {
            let name_width = (ui.available_width() - 143.).clamp(90., 240.);
            ui.allocate_ui(egui::vec2(name_width, 22.), |ui| {
                ui.set_width(name_width);
                let color = if entry.is_some() { INK } else { MUTED };
                ui.add(egui::Label::new(RichText::new(name).color(color)).truncate())
                    .on_hover_text(name);
            });
            if let Some((mark, guide)) = entry {
                if ui
                    .checkbox(&mut mark.icon, "Icon")
                    .on_hover_text(format!("Show icons for {name}"))
                    .changed()
                {
                    enable_icons = mark.icon;
                }
                if let Some(hint) = guide {
                    ui.checkbox(&mut mark.guide, "Guide").on_hover_text(hint);
                }
            } else {
                ui.colored_label(MUTED, "No drawing")
                    .on_hover_text("Registered without a Scene drawing function");
            }
        });
        enable_icons
    }
    fn types(&mut self, ui: &mut Ui, state: &crate::EditorState) {
        ui.horizontal(|ui| {
            let width = (ui.available_width() - 64.).max(110.);
            ui.allocate_ui(egui::vec2(width, 24.), |ui| {
                ui.set_width(width);
                search(ui, &mut self.query, "Search components");
            });
            if ui.button("Clear").clicked() {
                self.query.clear();
            }
        });
        ui.separator();
        let filter = self.query.trim().to_lowercase();
        let mut types = state.component_registry().schema().types;
        types.retain(|ty| ty.name.to_lowercase().contains(&filter));
        types.sort_by_cached_key(|ty| (self.entry(ty.id).is_none(), ty.name.clone()));
        let lights = "Scene Lights".to_lowercase().contains(&filter);
        if !lights && types.is_empty() {
            ui.colored_label(MUTED, "No matching types");
            return;
        }
        egui::ScrollArea::vertical()
            .id_salt("drawers")
            .auto_shrink([false, true])
            .show(ui, |ui| {
                if lights {
                    self.icons |= Self::row(
                        ui,
                        "Scene Lights",
                        Some((
                            &mut self.lights,
                            Some(
                                "Point light range and directional light rays at the world origin",
                            ),
                        )),
                    );
                }
                for ty in types {
                    let enable = ui
                        .push_id(ty.id, |ui| Self::row(ui, &ty.name, self.entry(ty.id)))
                        .inner;
                    self.icons |= enable;
                }
            });
    }
}
impl EditorApp<'_> {
    pub(super) fn gizmos_panel(&mut self, ui: &mut Ui) {
        if ui.available_width() >= 776. {
            let height = ui.available_height();
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(
                    egui::vec2(363., height),
                    egui::Layout::top_down(egui::Align::Min),
                    |ui| {
                        egui::ScrollArea::vertical()
                            .id_salt("general")
                            .show(ui, |ui| self.gizmos.display(ui, &mut self.show_collision));
                    },
                );
                ui.separator();
                ui.vertical(|ui| self.gizmos.types(ui, &self.state));
            });
        } else {
            egui::ScrollArea::vertical()
                .id_salt("general")
                .max_height((ui.available_height() - 130.).max(70.))
                .show(ui, |ui| self.gizmos.display(ui, &mut self.show_collision));
            ui.separator();
            self.gizmos.types(ui, &self.state);
        }
    }
}
