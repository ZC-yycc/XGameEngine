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
    let Some(pos) = response.ctx.input(primary_pos) else {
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
        let mut releases = i.events.iter().rev().filter_map(|e| match e {
            egui::Event::PointerButton {
                button: egui::PointerButton::Primary,
                pressed: false,
                pos,
                ..
            } => Some(*pos),
            _ => None,
        });
        let paired = releases
            .nth(1)
            .is_some_and(|p| response.interact_rect.contains(p) && pos.distance(p) <= distance);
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

// egui 在分发放下动作前按整帧最后的坐标判断控件命中。在主键释放位置结束本帧，
// 将之后的悬停或移出给下一帧。只处理编辑器拖放，不延后按键、失焦、退出等事件。
pub(super) fn drop_input(
    ctx: &Context,
    input: &mut egui::RawInput,
    pending: &mut Option<egui::Event>,
) {
    use egui::{DragAndDrop, Event, PointerButton};
    if let Some(event) = pending.take() {
        if input.focused {
            input.events.insert(0, event);
        }
    }
    if !DragAndDrop::has_any_payload(ctx) {
        return;
    }
    let mut release = None;
    for (i, event) in input.events.iter().enumerate() {
        if let Event::PointerButton {
            button, pressed, ..
        } = event
        {
            if *button == PointerButton::Primary && !pressed && release.is_none() {
                release = Some(i);
            } else {
                // egui 的通用放下动作也响应副键释放。多个键沿交错时取消，禁止猜测写入对象。
                DragAndDrop::clear_payload(ctx);
                ctx.stop_dragging();
                return;
            }
        }
    }
    let Some(at) = release else { return };
    if at + 1 == input.events.len() {
        return;
    }
    let mut i = 0;
    input.events.retain(|event| {
        let defer = i > at && matches!(event, Event::PointerMoved(_) | Event::PointerGone);
        i += 1;
        if defer {
            *pending = Some(event.clone());
        }
        !defer
    });
    if pending.is_some() {
        ctx.request_repaint();
    }
}

pub(super) fn interrupted(input: &egui::InputState) -> bool {
    !input.focused
        || input
            .events
            .iter()
            .any(|event| matches!(event, egui::Event::WindowFocused(false)))
}

// 同帧按下又移出窗口时，egui 会清掉尚未开始的点击与拖动候选。
// 只对确实接收了主键按下的控件保留捕获。失焦和菜单遮挡都不能开始拖动。
fn capture_exit(response: &Response) -> bool {
    let ctx = &response.ctx;
    if response.enabled()
        && response.contains_pointer()
        && ctx.dragged_id().is_none()
        && ctx.input(|i| {
            !interrupted(i)
                && i.pointer.primary_pressed()
                && i.pointer.primary_down()
                && i.pointer.hover_pos().is_none()
                && i.pointer
                    .press_origin()
                    .is_some_and(|p| response.interact_rect.contains(p))
        })
    {
        ctx.set_dragged_id(response.id);
        return true;
    }
    false
}

// 当帧也可继续收到移动事件，作者的点击、框选和写入采用主键松手坐标。
pub(super) fn primary_release(input: &egui::InputState) -> Option<Pos2> {
    input.events.iter().rev().find_map(|event| match event {
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            ..
        } => Some(*pos),
        _ => None,
    })
}

pub(super) fn primary_pos(input: &egui::InputState) -> Option<Pos2> {
    if input.pointer.primary_released() {
        primary_release(input)
    } else {
        input.pointer.interact_pos()
    }
}

// 画布在超过点击阈值那一帧决定是手柄还是选框。提前捕获的按下也只分发一次。
pub(super) fn canvas_drag_started(response: &Response) -> bool {
    let ctx = &response.ctx;
    let id = response.id.with("canvas-press");
    if ctx.input(|i| i.pointer.primary_pressed() || i.pointer.primary_released() || interrupted(i))
    {
        let captured = capture_exit(response);
        ctx.data_mut(|data| {
            if captured {
                data.insert_temp(id, true);
            } else {
                data.remove::<bool>(id);
            }
        });
    }
    if !response.dragged_by(egui::PointerButton::Primary) || ctx.input(interrupted) {
        return false;
    }
    if response.drag_started() {
        return true;
    }
    ctx.input(|i| i.pointer.is_decidedly_dragging() && i.pointer.interact_pos().is_some())
        && ctx.data_mut(|data| data.remove_temp::<bool>(id).unwrap_or_default())
}

pub(super) fn title_drag<T: Send + Sync + 'static>(title: &Response, payload: T) {
    let ctx = &title.ctx;
    capture_exit(title);
    if title.dragged_by(egui::PointerButton::Primary)
        && ctx.input(|i| !interrupted(i) && i.pointer.is_decidedly_dragging())
        && !egui::DragAndDrop::has_any_payload(ctx)
    {
        egui::DragAndDrop::set_payload(ctx, payload);
    }
}

// 图表只响应自身接收的主键手势。松开帧 press_origin 已清空，interact_pos
// 又可能是其后的悬停位置，故在按下时保存起点，释放时读原始按钮事件。
#[derive(Clone, Copy)]
struct PlotPress {
    origin: Pos2,
    last: Pos2,
    shift: bool,
}

#[derive(PartialEq, Eq)]
pub(super) enum PlotPhase {
    Press,
    Click,
    Drag,
    Release,
}

pub(super) struct PlotGesture {
    pub origin: Pos2,
    pub pos: Pos2,
    pub shift: bool,
    pub phase: PlotPhase,
}

pub(super) fn plot_gesture(r: &Response) -> Option<PlotGesture> {
    use egui::{Event, Key, PointerButton::Primary};
    let ctx = &r.ctx;
    let key = r.id.with("plot-press");
    let captured_exit = capture_exit(r);
    let clicked = r.clicked_by(Primary);
    let ended = r.drag_stopped_by(Primary);
    let dragging = r.dragged_by(Primary);
    let down = captured_exit || dragging || r.is_pointer_button_down_on();
    if !down && !clicked && !ended {
        return None;
    }
    let (cancel, press, pos, moved) = ctx.input(|i| {
        let mut cancel = interrupted(i) || i.key_pressed(Key::Escape) || !r.enabled();
        let mut press = None;
        if i.pointer.primary_pressed() || i.pointer.primary_released() || down {
            let mut released = false;
            for event in &i.events {
                if let Event::PointerButton {
                    button,
                    pressed,
                    pos,
                    modifiers,
                } = event
                {
                    if *button != Primary || released || (*pressed && press.is_some()) {
                        cancel = true;
                    } else if *pressed {
                        press = Some(PlotPress {
                            origin: *pos,
                            last: *pos,
                            shift: modifiers.shift,
                        });
                    } else {
                        released = true;
                    }
                }
            }
        }
        (
            cancel,
            press,
            primary_pos(i),
            i.pointer.is_decidedly_dragging(),
        )
    });
    let captured = ctx.data_mut(|data| {
        if cancel || press.is_some() {
            data.remove::<PlotPress>(key);
        }
        if cancel {
            return None;
        }
        let mut capture = if let Some(press) = press {
            if !r.interact_rect.contains(press.origin) {
                return None;
            }
            press
        } else {
            data.get_temp::<PlotPress>(key)?
        };
        // 离窗后的静止帧没有坐标。保留上次预览，直到返回、释放或取消。
        if let Some(pos) = pos {
            capture.last = pos;
        }
        if clicked || ended {
            data.remove::<PlotPress>(key);
        } else {
            data.insert_temp(key, capture);
        }
        Some(capture)
    })?;
    let phase = if clicked {
        PlotPhase::Click
    } else if ended {
        if !moved {
            return None;
        }
        PlotPhase::Release
    } else if dragging && moved {
        PlotPhase::Drag
    } else {
        PlotPhase::Press
    };
    Some(PlotGesture {
        origin: captured.origin,
        pos: captured.last,
        shift: captured.shift,
        phase,
    })
}

pub(super) fn plot_position(r: &Response) -> Option<Pos2> {
    plot_gesture(r)
        .filter(|hit| hit.phase != PlotPhase::Press)
        .map(|hit| hit.pos)
}
