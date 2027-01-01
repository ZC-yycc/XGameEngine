//! 直接调用编辑器工作区。布局只引用身份，任务和草稿由同一个实例持有。
use xgc_editor::workspace::{Kind, Place, Side, Workspace, MAIN};

#[derive(Default)]
struct Local {
    query: String,
    ticks: usize,
}

fn workspace() -> Workspace<Local> {
    Workspace::new(|_, _| Local::default())
}

#[test]
fn nested_splits_keep_each_instance_only_once_after_compaction_and_zoom() {
    let mut w = workspace();
    let scene = w.primary(Kind::Scene);
    let game = w.primary(Kind::Game);
    let inspector = w.primary(Kind::Inspector);
    let second = w.register(Kind::Inspector, Local::default());
    w.place(game, Place::Split(scene, Side::Below)).unwrap();
    w.place(inspector, Place::Split(game, Side::Left)).unwrap();
    w.place(second, Place::Split(inspector, Side::Above))
        .unwrap();
    let wide = w.view(MAIN, [2200., 1300.]).unwrap();
    assert_eq!(wide.visible().len(), 6);
    assert_eq!(wide.visible().iter().filter(|&&id| id == second).count(), 1);
    let tree = w.root(MAIN).unwrap().clone();
    let compact = w.view(MAIN, [320., 220.]).unwrap();
    assert_eq!(compact.visible(), [second]);
    assert_eq!(compact.tabs().len(), tree.tabs().len());
    w.toggle_zoom(game).unwrap();
    assert_eq!(w.view(MAIN, [1920., 1080.]).unwrap().visible(), [game]);
    w.restore(MAIN);
    assert_eq!(w.root(MAIN), Some(&tree));
    assert_eq!(w.view(MAIN, [2200., 1300.]).unwrap(), wide);
}

#[test]
fn hidden_and_closed_windows_keep_their_own_state_and_close_is_guarded() {
    let mut w = workspace();
    let scenes = w.primary(Kind::Scenes);
    let other = w.primary(Kind::Build);
    w.show(scenes).unwrap();
    w.state_mut(scenes).query = "Pending level".into();
    w.show(other).unwrap();
    w.hide(other).unwrap();
    w.tick(|_, state| state.ticks += 1);
    assert_eq!(w.state(other).ticks, 1);
    assert_eq!(w.state(scenes).ticks, 1);
    assert!(w.close(scenes, |state| state.query.is_empty()).is_err());
    assert!(w.open(scenes));
    w.close(other, |_| true).unwrap();
    w.tick(|_, state| state.ticks += 1);
    assert_eq!(w.state(other).ticks, 1);
    assert_eq!(w.state(scenes).query, "Pending level");
    w.show(other).unwrap();
    assert_eq!(w.state(other).ticks, 1);
    assert!(w.state(other).query.is_empty());
}

#[test]
fn registration_covers_the_two_views_and_the_entire_window_directory() {
    let mut w = workspace();
    let inspector = w.primary(Kind::Inspector);
    let extra = w.register(Kind::Inspector, Local::default());
    assert_eq!(Kind::ALL.len(), 33);
    assert_eq!(w.search(" inspector "), [inspector, extra]);
    assert_eq!(w.search("INSPECTOR 2"), [extra]);
    assert_eq!(w.search("scene list"), [w.primary(Kind::Scenes)]);
    for id in w.registered().collect::<Vec<_>>() {
        w.show(id).unwrap();
        assert_eq!(
            w.root(MAIN)
                .unwrap()
                .tabs()
                .iter()
                .filter(|&&item| item == id)
                .count(),
            1
        );
        assert!(w.root(MAIN).unwrap().visible().contains(&id));
    }
    assert_eq!(w.root(MAIN).unwrap().tabs().len(), 34);
}

#[test]
fn inserts_on_both_sides_and_handles_an_invalid_destination_without_losing_the_source() {
    let mut w = workspace();
    let scene = w.primary(Kind::Scene);
    let game = w.primary(Kind::Game);
    let inspector = w.primary(Kind::Inspector);
    let assets = w.primary(Kind::Assets);
    let log = w.primary(Kind::Log);
    w.place(inspector, Place::Before(assets)).unwrap();
    w.place(inspector, Place::After(log)).unwrap();
    assert!(w
        .root(MAIN)
        .unwrap()
        .tabs()
        .ends_with(&[assets, log, inspector]));
    w.place(inspector, Place::Before(log)).unwrap();
    assert!(w
        .root(MAIN)
        .unwrap()
        .tabs()
        .ends_with(&[assets, inspector, log]));
    w.close(scene, |_| true).unwrap();
    let tree = w.root(MAIN).cloned();
    assert!(w.place(game, Place::After(scene)).is_err());
    assert_eq!(tree.as_ref(), w.root(MAIN));
    assert!(w.root(MAIN).unwrap().visible().contains(&game));
    w.show(scene).unwrap();
    assert!(w.root(MAIN).unwrap().visible().contains(&scene));
    w.place(game, Place::Split(scene, Side::Right)).unwrap();
    w.close(game, |_| true).unwrap();
    assert!(w.root(MAIN).unwrap().visible().contains(&scene));
}

#[test]
fn moving_to_each_empty_edge_and_closing_the_last_view_still_allows_recovery() {
    use xgc_editor::workspace::Node;
    use xgc_ui::layout::Axis;
    let mut w = workspace();
    let scene = w.primary(Kind::Scene);
    let inspector = w.primary(Kind::Inspector);
    for id in w.root(MAIN).unwrap().tabs() {
        w.close(id, |_| true).unwrap();
    }
    assert!(w.root(MAIN).is_none() && w.view(MAIN, [1000., 600.]).is_none());
    w.show(scene).unwrap();
    for (side, dir, before) in [
        (Side::Below, Axis::Vertical, false),
        (Side::Above, Axis::Vertical, true),
        (Side::Left, Axis::Horizontal, true),
        (Side::Right, Axis::Horizontal, false),
    ] {
        w.place(inspector, Place::Edge(MAIN, side)).unwrap();
        let Node::Split {
            axis,
            first,
            second,
            ..
        } = w.root(MAIN).unwrap()
        else {
            panic!()
        };
        assert_eq!(*axis, dir);
        assert_eq!(first.contains(inspector), before);
        assert_eq!(second.contains(scene), before);
        let (a, b) = if before {
            (inspector, scene)
        } else {
            (scene, inspector)
        };
        w.resize(a, b, 0.63).unwrap();
        let state = w.root(MAIN).cloned();
        for ratio in [0., 1., f64::NAN, f64::INFINITY] {
            assert!(w.resize(a, b, ratio).is_err())
        }
        assert!(w.resize(b, a, 0.5).is_err());
        assert_eq!(w.root(MAIN), state.as_ref());
        w.close(inspector, |_| true).unwrap();
        assert_eq!(w.root(MAIN).unwrap().tabs(), [scene]);
    }
}

#[test]
fn every_operation_preserves_the_partition_across_repeated_random_arrangements() {
    use std::collections::BTreeSet;
    let mut w = workspace();
    let ids = w.registered().collect::<Vec<_>>();
    let mut open = w
        .root(MAIN)
        .unwrap()
        .tabs()
        .into_iter()
        .collect::<BTreeSet<_>>();
    let mut state = 207;
    let mut pick = |n| {
        state = (state * 48271_u64) % 2147483647;
        (state as usize) % n
    };
    for _ in 0..1200 {
        let id = ids[pick(ids.len())];
        let destination = ids[pick(ids.len())];
        match pick(10) {
            0 => {
                w.close(id, |_| true).unwrap();
                open.remove(&id);
            }
            1 => {
                let _ = w.hide(id);
            }
            2 => {
                let _ = w.toggle_zoom(id);
            }
            3 => {
                w.restore(MAIN);
            }
            4 => {
                w.show(id).unwrap();
                open.insert(id);
            }
            n => {
                let side = [Side::Left, Side::Above, Side::Right, Side::Below][pick(4)];
                let place = match n {
                    5 => Place::After(destination),
                    6 => Place::Before(destination),
                    7 => Place::Split(destination, side),
                    _ => Place::Edge(MAIN, side),
                };
                let original = w.root(MAIN).cloned();
                if w.place(id, place).is_ok() {
                    open.insert(id);
                } else {
                    assert_eq!(original.as_ref(), w.root(MAIN));
                }
            }
        }
        let ids = w.root(MAIN).map(|n| n.tabs()).unwrap_or_default();
        assert_eq!(ids.len(), open.len());
        assert_eq!(ids.into_iter().collect::<BTreeSet<_>>(), open);
        let projection = w.view(MAIN, [(pick(2000) + 1) as f64, (pick(1100) + 1) as f64]);
        if let Some(tree) = projection {
            let visible = tree.visible();
            assert_eq!(
                visible.iter().copied().collect::<BTreeSet<_>>().len(),
                visible.len()
            );
            assert!(visible.iter().all(|id| open.contains(id) && !w.hidden(*id)));
        } else {
            assert!(open.iter().all(|id| w.hidden(*id)));
        }
    }
}

#[path = "workspace/dock.rs"]
mod dock;
