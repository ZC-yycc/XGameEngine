//! egui 的连击计数包含此前点过的其他控件。工作区只把同一目标上的连续两次主键释放视作双击。
use eframe::egui::{self, Context, Id, Pos2, Response};

#[derive(Clone, Copy)]
struct Hit {
    target: Id,
    pos: Pos2,
    time: f64,
}

#[derive(Clone, Copy, Default)]
struct Clicks {
    previous: Option<Hit>,
    current: Option<Hit>,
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
    // 点击没有双击动作的普通按钮也要断开连击。重复排版不能再次推进。
    if ctx.input(|i| i.pointer.primary_clicked()) && ctx.output(|o| o.num_completed_passes == 0) {
        ctx.data_mut(|data| {
            let clicks = data.get_temp_mut_or_default::<Clicks>(Id::NULL);
            clicks.previous = clicks.current.take();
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
        let twice = paired
            || clicks.previous.is_some_and(|hit| {
                hit.target == target
                    && time - hit.time <= delay
                    && hit.pos.distance(pos) <= distance
            });
        clicks.current = (!twice).then_some(Hit { target, pos, time });
        twice
    })
}
