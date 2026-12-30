//! 根据场景的监听者和声源做独立试听。拖动距离不改实体位置，不写历史。
use super::{db, egui, EditorApp, Tab, Ui, BLUE, FIELD, GOLD, GREEN, INK, LABELS, MUTED};
use crate::{
    resource_ops::{Binding, Preview as Resource},
    EditorState,
};
use egui::{pos2, vec2, Align2, FontId, Rect, Sense, Stroke};
use xgc_base::EntityId;
use xgc_host::ClipPlayer;
use xgc_sim::{audio_distance, BusMonitor, SpatialAudition};
use xgc_world::{audio_volume, AudioMixer, AudioSource};

#[derive(PartialEq)]
struct Target {
    scene: Option<String>,
    id: EntityId,
    source: AudioSource,
    mix: AudioMixer,
    position: [f32; 3],
    listener: Option<[f32; 3]>,
}

impl Target {
    fn selected(state: &EditorState) -> Option<Self> {
        if state.is_playing() {
            return None;
        }
        let world = state.world();
        let id = state.selected()?;
        let k = world.key(id)?;
        Some(Self {
            scene: state.current_scene().map(str::to_owned),
            id,
            source: world.get::<AudioSource>(k)?.clone(),
            mix: world.audio_mixer(),
            position: world.audio_emitter_position(k),
            listener: world.audio_listener_position(),
        })
    }

    fn distance(&self) -> f32 {
        audio_distance(self.position, self.listener.unwrap_or_default())
    }
}

pub(super) struct Preview {
    target: Target,
    at: f32,
    player: Option<ClipPlayer>,
    error: Option<String>,
}

impl Preview {
    pub(super) fn open(state: &EditorState) -> Option<Self> {
        let target = Target::selected(state)?;
        Some(Self {
            at: target.distance(),
            target,
            player: None,
            error: None,
        })
    }
    pub(super) fn current(&self, state: &EditorState) -> bool {
        Target::selected(state).as_ref() == Some(&self.target)
    }
    pub(super) fn stop(&mut self) {
        self.player = None;
    }

    fn start(
        &self,
        app: &mut EditorApp<'_>,
        params: SpatialAudition,
    ) -> Result<ClipPlayer, String> {
        app.ensure_resources();
        let path = app
            .resources
            .as_ref()
            .and_then(|r| r.resolve(Binding::Audio, &self.target.source.clip))
            .ok_or("WAV not found. Check the source binding and refresh Content Browser.")?;
        let Resource::Audio(audio) = app
            .state
            .preview_resource(Binding::Audio, path)
            .map_err(|_| format!("Cannot read WAV. Check {path} and try again."))?
        else {
            return Err("Choose a WAV file.".into());
        };
        xgc_host::play_spatial_clip(audio.clip, params)
            .map_err(|_| "Cannot start audio. Check the output device and try again.".into())
    }

    pub(super) fn draw(&mut self, ui: &mut Ui, app: &mut EditorApp<'_>) -> bool {
        let mut back = false;
        let src = &self.target.source;
        let id = self.target.id;
        let mix = self.target.mix;
        let scene = self.target.distance();
        let bus = src.group();
        let name = app
            .state
            .world()
            .key(id)
            .map(|k| app.state.entity_row(id, k).name)
            .unwrap_or_default();
        ui.horizontal(|ui| {
            back = ui.button("Back to Buses").clicked();
            ui.strong("Distance Preview");
            ui.add(egui::Label::new(format!("#{id} {name}")).truncate());
        });
        if back {
            ui.ctx().request_repaint();
            return false;
        }
        if !scene.is_finite() {
            ui.colored_label(GOLD, "Invalid positions. Check the source and listener.");
            return true;
        }
        if self.player.as_ref().is_some_and(|p| p.is_finished()) {
            self.stop();
        }
        let mut play = false;
        egui::ScrollArea::vertical()
            .id_salt("spatial-audio")
            .show(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Scene distance    {scene:.2}"));
                    ui.colored_label(
                        MUTED,
                        if self.target.listener.is_none() {
                            "Listener at origin"
                        } else {
                            "Scene listener"
                        },
                    );
                    if !self.target.source.spatial {
                        ui.colored_label(GOLD, "Spatial audio off");
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label("Test distance");
                    ui.add(
                        egui::DragValue::new(&mut self.at)
                            .range(0.0..=f32::MAX)
                            .speed(0.05)
                            .fixed_decimals(2),
                    );
                    if ui.button("At Source").clicked() {
                        self.at = 0.;
                    }
                    if ui.button("Use Scene").clicked() {
                        self.at = scene;
                    }
                    if self.player.is_some() {
                        if ui.button("Stop Listening").clicked() {
                            self.stop();
                        }
                    } else {
                        play = ui
                            .add_enabled(
                                !app.windows.visible(Tab::Resources),
                                egui::Button::new("Listen"),
                            )
                            .on_disabled_hover_text("Hide Resource Picker to listen here")
                            .clicked();
                    }
                });
                let params = SpatialAudition::new(&self.target.source, mix, self.at);
                let extent = (scene * 1.25).max(10.);
                let width = ui.available_width().min(950.);
                let height = (ui.available_height() - 65.).clamp(92., 245.);
                let (rect, response) =
                    ui.allocate_exact_size(vec2(width, height), Sense::click_and_drag());
                let plot = rect.shrink2(vec2(28., 18.));
                if response.clicked() || response.dragged() || response.drag_stopped() {
                    if let Some(p) = response.interact_pointer_pos() {
                        self.at = ((p.x - plot.left()) / plot.width()).clamp(0., 1.) * extent;
                    }
                }
                response.on_hover_cursor(egui::CursorIcon::Crosshair);
                plot_curve(ui, rect, plot, &params, scene, self.at, extent);
                let gain = params.gain_at(self.at);
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!(
                        "Source    {:.3}",
                        audio_volume(self.target.source.volume)
                    ));
                    ui.label(format!(
                        "{}    {:.3}",
                        LABELS[BusMonitor::index(bus)],
                        mix.group_volume(bus)
                    ));
                    ui.label(format!("Master    {:.3}", audio_volume(mix.master)));
                    ui.colored_label(GREEN, format!("Output    {gain:.3}"));
                    ui.colored_label(MUTED, format!("{} dB", db(gain)));
                });
                if let Some(player) = &self.player {
                    player.set_distance(self.at);
                    ui.ctx()
                        .request_repaint_after(std::time::Duration::from_millis(30));
                }
                if let Some(message) = &self.error {
                    ui.colored_label(GOLD, message);
                } else {
                    ui.colored_label(
                        MUTED,
                        "Drag the curve to test distance. Scene settings only, before scripts.",
                    );
                }
            });
        if play {
            let params = SpatialAudition::new(&self.target.source, mix, self.at);
            app.source_audition = Default::default();
            self.error = None;
            match self.start(app, params) {
                Ok(player) => self.player = Some(player),
                Err(e) => self.error = Some(e),
            }
            ui.ctx().request_repaint();
        }
        true
    }
}

fn plot_curve(
    ui: &Ui,
    rect: Rect,
    plot: Rect,
    params: &SpatialAudition,
    scene: f32,
    at: f32,
    extent: f32,
) {
    let p = ui.painter_at(rect);
    p.rect_filled(rect, 3., FIELD);
    let y = |gain: f32| plot.bottom() - plot.height() * gain.clamp(0., 1.);
    let x = |d: f32| plot.left() + plot.width() * (d / extent).clamp(0., 1.);
    let label = |x, y, text: String, color| {
        p.text(
            pos2(x, y),
            Align2::CENTER_CENTER,
            text,
            FontId::proportional(12.),
            color,
        )
    };
    for gain in [0., 0.5, 1.] {
        p.hline(
            plot.x_range(),
            y(gain),
            Stroke::new(1., super::super::BORDER),
        );
        label(plot.left() - 14., y(gain), format!("{gain:.1}"), MUTED);
    }
    for t in [0., 0.25, 0.5, 0.75, 1.] {
        let d = t * extent;
        label(x(d), plot.bottom() + 9., format!("{d:.1}"), MUTED);
    }
    let points = (0..=200)
        .map(|i| {
            let d = extent * (i as f32 / 200.).powi(2);
            pos2(x(d), y(params.gain_at(d)))
        })
        .collect();
    p.add(egui::Shape::line(points, Stroke::new(2., BLUE)));
    p.vline(x(scene), plot.y_range(), Stroke::new(1., GOLD));
    label(
        x(scene).clamp(plot.left(), plot.right()),
        plot.top() - 9.,
        "Scene".into(),
        GOLD,
    );
    if at <= extent {
        p.vline(x(at), plot.y_range(), Stroke::new(1., INK));
        p.circle_filled(pos2(x(at), y(params.gain_at(at))), 4., GREEN);
    }
}
