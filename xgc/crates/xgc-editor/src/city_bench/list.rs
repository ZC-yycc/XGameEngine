//! UI10 用 S6 原生工程的实体编号和名称检验行回收。只计控件树，排除字形和 GPU。
use super::{measure, report_alloc, report_process_memory, EditorState, Fixture, ENTITIES};
use xgc_base::EntityId;
use xgc_ui::{
    layout::{LayoutStats, Theme},
    Button, VirtualList, WidgetId, WidgetTree,
};
use xgc_world::Name;

const VIEW: [u32; 2] = [320, 520];

fn mono(s: &str, _: f64) -> [f64; 2] {
    [s.len() as f64 * 8., 18.]
}

fn label(state: &EditorState, id: EntityId) -> &str {
    let world = state.world();
    &world.get::<Name>(world.key(id).unwrap()).unwrap().value
}

fn nodes(t: &WidgetTree, id: WidgetId) -> usize {
    1 + t
        .children(id)
        .unwrap()
        .iter()
        .map(|&ch| nodes(t, ch))
        .sum::<usize>()
}

fn data() -> (Fixture, EditorState, Vec<EntityId>) {
    let fixture = Fixture::write();
    let state = EditorState::open(&fixture.root).unwrap();
    assert_eq!(state.world().state_hash(), fixture.initial_hash);
    let mut rows = Vec::new();
    crate::hierarchy::rebuild(&mut rows, state.world());
    assert_eq!(rows.len(), ENTITIES);
    let ids: Vec<_> = rows.into_iter().map(|r| r.0).collect();
    assert_eq!(label(&state, ids[0]), "district-000");
    assert_eq!(label(&state, ids[ENTITIES - 1]), "editor-camera");
    println!(
        "ui10 entities={} hash={:016x} viewport={:?}",
        ids.len(),
        fixture.initial_hash,
        VIEW
    );
    (fixture, state, ids)
}

type List = VirtualList<EntityId, Button>;

fn check(tree: &WidgetTree, list: &List, state: &EditorState, first: usize) {
    let view = list.view();
    assert_eq!(tree.geometry(view).unwrap().offset[1], (first * 26) as f64);
    let visible = list
        .rows()
        .iter()
        .filter(|(_, id)| tree.geometry(*id).unwrap().visible.size()[1] > 0)
        .count();
    assert_eq!(visible, 20);
    assert!(
        list.rows().len() <= visible + 2,
        "only visible rows plus one neighbor on each side may be mounted"
    );
    assert!(nodes(tree, tree.root()) <= 27);
    for i in 0..visible {
        let key = list.keys()[first + i];
        let wid = tree.hit_test([50, i as u32 * 26 + 25]).unwrap().widget;
        assert_eq!(list.row(key), Some(wid));
        assert_eq!(tree.get::<Button>(wid).unwrap().label, label(state, key));
    }
}

fn report(tree: &WidgetTree, list: &List, step: &str, stats: LayoutStats) {
    println!(
        "ui10 {step} nodes={} rows={} visible=20 total={} measured={} arranged={}",
        nodes(tree, tree.root()),
        list.rows().len(),
        list.keys().len(),
        stats.measured,
        stats.arranged
    );
}

#[test]
#[ignore = "UI10 五万行列表内存。用独立临时工程，按 Measure 锁串行执行"]
fn city_list_50k() {
    let (fixture, state, ids) = data();
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let mut list = List::mount(&mut tree, root, VIEW[1] as f64).unwrap();
    let view = list.view();
    let make = |id| Button::new(label(&state, id));
    report_process_memory("before_mount");
    let (first, mounts) = measure(true, || {
        list.set_keys(ids.clone()).unwrap();
        let mut first = tree.layout(VIEW, 1., Theme::default(), &mut mono).unwrap();
        let delta = list.sync(&mut tree, &mut mono, make).unwrap();
        first.measured += delta.measured;
        first.arranged += delta.arranged;
        first
    });
    report_alloc("mount", mounts);
    report_process_memory("after_mount");
    check(&tree, &list, &state, 0);
    report(&tree, &list, "first", first);
    let (_, idle) = measure(true, || {
        for _ in 0..100 {
            assert_eq!(
                list.sync(&mut tree, &mut mono, make).unwrap(),
                LayoutStats::default()
            );
        }
    });
    report_alloc("idle_100", idle);
    assert_eq!(idle.allocations, Some((0, 0)));
    let stale = list.row(ids[0]).unwrap();
    tree.take_updates();
    let (last, scroll) = measure(true, || {
        tree.scroll_to(view, [0., f64::MAX]).unwrap();
        list.sync(&mut tree, &mut mono, make).unwrap()
    });
    report_alloc("scroll", scroll);
    report_process_memory("after_scroll");
    check(&tree, &list, &state, ENTITIES - 20);
    report(&tree, &list, "last", last);
    let end = tree.hit_test([50, 519]).unwrap().widget;
    assert_eq!(tree.get::<Button>(end).unwrap().label, "editor-camera");
    assert!(tree.schema(stale).is_err());
    tree.focus(Some(end)).unwrap();
    list.select(&mut tree, Some(ids[ENTITIES - 1])).unwrap();
    let (stats, filter) = measure(true, || {
        list.set_keys(
            ids.iter()
                .copied()
                .filter(|&id| label(&state, id).starts_with("building-042-"))
                .collect(),
        )
        .unwrap();
        list.sync(&mut tree, &mut mono, make).unwrap()
    });
    report_alloc("filter", filter);
    report_process_memory("after_filter");
    assert_eq!(list.keys().len(), 999);
    check(&tree, &list, &state, 979);
    report(&tree, &list, "filtered", stats);
    assert!(tree.focused().is_none());
    assert_eq!(list.selected(), Some(ids[ENTITIES - 1]));
    assert!(list.row(ids[ENTITIES - 1]).is_none());
    list.set_keys(ids).unwrap();
    let mut peak = 0;
    let mut visits = 0;
    let (_, sweep) = measure(true, || {
        // 每一页都用树的真实命中复验，包含首尾两页。
        for i in (0..ENTITIES).step_by(20) {
            tree.scroll_to(view, [0., (i * 26) as f64]).unwrap();
            list.sync(&mut tree, &mut mono, make).unwrap();
            tree.take_updates();
            check(&tree, &list, &state, i);
            peak = peak.max(nodes(&tree, root));
            visits += 20;
        }
    });
    report_alloc("sweep_with_checks", sweep);
    report_process_memory("after_sweep");
    println!("ui10 checked={visits} peak_nodes={peak}");
    assert_eq!(visits, ENTITIES);
    assert_eq!(
        list.row(list.selected().unwrap()),
        Some(tree.hit_test([50, 519]).unwrap().widget)
    );
    assert_eq!(state.world().state_hash(), fixture.initial_hash);
}
