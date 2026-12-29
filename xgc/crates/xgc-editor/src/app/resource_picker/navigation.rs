//! 文件引用的第一次按下要保留原命中区，双击才能落在同一个资源上。
//! 仅有登记文件的鼠标点击需要等候。键盘、拖放、空槽和内建模型直接处理。
use super::{Binding, EditorApp, EntityId, ResourceAction};
use eframe::egui::{self, Context, Rect};

pub(in crate::app) struct Pending {
    entity: EntityId,
    slot: Binding,
    reference: String,
    revision: u64,
    deadline: f64,
    rect: Rect,
}

impl EditorApp<'_> {
    pub(super) fn click_reference(
        &mut self,
        entity: EntityId,
        slot: Binding,
        rect: Rect,
        deadline: f64,
        now: f64,
        paired: bool,
    ) -> Result<(), String> {
        let Some(raw) = slot.current(&self.state, entity) else {
            return Err("The resource field is no longer available".into());
        };
        let revision = self.state.world().revision();
        // egui 连击次数也计入刚刚点过的其他控件。只按同一字段的两次释放判断。
        if paired
            || self.pending_pick.as_ref().is_some_and(|p| {
                now <= p.deadline
                    && p.entity == entity
                    && p.slot == slot
                    && p.reference == raw
                    && p.revision == revision
            })
        {
            self.pending_pick = None;
            let raw = raw.to_owned();
            self.leave_source();
            self.refresh_assets();
            self.ensure_resources();
            // 资源可在两次点击之间移动。用新索引按 GUID 和搜索目录重新解析，不按文件名猜测。
            let path = self
                .resources
                .as_ref()
                .and_then(|index| index.resolve(slot, &raw))
                .ok_or_else(|| format!("Asset unavailable    {raw}"))?
                .to_owned();
            self.visit_source(path);
        } else {
            self.pending_pick = Some(Pending {
                entity,
                slot,
                reference: raw.to_owned(),
                revision,
                deadline,
                rect,
            });
        }
        Ok(())
    }

    pub(in crate::app) fn finish_reference_click(&mut self, ctx: &Context) {
        let Some(pick) = self.pending_pick.take() else {
            return;
        };
        if self.prompt.is_some()
            || self.state.is_playing()
            || self.state.inspected() != Some(pick.entity)
            || self.state.world().revision() != pick.revision
            || pick.slot.current(&self.state, pick.entity) != Some(pick.reference.as_str())
            || ctx.input(|i| {
                i.pointer.any_pressed()
                    && !i
                        .pointer
                        .interact_pos()
                        .is_some_and(|p| pick.rect.contains(p))
                    || i.raw_scroll_delta != egui::Vec2::ZERO
                    || i.events.iter().any(|e| {
                        matches!(
                            e,
                            egui::Event::Key { pressed: true, .. }
                                | egui::Event::WindowFocused(false)
                        )
                    })
            })
        {
            return;
        }
        let remaining = pick.deadline - ctx.input(|i| i.time);
        if remaining > 0. || ctx.input(|i| i.pointer.primary_down()) {
            if remaining > 0. {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(remaining));
            }
            self.pending_pick = Some(pick);
        } else {
            if let Err(error) = self.resource_action(pick.entity, pick.slot, ResourceAction::Pick) {
                self.status = Some(error);
            }
            // 单击判定在停靠区绘制后到期。静止窗口也必须立即显示新页签或错误。
            ctx.request_repaint();
        }
    }
}
