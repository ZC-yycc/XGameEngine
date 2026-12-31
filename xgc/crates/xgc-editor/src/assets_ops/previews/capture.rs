use super::*;
use crate::{assets_ops::browser::Browser, fixtures::static_project, scratch::Scratch};
use std::{fs, sync::mpsc, time::Duration};

const TINT: &str = "Resources/Probe.mat";
const RED: [f32; 4] = [1., 0., 0., 1.];
const BLUE: [f32; 4] = [0., 0., 1., 1.];

fn paint(dir: &Scratch, path: &str, [r, g, b, a]: [f32; 4]) {
    fs::write(
        dir.0.join(path),
        format!("(base_color:({r:.2},{g:.2},{b:.2},{a:.2}),metallic:0.0,roughness:0.4)"),
    )
    .unwrap();
}

fn project() -> (Scratch, EditorState, Browser) {
    let dir = static_project();
    fs::create_dir(dir.0.join("Resources")).unwrap();
    paint(&dir, TINT, RED);
    let state = EditorState::open(&dir.0).unwrap();
    let browser = Browser::open(&state).unwrap();
    (dir, state, browser)
}

fn color(tile: &ResultTile) -> [f32; 4] {
    let Decoded::Color(tint) = tile.as_ref().unwrap() else {
        panic!("材质应返回色块");
    };
    *tint
}

fn loaded(state: &EditorState, browser: &mut Browser) {
    let (tx, rx) = mpsc::channel();
    let pass = Pass::interactive(move || tx.send(()).unwrap());
    browser.prepare_thumbnails(state, 0..1, &pass).unwrap();
    rx.recv_timeout(Duration::from_secs(8)).unwrap();
    assert!(tile(browser, state, 0).is_none());
}

fn tile<'a>(browser: &'a Browser, state: &EditorState, row: usize) -> Option<&'a ResultTile> {
    let hit = browser.hit(row).unwrap();
    browser.thumbnail(state, &hit).unwrap()
}

#[test]
fn refreshing_the_browser_discards_unread_material_colors() {
    let (dir, state, mut browser) = project();
    loaded(&state, &mut browser);
    paint(&dir, TINT, BLUE);
    let old = browser.hit(0).unwrap();
    browser.refresh(&state).unwrap();
    assert!(browser.thumbnail(&state, &old).is_err());
    assert!(tile(&browser, &state, 0).is_none());
    browser
        .prepare_thumbnails(&state, 0..1, &Pass::capture())
        .unwrap();
    assert_eq!(color(tile(&browser, &state, 0).unwrap()), BLUE);
    assert!(!dir.0.join("Resources/Probe.mat.meta").exists());
}

#[test]
fn capture_consumes_a_visible_result_already_sent_to_the_window() {
    let (dir, state, mut browser) = project();
    loaded(&state, &mut browser);
    // 改色可区分已完成的任务和重复派发。显式刷新之前应当沿用已有结果。
    paint(&dir, TINT, BLUE);
    browser
        .prepare_thumbnails(&state, 0..1, &Pass::capture())
        .unwrap();
    let ready = tile(&browser, &state, 0).expect("后台已完成，却仍要绘制占位图标");
    assert_eq!(color(ready), RED);
}

#[test]
fn expired_capture_does_not_start_new_disk_work() {
    let (dir, _state, browser) = project();
    let mut cache = Cache::default();
    let files = std::slice::from_ref(browser.row(0).unwrap());
    let expired = Pass {
        deadline: Some(Instant::now()),
        wake: None,
    };
    cache.prepare(&dir.0, files, &[0], &expired);
    assert!(cache.worker.is_none() && cache.tiles.is_empty());
    cache.prepare(&dir.0, files, &[0], &Pass::capture());
    cache.prepare(&dir.0, files, &[0], &expired);
    assert_eq!(color(cache.get(0).unwrap()), RED);
}

fn snapshot(dir: &Scratch) -> std::collections::BTreeMap<PathBuf, (std::time::SystemTime, String)> {
    xgc_asset::find_files(&dir.0, |_| true)
        .unwrap()
        .into_iter()
        .map(|path| {
            let modified = path.metadata().unwrap().modified().unwrap();
            let hash = xgc_asset::content_digest(&fs::read(&path).unwrap());
            (path, (modified, hash))
        })
        .collect()
}

#[test]
fn four_visible_materials_share_one_capture_without_reading_other_rows() {
    let (dir, state, mut browser) = project();
    let blue = [0.2, 0.4, 0.8, 1.0];
    for i in 0..4 {
        paint(&dir, &format!("Resources/Tint{i}.mat"), blue);
    }
    fs::write(dir.0.join("Resources/Z.mat"), "invalid material").unwrap();
    let before = snapshot(&dir);
    let pass = Pass::capture();
    browser.refresh(&state).unwrap();
    assert_eq!(browser.count(), 6);
    assert!(browser.prepare_thumbnails(&state, 1..7, &pass).is_err());
    browser.prepare_thumbnails(&state, 1..5, &pass).unwrap();
    assert!(tile(&browser, &state, 0).is_none());
    assert!(tile(&browser, &state, 5).is_none());
    for i in 1..5 {
        assert_eq!(color(tile(&browser, &state, i).unwrap()), blue);
    }
    assert_eq!(snapshot(&dir), before);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn pending_results_follow_the_original_file_across_filter_changes() {
    let (dir, state, mut browser) = project();
    paint(&dir, "Resources/Tint.mat", BLUE);
    browser.refresh(&state).unwrap();
    let previous = browser.hit(0).unwrap();
    loaded(&state, &mut browser);
    browser.filter("tint", Default::default());
    assert!(browser.thumbnail(&state, &previous).is_err());
    browser
        .prepare_thumbnails(&state, 0..1, &Pass::capture())
        .unwrap();
    assert_eq!(browser.row(0).unwrap().path, "Resources/Tint.mat");
    assert_eq!(color(tile(&browser, &state, 0).unwrap()), BLUE);
    browser.filter("", Default::default());
    assert_eq!(color(tile(&browser, &state, 0).unwrap()), RED);
    assert_eq!(color(tile(&browser, &state, 1).unwrap()), BLUE);
}

#[test]
fn same_path_in_another_project_or_a_reopened_project_rejects_old_hits() {
    let (old, state, mut browser) = project();
    let (other, new_state, mut current) = project();
    paint(&other, TINT, BLUE);
    let old_files = snapshot(&old);
    let new_files = snapshot(&other);
    loaded(&state, &mut browser);
    let old_hit = browser.hit(0).unwrap();
    let reopened = EditorState::open(&old.0).unwrap();
    for next in [&new_state, &reopened] {
        assert!(browser
            .prepare_thumbnails(next, 0..1, &Pass::capture())
            .is_err());
        assert!(browser.thumbnail(next, &old_hit).is_err());
    }
    assert!(current.thumbnail(&new_state, &old_hit).is_err());
    drop(browser);
    current
        .prepare_thumbnails(&new_state, 0..1, &Pass::capture())
        .unwrap();
    assert_eq!(color(tile(&current, &new_state, 0).unwrap()), BLUE);
    assert_eq!(snapshot(&old), old_files);
    assert_eq!(snapshot(&other), new_files);
}

#[test]
fn broken_mesh_retries_after_refresh_and_returns_the_projected_box() {
    let (dir, state, mut browser) = project();
    let relative = "Resources/Box.glb";
    let path = dir.0.join(relative);
    fs::write(&path, b"broken mesh").unwrap();
    browser.refresh(&state).unwrap();
    assert_eq!(browser.row(0).unwrap().path, relative);
    let pass = Pass::capture();
    browser.prepare_thumbnails(&state, 0..1, &pass).unwrap();
    let failed = tile(&browser, &state, 0).unwrap();
    assert!(
        matches!(failed, Err(message) if message.contains("mesh") && message.contains("refresh"))
    );
    let sample = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../projects/XGame")
        .join(relative);
    fs::copy(sample, &path).unwrap();
    let before = snapshot(&dir);
    browser.prepare_thumbnails(&state, 0..1, &pass).unwrap();
    assert!(tile(&browser, &state, 0).unwrap().is_err());
    browser.refresh(&state).unwrap();
    loaded(&state, &mut browser);
    browser
        .prepare_thumbnails(&state, 0..1, &Pass::interactive(|| {}))
        .unwrap();
    let Decoded::Image(image) = tile(&browser, &state, 0).unwrap().as_ref().unwrap() else {
        panic!("应当收到真实模型的投影");
    };
    assert_eq!((image.width, image.height), (168, 108));
    assert_eq!(image.rgba.len(), 168 * 108);
    assert_eq!(image.rgba[0][3], 0);
    assert_eq!(image.rgba[54 * 168 + 84][3], 255);
    assert!(image.rgba.iter().filter(|p| p[3] == 255).count() > 1000);
    assert!(*image == geometry::thumbnail(&xgc_render::load_model(&path).unwrap()));
    assert!(!dir.0.join("Resources/Box.glb.meta").exists());
    assert_eq!(snapshot(&dir), before);
}

#[test]
fn missing_external_buffer_is_reported_and_can_be_restored() {
    let dir = crate::fixtures::model_project();
    let state = EditorState::open(&dir.0).unwrap();
    let mut browser = Browser::open(&state).unwrap();
    browser.filter("Fox.gltf", Default::default());
    let bin = dir.0.join("Resources/Fox.bin");
    let original = fs::read(&bin).unwrap();
    fs::remove_file(&bin).unwrap();
    browser
        .prepare_thumbnails(&state, 0..1, &Pass::capture())
        .unwrap();
    assert!(
        matches!(tile(&browser, &state, 0), Some(Err(message)) if message.contains("Resources/Fox.bin"))
    );
    fs::write(&bin, original).unwrap();
    let before = snapshot(&dir);
    browser.refresh(&state).unwrap();
    browser
        .prepare_thumbnails(&state, 0..1, &Pass::capture())
        .unwrap();
    assert!(
        matches!(tile(&browser, &state, 0), Some(Ok(Decoded::Image(image))) if image.rgba.iter().any(|p| p[3]==255))
    );
    assert_eq!(snapshot(&dir), before);
}

#[test]
fn interactive_frames_dispatch_one_visible_item_and_leave_scripts_as_icons() {
    let (dir, state, mut browser) = project();
    fs::write(dir.0.join("Resources/Actor.lua"), "return {}").unwrap();
    paint(&dir, "Resources/Tint.mat", BLUE);
    browser.refresh(&state).unwrap();
    let (tx, rx) = mpsc::channel();
    let pass = Pass::interactive(move || tx.send(()).unwrap());
    assert_eq!(browser.row(0).unwrap().kind, AssetKind::Script);
    browser.prepare_thumbnails(&state, 0..3, &pass).unwrap();
    for row in 1..=2 {
        rx.recv_timeout(Duration::from_secs(8)).unwrap();
        assert!(tile(&browser, &state, row).is_none());
        browser.prepare_thumbnails(&state, 0..3, &pass).unwrap();
        assert_eq!(
            color(tile(&browser, &state, row).unwrap()),
            if row == 1 { RED } else { BLUE }
        );
    }
    assert!(tile(&browser, &state, 0).is_none());
    assert!(rx.try_recv().is_err());
}

#[test]
fn scrolling_preserves_a_large_visible_page_and_evicts_offscreen_entries() {
    let (dir, state, mut browser) = project();
    let count = CACHE_LIMIT + 2;
    for i in 1..count {
        paint(&dir, &format!("Resources/Tint{i:03}.mat"), BLUE);
    }
    browser.refresh(&state).unwrap();
    assert_eq!(browser.count(), count);
    browser
        .prepare_thumbnails(&state, 0..count, &Pass::capture())
        .unwrap();
    assert_eq!(color(tile(&browser, &state, 0).unwrap()), RED);
    for i in 1..count {
        assert_eq!(color(tile(&browser, &state, i).unwrap()), BLUE);
    }
    browser
        .prepare_thumbnails(&state, count - 1..count, &Pass::interactive(|| {}))
        .unwrap();
    assert!(tile(&browser, &state, 0).is_none());
    assert_eq!(color(tile(&browser, &state, count - 1).unwrap()), BLUE);
}

#[test]
fn list_and_cards_resolve_the_two_spinner_paths_without_starting_a_decoder() {
    let dir = static_project();
    fs::create_dir_all(dir.0.join("Scripts/Components")).unwrap();
    let nested = "Scripts/Components/Spinner.lua";
    let root = "Scripts/Spinner.lua";
    for path in [nested, root] {
        fs::write(dir.0.join(path), "error('preview must not execute')").unwrap();
    }
    let before = snapshot(&dir);
    let state = EditorState::open(&dir.0).unwrap();
    let mut browser = Browser::open(&state).unwrap();
    browser.filter("spinner.lua", Default::default());
    assert_eq!(browser.count(), 2);
    for (row, path, suffix) in [(0, nested, "Components"), (1, root, "Scripts")] {
        let list = browser.hit(row).unwrap();
        browser.select(&list).unwrap();
        browser
            .prepare_thumbnails(&state, 0..2, &Pass::capture())
            .unwrap();
        let card = browser.hit(row).unwrap();
        assert_eq!(browser.suffix(row), Some(suffix));
        assert_eq!(browser.target(&list).unwrap().path, path);
        assert_eq!(browser.target(&card).unwrap().path, path);
        browser.select(&card).unwrap();
        assert_eq!(browser.selected().unwrap().path, path);
        assert!(browser.thumbnail(&state, &card).unwrap().is_none());
    }
    assert_eq!(snapshot(&dir), before);
    assert!(!state.is_dirty() && !state.can_undo());
}

#[test]
fn filtered_tail_material_keeps_its_tile_and_ground_reference_after_reset() {
    use crate::{
        assets_ops::browser::Scroll,
        fixtures::resources::{material_project, GROUND},
    };
    let dir = material_project();
    let library = dir.0.join("Resources/Library");
    fs::create_dir_all(&library).unwrap();
    fs::create_dir_all(dir.0.join("Resources/Materials")).unwrap();
    let concrete = "Resources/Materials/Concrete.mat";
    for ext in ["", ".meta"] {
        fs::rename(
            dir.0.join(format!("Resources/Concrete.mat{ext}")),
            dir.0.join(format!("{concrete}{ext}")),
        )
        .unwrap();
    }
    for i in 0..2100 {
        fs::write(library.join(format!("sample-{i:04}.txt")), b"sample").unwrap();
    }
    let before = snapshot(&dir);
    let mut state = EditorState::open(&dir.0).unwrap();
    let world = state.world().world_data();
    let mut browser = Browser::open(&state).unwrap();
    let row = browser.position(concrete).unwrap();
    assert!(row > 2100);
    browser.filter("concrete.mat", Default::default());
    let filtered = browser.hit(0).unwrap();
    browser.select(&filtered).unwrap();
    browser
        .prepare_thumbnails(&state, 0..1, &Pass::capture())
        .unwrap();
    let tint = color(browser.thumbnail(&state, &filtered).unwrap().unwrap());
    assert_eq!(tint, [0.55, 0.58, 0.62, 1.]);
    assert_eq!(
        browser.filter("", Default::default()),
        Some(Scroll::Reveal(row))
    );
    assert!(browser.thumbnail(&state, &filtered).is_err());
    let card = browser.hit(row).unwrap();
    assert_eq!(browser.target(&card).unwrap().path, concrete);
    assert_eq!(browser.selected().unwrap().path, concrete);
    assert_eq!(
        color(browser.thumbnail(&state, &card).unwrap().unwrap()),
        tint
    );
    assert!(tile(&browser, &state, 0).is_none());
    let picker = browser.references(&mut state, Binding::Material).unwrap();
    let view = picker.selection(&state).unwrap();
    assert_eq!(view.path(), Some(concrete));
    assert_eq!(view.usages().len(), 1);
    assert_eq!(view.usages()[0].entity, GROUND);
    picker.cancel(&mut state).unwrap();
    assert_eq!(state.world().world_data(), world);
    assert!(!state.is_dirty() && !state.can_undo());
    assert_eq!(snapshot(&dir), before);
}

// 可控通道让后台在接收请求后不回包，避免依赖某个模型解码恰好很慢。
fn pending() -> (Cache, Receiver<Job>, Sender<ResultTile>) {
    let (send, requests) = channel();
    let (replies, receive) = channel();
    let worker = Worker {
        send,
        receive,
        loading: None,
    };
    (
        Cache {
            worker: Some(worker),
            ..Default::default()
        },
        requests,
        replies,
    )
}

#[test]
fn one_deadline_bounds_the_whole_capture_and_drops_late_answers() {
    let (dir, _state, browser) = project();
    let mut files = vec![browser.row(0).unwrap().clone()];
    files.push(AssetEntry {
        path: "Resources/Second.mat".into(),
        kind: AssetKind::Material,
    });
    let (mut cache, requests, replies) = pending();
    let start = Instant::now();
    let mut pass = Pass::capture();
    let end = pass.deadline.unwrap();
    assert!(end >= start + Duration::from_secs(3));
    assert!(end <= Instant::now() + Duration::from_secs(3));
    pass.deadline = Some(Instant::now() + Duration::from_millis(150));
    cache.prepare(&dir.0, &files, &[0, 1], &pass);
    assert!(pass.expired());
    let request = requests.try_recv().unwrap();
    assert_eq!(request.file.path, TINT);
    assert!(request.wake.is_none() && requests.try_recv().is_err());
    assert!(replies.send(Ok(Decoded::Color(BLUE))).is_err());
    cache.prepare(&dir.0, &files, &[1], &pass);
    assert!(cache.worker.is_none() && cache.tiles.is_empty());
    let (tx, rx) = channel();
    let live = Pass::interactive(move || tx.send(()).unwrap());
    cache.prepare(&dir.0, &files, &[0], &live);
    rx.recv_timeout(Duration::from_secs(8)).unwrap();
    cache.prepare(&dir.0, &files, &[0], &live);
    assert_eq!(color(cache.get(0).unwrap()), RED);
}

#[test]
fn a_stalled_interactive_request_cannot_queue_other_rows_or_mislabel_a_disconnect() {
    let (dir, _state, browser) = project();
    let mut files = vec![browser.row(0).unwrap().clone()];
    files.push(AssetEntry {
        path: "Resources/Second.mat".into(),
        kind: AssetKind::Material,
    });
    paint(&dir, &files[1].path, BLUE);
    let (mut cache, requests, replies) = pending();
    let pass = Pass::interactive(|| {});
    cache.prepare(&dir.0, &files, &[0, 1], &pass);
    for _ in 0..5 {
        cache.prepare(&dir.0, &files, &[1], &pass);
    }
    let request = requests.try_recv().unwrap();
    assert_eq!(request.file.path, TINT);
    assert!(request.wake.is_some() && requests.try_recv().is_err());
    assert!(cache.tiles.is_empty());
    drop(replies);
    cache.prepare(&dir.0, &files, &[1], &Pass::capture());
    assert!(matches!(cache.get(0), Some(Err(msg)) if msg == STOPPED));
    assert_eq!(color(cache.get(1).unwrap()), BLUE);
}
