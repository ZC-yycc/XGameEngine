//! 事件表属于实体的 Animator，导入模型只提供定位用的时间尺。
//! 提交前再核对场景、实体代次、模型和整份事件表，避免把草稿套到新选择上。
use super::{egui, Animator, EditorState, EntityId, MeshRenderer, Ui, ACTIVE, GOLD, MUTED};
use xgc_base::EntityKey;
use xgc_world::{AnimEvent, Component};

pub(super) struct Draft {
    pub(super) target: EntityId,
    key: EntityKey,
    scene: Option<String>,
    model: String,
    original: Vec<AnimEvent>,
    index: Option<usize>,
    event: AnimEvent,
    clip: String,
    duration: f32,
    error: bool,
}

impl Draft {
    pub(super) fn start(
        source: &super::Source,
        key: EntityKey,
        animator: &Animator,
        index: Option<usize>,
        clip: (String, f32),
    ) -> Self {
        Self {
            target: source.id,
            key,
            scene: source.scene.clone(),
            model: source.model.clone(),
            original: animator.events.clone(),
            index,
            event: index.map_or_else(
                || AnimEvent::new("", source.editor.time),
                |i| animator.events[i].clone(),
            ),
            clip: clip.0,
            duration: clip.1,
            error: false,
        }
    }

    fn check<'a>(&self, state: &'a EditorState) -> Result<(EntityKey, &'a Animator), &'static str> {
        if state.is_playing() {
            return Err("Stop Play to edit this event.");
        }
        if self.scene.as_deref() != state.current_scene() {
            return Err("Return to the original scene to apply this draft.");
        }
        let world = state.world();
        let key = world
            .key(self.target)
            .ok_or("Object missing. Restore it or cancel.")?;
        if world
            .get::<MeshRenderer>(key)
            .is_none_or(|m| m.model != self.model)
        {
            return Err("The object or model changed. Restore the original or cancel.");
        }
        let a = world
            .get::<Animator>(key)
            .ok_or("Restore the Animator or cancel.")?;
        if self.original != a.events {
            return Err("Events changed. Restore the original events or cancel this draft.");
        }
        Ok((key, a))
    }

    /// 只有用户取消或写入事务成功时才允许销毁草稿。
    pub(super) fn draw(&mut self, ui: &mut Ui, state: &mut EditorState) -> bool {
        let mut discard = false;
        let mut remove = false;
        let mut submit = false;
        let selected = state.selected() == Some(self.target);
        let check = self.check(state);
        let ready = check.is_ok_and(|(key, _)| key == self.key) && selected;
        let mut select = false;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("Animator event   #{}", self.target.raw()));
            ui.colored_label(MUTED, format!("{}   {:.3} s", self.clip, self.duration));
            if !selected && check.is_ok() {
                select = ui.button("Return to Object").clicked();
            }
        });
        ui.label("Events apply to this Animator across clips.");
        ui.horizontal_wrapped(|ui| {
            ui.add(
                egui::TextEdit::singleline(&mut self.event.name)
                    .hint_text("Event name")
                    .desired_width(172.),
            );
            ui.add(
                egui::DragValue::new(&mut self.event.time)
                    .range(0. ..=self.duration)
                    .clamp_existing_to_range(false)
                    .speed(0.005)
                    .fixed_decimals(4)
                    .suffix(" s"),
            );
        });
        let valid_name = !self.event.name.trim().is_empty();
        let valid_time = (0. ..=self.duration).contains(&self.event.time);
        let duplicate = self
            .original
            .iter()
            .enumerate()
            .any(|(i, e)| Some(i) != self.index && *e == self.event);
        let changed = self.index.is_none_or(|i| self.event != self.original[i]);
        ui.horizontal_wrapped(|ui| {
            submit = ui
                .add_enabled(
                    ready && valid_name && valid_time && !duplicate && changed,
                    egui::Button::new("Apply Event").fill(ACTIVE),
                )
                .clicked();
            discard = ui.button("Cancel Event").clicked();
            if self.index.is_some() {
                remove = ui
                    .add_enabled(ready, egui::Button::new("Delete Event"))
                    .clicked();
            }
        });
        let message = if let Err(msg) = check {
            Some(msg)
        } else if !selected {
            Some("Selection changed. Return to the original object to apply.")
        } else if let Some((key, _)) = check.ok().filter(|(key, _)| *key != self.key) {
            // 撤销也可能重建实体。必须先显式确认，不能用同一次点击同时提交。
            if ui.button("Reconnect Draft").clicked() {
                self.key = key;
                ui.ctx().request_repaint();
            }
            Some("Object rebuilt. Verify the selected object before reconnecting.")
        } else if duplicate {
            Some("This name and time already exist.")
        } else if !valid_time {
            Some("Enter a time within the preview clip.")
        } else if !valid_name {
            Some("Enter an event name.")
        } else if self.error {
            Some("Cannot apply this event. Review the target and retry.")
        } else {
            None
        };
        if let Some(msg) = message {
            ui.colored_label(GOLD, msg);
        }
        if let Ok((_, a)) = check {
            if !a.autoplay || a.speed == 0. {
                ui.colored_label(GOLD, "Animator is not advancing. Check autoplay and speed.");
            } else if state
                .world()
                .get::<xgc_world::AnimationState>(self.key)
                .is_some_and(|m| !m.machine.is_empty())
            {
                ui.colored_label(MUTED, "Playback uses the active state's clip duration.");
            } else if a.duration <= 0. || self.event.time > a.duration {
                ui.colored_label(
                    GOLD,
                    "Outside the bound duration. Check the clip or state machine.",
                );
            }
        }
        if select {
            state.select(Some(self.target));
        }
        if ready && (submit || remove) {
            if let Ok((_, checked)) = self.check(state) {
                let mut next = checked.clone();
                match self.index {
                    None => next.events.push(self.event.clone()),
                    Some(i) if remove => {
                        next.events.remove(i);
                    }
                    Some(i) => next.events[i] = self.event.clone(),
                }
                let value = next.get_field("events").expect("内建动画事件字段");
                if state
                    .edit_field(self.target, Animator::ID.0, "events", value)
                    .is_ok()
                {
                    return true;
                }
                self.error = true;
            }
        }
        discard
    }
}

pub(super) enum Request {
    Add,
    Edit(usize),
}

pub(super) fn buttons(ui: &mut Ui, animator: &Animator, selected: &mut usize) -> Option<Request> {
    let mut request = None;
    if ui
        .small_button("Add Event")
        .on_hover_text("Add an Animator event at the preview cursor")
        .clicked()
    {
        request = Some(Request::Add);
    }
    let list = &animator.events;
    if !list.is_empty() {
        *selected = (*selected).min(list.len() - 1);
        let title = |i: usize| format!("{}   {}   {:.3} s", i + 1, list[i].name, list[i].time);
        egui::ComboBox::from_id_salt("anim-events")
            .width(175.)
            .truncate()
            .selected_text(title(*selected))
            .show_ui(ui, |ui| {
                for i in 0..list.len() {
                    ui.selectable_value(selected, i, title(i));
                }
            });
        if ui.small_button("Edit Event").clicked() {
            request = Some(Request::Edit(*selected));
        }
    }
    request
}
