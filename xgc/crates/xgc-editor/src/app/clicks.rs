//! egui 的连击计数包含此前点过的其他控件。工作区只把同一目标上的连续两次主键释放视作双击。
use eframe::egui::{self, Context, Id, Pos2, Response};

use crate::workspace_input::{ButtonChange, Clicks, Drag, Keyboard, Shortcuts};
use std::sync::Arc;

pub(super) fn interrupted(i: &egui::InputState) -> bool {
    !i.focused
        || i.viewport().close_requested()
        || i.raw
            .events
            .iter()
            .any(|e| matches!(e, egui::Event::WindowFocused(false)))
}

pub(super) fn shortcuts(ctx: &Context) -> Shortcuts {
    let game = super::game::Game::keyboard_focus(ctx);
    // menu_button 使用前景区域，普通弹出框的打开标记不涵盖这些菜单。
    let overlay = ctx.memory(|m| {
        m.any_popup_open()
            || m.layer_ids()
                .any(|layer| layer.order == egui::Order::Foreground && m.areas().is_visible(&layer))
    });
    let (interrupted, pressing) = ctx.input(|i| {
        (
            interrupted(i),
            i.pointer.primary_down() || i.pointer.primary_pressed() || i.pointer.primary_released(),
        )
    });
    Keyboard {
        interrupted,
        pointer_busy: pressing
            || ctx.dragged_id().is_some()
            || ctx.drag_stopped_id().is_some()
            || egui::DragAndDrop::has_any_payload(ctx),
        overlay,
        game,
        text: !game && ctx.wants_keyboard_input(),
    }
    .shortcuts()
}

pub(super) fn drag(i: &egui::InputState) -> Drag {
    use egui::{Event, PointerButton};
    let cancel = interrupted(i)
        || i.raw.events.iter().any(|e| {
            matches!(
                e,
                Event::Key {
                    key: egui::Key::Escape,
                    pressed: true,
                    ..
                }
            )
        });
    let buttons = i.raw.events.iter().filter_map(|e| match e {
        Event::PointerButton {
            button: PointerButton::Primary,
            pressed: false,
            pos,
            ..
        } => Some(ButtonChange::PrimaryUp((*pos).into())),
        Event::PointerButton { .. } => Some(ButtonChange::Other),
        _ => None,
    });
    Drag::resolve(cancel, i.pointer.primary_down(), buttons)
}

pub(super) struct Target<T> {
    pub item: Arc<T>,
    pub point: Pos2,
    pub released: bool,
}

/// 悬停仅负责预览。实际松键时重新核对可交互区与遮挡，成功才取走一次载荷。
pub(super) fn drop_target<T: Send + Sync + 'static>(response: &Response) -> Option<Target<T>> {
    use egui::DragAndDrop;
    let ctx = &response.ctx;
    if !response.enabled() || !DragAndDrop::has_payload_of_type::<T>(ctx) {
        return None;
    }
    match ctx.input(drag) {
        Drag::Cancel => None,
        Drag::Held => Some(Target {
            item: response.dnd_hover_payload::<T>()?,
            point: ctx.pointer_hover_pos()?,
            released: false,
        }),
        Drag::Release(pos) => {
            let point = Pos2::from(pos);
            if !response.interact_rect.contains(point)
                || ctx.layer_id_at(point) != Some(response.layer_id)
            {
                return None;
            }
            Some(Target {
                item: DragAndDrop::take_payload(ctx)?,
                point,
                released: true,
            })
        }
    }
}

/// 拖动捕获在第一笔松键处结束。点击按该帧最后一次主键释放命中，忽略后续悬停。
pub(super) fn releases(
    i: &egui::InputState,
) -> impl DoubleEndedIterator<Item = (Pos2, egui::Modifiers)> + '_ {
    i.raw.events.iter().filter_map(|event| match event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers,
        } => Some((*pos, *modifiers)),
        _ => None,
    })
}

pub(super) fn release(i: &egui::InputState) -> Option<Pos2> {
    releases(i).next_back().map(|(pos, _)| pos)
}

pub(super) fn begin(ctx: &Context) {
    if ctx.input(interrupted) {
        // 在任何接收区运行前取消，失焦后重新按下才能发起下一次操作。
        ctx.data_mut(|data| data.remove::<Clicks>(Id::NULL));
        egui::DragAndDrop::clear_payload(ctx);
        ctx.stop_dragging();
        return;
    }
    if egui::DragAndDrop::has_any_payload(ctx) && ctx.input(drag) == Drag::Cancel {
        egui::DragAndDrop::clear_payload(ctx);
        ctx.stop_dragging();
    }
    // 点击没有双击动作的普通按钮也要断开连击。重复排版不能再次推进。
    if ctx.input(|i| i.pointer.primary_clicked()) && ctx.output(|o| o.num_completed_passes == 0) {
        ctx.data_mut(|data| {
            let clicks = data.get_temp_mut_or_default::<Clicks>(Id::NULL);
            clicks.advance();
        });
    }
}

pub(super) fn twice(response: &Response, item: impl std::hash::Hash) -> bool {
    if !response.clicked_by(egui::PointerButton::Primary) {
        return false;
    }
    let Some(pos) = response.ctx.input(release) else {
        return false;
    };
    let ctx = &response.ctx;
    let (delay, distance) = ctx.options(|o| {
        (
            o.input_options.max_double_click_delay,
            o.input_options.max_click_dist,
        )
    });
    let target = response.id.with(item);
    let (time, paired) = ctx.input(|i| {
        // 慢帧可能一次收到两组事件。只接受两次都落在当前控件同一小块区域内的释放。
        let mut releases = releases(i).rev();
        let paired = releases.nth(1).is_some_and(|(p, _)| {
            response.interact_rect.contains(p) && pos.distance(p) <= distance
        });
        (i.time, paired)
    });
    ctx.data_mut(|data| {
        let clicks = data.get_temp_mut_or_default::<Clicks>(Id::NULL);
        clicks.twice(target.value(), pos.into(), time, paired, delay, distance)
    })
}
