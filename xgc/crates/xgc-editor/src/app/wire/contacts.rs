//! 调试接触时只读当前播放副本，停止后不保留任何物理句柄。
use super::super::{egui, theme::*, EditorApp, EntityId};
use xgc_sim::CollisionSample;
use xgc_world::{CharacterController, PhysicsBody, Slope};

impl EditorApp<'_> {
    pub(in crate::app) fn can_inspect_collider(&self, entity: EntityId) -> bool {
        let world = self.state.world();
        world.key(entity).is_some_and(|key| {
            world.has::<PhysicsBody>(key)
                || world.has::<CharacterController>(key)
                || world.has::<Slope>(key)
        })
    }

    pub(super) fn paused_sample(&self, entity: EntityId) -> Result<CollisionSample, &'static str> {
        let session = self
            .state
            .play
            .as_ref()
            .filter(|p| p.paused)
            .ok_or("Pause to inspect collisions")?;
        if !session.scene_stepped {
            return Err("Step to sample collisions");
        }
        session
            .runner
            .collision_sample(entity)
            .ok_or("No collider in the last physics step")
    }

    pub(in crate::app) fn contact_panel(&mut self, ui: &mut egui::Ui, entity: EntityId) {
        if !self.state.is_paused() || !self.show_collision || !self.can_inspect_collider(entity) {
            return;
        }
        let sample = match self.paused_sample(entity) {
            Ok(s) => s,
            Err(message) => {
                ui.colored_label(MUTED, message);
                return;
            }
        };
        let trigger = sample.collider.sensor;
        let overlaps = sample
            .peers
            .iter()
            .filter(|(_, p)| trigger || p.sensor)
            .count();
        egui::Frame::none()
            .fill(FIELD)
            .rounding(3.)
            .inner_margin(6.)
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    let (kind, color) = if trigger {
                        ("Trigger", GOLD)
                    } else {
                        ("Solid", GREEN)
                    };
                    icon(ui, Icon::Cube, color);
                    ui.colored_label(color, kind);
                    ui.colored_label(MUTED, format!("Physics step {}", self.state.play_log.step));
                });
                ui.horizontal_wrapped(|ui| {
                    ui.label(format!("Overlaps  {overlaps}"))
                        .on_hover_text("Active trigger pairs, including character sensors");
                    if !trigger {
                        ui.separator();
                        ui.label(format!("Contacts  {}", sample.peers.len() - overlaps))
                            .on_hover_text(
                                "Active solver contacts. Character ground probes are separate.",
                            );
                    }
                });
                if !sample.peers.is_empty() {
                    ui.separator();
                    let mut target = None;
                    egui::ScrollArea::vertical()
                        .id_salt(("contacts", entity))
                        .max_height(102.)
                        .show(ui, |ui| {
                            for (id, other) in &sample.peers {
                                let Some(key) = self.state.world().key(*id) else {
                                    continue;
                                };
                                ui.horizontal(|ui| {
                                    let (color, kind) = if other.sensor {
                                        (GOLD, "Trigger")
                                    } else {
                                        (GREEN, "Solid")
                                    };
                                    if ui
                                        .button(format!("Select #{id}"))
                                        .on_hover_text("Select this object in Hierarchy")
                                        .clicked()
                                    {
                                        target = Some(*id);
                                    }
                                    let name = self.state.entity_row(*id, key).name;
                                    ui.add(
                                        egui::Label::new(egui::RichText::new(&name).color(color))
                                            .truncate(),
                                    )
                                    .on_hover_text(format!("{kind}  {name}"));
                                });
                            }
                        });
                    if let Some(id) = target {
                        self.show_tree();
                        self.reveal_object(id);
                        ui.ctx().request_repaint();
                    }
                }
            });
    }
}
