//! 一份挂载或一个回调恢复时，不能替另一条错误解除警报。
use super::*;

const OTHER: &str = "Scripts/other.lua";
const ONCE: &str = r#"local n=0
function update(ctx)
    n=n+1
    if n==1 then error('once') end
    set_pos(ctx,n,0,0)
end"#;

fn two_slots() -> (Scratch, HierarchyUi<'static>) {
    let tmp = static_project();
    fixture_with_slots(&tmp.0, ONCE, vec![REFERENCE.into(), OTHER.into()]);
    fs::write(tmp.0.join(OTHER), broken()).unwrap();
    let state = EditorState::open(&tmp.0).unwrap();
    (tmp, HierarchyUi::with_state(state, 1280))
}

#[test]
fn recovery_counts_one_remaining_source_and_preserves_it_on_clear() {
    let (tmp, mut ui) = two_slots();
    paused(&mut ui);
    click(&mut ui, "Play Log");
    text(&ui.frame(vec![]), "Errors  2");
    click(&mut ui, "Step");
    let out = ui.frame(vec![]);
    text(&out, "Errors  1");
    text(&out, "Recovered   Step 2");
    click(&mut ui, "Clear");
    let out = ui.frame(vec![]);
    text(&out, "Script load failed");
    text(&out, "Scripts/other.lua   Line 37");
    assert!(visible_text(&out, "Runtime error").is_none());
    fs::write(tmp.0.join(OTHER), "function update(ctx) end").unwrap();
    click(&mut ui, "Step");
    let out = ui.frame(vec![]);
    text(&out, "Recovered   Step 3");
    assert!(
        visible_text(&out, "Script load failed   Step 2").is_none(),
        "顶部仍在报告已经恢复的挂载"
    );
    text(&out, "Script recovered   Step 3");
    assert!(visible_text(&out, "Errors  1").is_none());
    click(&mut ui, "Clear");
    text(&ui.frame(vec![]), "No Play events");
}

#[test]
fn recovery_clear_does_not_hide_a_failed_reload() {
    let (tmp, mut ui) = editor(START);
    paused(&mut ui);
    fs::write(tmp.0.join(SCRIPT), broken()).unwrap();
    scan(&mut ui);
    click(&mut ui, "Play Log");
    click(&mut ui, "Clear");
    text(&ui.frame(vec![]), "Running previous script");
    click(&mut ui, "Step");
    fs::write(tmp.0.join(SCRIPT), FIXED).unwrap();
    scan(&mut ui);
    let out = ui.frame(vec![]);
    text(&out, "Recovered   Step 2");
    text(&out, "Reload failed");
    text(&out, "Reloaded");
    assert!(visible_text(&out, "Errors  1").is_none());
}

#[test]
fn recovery_a_different_hook_cannot_resolve_an_unrepeated_start_failure() {
    let (_tmp, mut ui) =
        editor("function start(ctx) error('start failed') end\nfunction update(ctx) end");
    paused(&mut ui);
    click(&mut ui, "Step");
    click(&mut ui, "Play Log");
    let out = ui.frame(vec![]);
    text(&out, "Errors  1");
    assert!(visible_text(&out, "Recovered   Step 2").is_none());
}

#[test]
fn recovery_batch_update_needs_a_successful_callback() {
    let (_tmp, mut ui) = editor(
        "local n=0 return {update=function(batch) n=n+1 if n==1 then error('once') end end}",
    );
    paused(&mut ui);
    click(&mut ui, "Play Log");
    text(&ui.frame(vec![]), "Errors  1");
    click(&mut ui, "Step");
    let out = ui.frame(vec![]);
    text(&out, "Recovered   Step 2");
    assert!(visible_text(&out, "Errors  1").is_none());
    assert_eq!(ui.app.state.play_log.entries.len(), 1);
}

#[test]
#[ignore = "需要 GPU 和 XGC_PLAY_OUTPUT"]
fn recovery_at_three_widths() {
    use super::super::gpu::{frames_at, press};
    let out = std::path::PathBuf::from(std::env::var_os("XGC_PLAY_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let (tmp, mut ui) = two_slots();
        let app = &mut ui.app;
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        app.state.play(Default::default()).unwrap();
        app.state.pause();
        for label in ["Step", "Play Log", "Step"] {
            press(width, &mut frame, app, label, None);
        }
        let (screen, _) = frame(app, vec![], Some(&shot("partial")));
        text(&screen, "Errors  1");
        text(&screen, "Recovered   Step 2");
        press(width, &mut frame, app, "Clear", None);
        let (screen, _) = frame(app, vec![], Some(&shot("pending")));
        text(&screen, "Scripts/other.lua   Line 37");
        fs::write(tmp.0.join(OTHER), "function update(ctx) end").unwrap();
        press(width, &mut frame, app, "Step", None);
        let (screen, _) = frame(app, vec![], Some(&shot("resolved")));
        text(&screen, "Recovered   Step 3");
        text(&screen, "Script recovered   Step 3");
        assert_eq!(app.state.play_log.error_count(), 0);
        press(width, &mut frame, app, "Stop", None);
        assert!(!app.state.is_playing());
    }
}
