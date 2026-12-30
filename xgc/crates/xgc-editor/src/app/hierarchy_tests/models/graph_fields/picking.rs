//! 分别通过正常点击、缩放、同帧移出窗口和移动到邻边验证实际写入的转场。
use super::super::super::gpu::pointer;
use super::{click, egui, graph, pair, selected, text, TransitionCondition, COPY};

enum AfterRelease {
    Idle,
    Leave,
    Other,
}

fn pick_edge(self_loop: bool, zoom_out: bool, after: AfterRelease) {
    let tmp = pair(|s, _| {
        let t = s.machine.transitions.last_mut().unwrap();
        if self_loop {
            t.to = t.from.clone().unwrap();
        }
        let mut extra = t.clone();
        extra.duration = 0.25;
        s.machine.transitions.push(extra);
    });
    let mut ui = selected(&tmp);
    ui.app.state.select(Some(COPY));
    let before = graph(&ui.app.state, COPY).clone();
    for label in ["Window", "Animator", "Edit Graph"] {
        click(&mut ui, label);
    }
    if zoom_out {
        click(&mut ui, "Zoom Out");
    }
    let out = ui.frame(vec![]);
    let p4 = text(&out, "#4");
    let p5 = text(&out, "#5");
    if matches!(after, AfterRelease::Idle) {
        click(&mut ui, "#4");
    } else {
        ui.frame(vec![egui::Event::PointerMoved(p4), pointer(p4, true)]);
        ui.frame(vec![
            pointer(p4, false),
            if matches!(after, AfterRelease::Leave) {
                egui::Event::PointerGone
            } else {
                egui::Event::PointerMoved(p5)
            },
        ]);
    }
    click(&mut ui, "Below");
    click(&mut ui, "Apply Graph");
    let updated = graph(&ui.app.state, COPY);
    assert_eq!(
        updated.machine.transitions[4], before.machine.transitions[4],
        "点击 #4 {p4:?} 误改了 #5 {p5:?}"
    );
    assert!(matches!(
        updated.machine.transitions[3].when,
        Some(TransitionCondition::Below { .. })
    ));
    assert!(p4.distance(p5) > 15., "编号过近");
    click(&mut ui, "Undo");
    assert_eq!(graph(&ui.app.state, COPY), &before);
}

#[test]
fn graph_field_picking_parallel_edges() {
    for zoom in [false, true] {
        pick_edge(false, zoom, AfterRelease::Idle);
    }
}
#[test]
fn graph_field_picking_self_loops() {
    for zoom in [false, true] {
        pick_edge(true, zoom, AfterRelease::Idle);
    }
}

#[test]
fn graph_field_release_before_window_leave() {
    pick_edge(false, false, AfterRelease::Leave);
}

#[test]
fn graph_field_release_before_moving_to_another_edge() {
    pick_edge(false, false, AfterRelease::Other);
}
