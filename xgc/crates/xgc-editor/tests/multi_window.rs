//! 同一编辑会话每个窗口只承载自己的页签。
use xgc_editor::workspace::{Dock, Kind, Placement, Workspace, MAIN};
use xgc_ui::{layout::Theme, WidgetTree};

#[derive(Default)]
struct State {
    query: String,
    polls: usize,
}
fn workspace() -> Workspace<State> {
    Workspace::new(|_, _| State::default())
}

#[test]
fn a_second_native_tree_must_not_duplicate_the_main_panel() {
    let mut w = workspace();
    let id = w.primary(Kind::Inspector);
    let duplicate = w.register(
        Kind::Inspector,
        State {
            query: "Second".into(),
            ..Default::default()
        },
    );
    w.state_mut(id).query = "First".into();
    let mut appearances = 0;
    let second = w
        .detach(
            duplicate,
            Placement {
                display: "Screen 2".into(),
                offset: [30., 40.],
                size: [420., 560.],
            },
        )
        .unwrap();
    for window in [MAIN, second] {
        let mut tree = WidgetTree::new();
        let top = tree.root();
        let mut dock = Dock::mount(&mut tree, top, window).unwrap();
        let mut measure = |s: &str, h: f64| [s.len() as f64 * 7., h];
        tree.layout([1280, 720], 1., Theme::default(), &mut measure)
            .unwrap();
        dock.sync(&mut tree, &mut w, &mut measure, |_, _| true)
            .unwrap();
        assert_eq!(dock.body(duplicate).is_some(), window == second);
        appearances += usize::from(dock.body(id).is_some());
    }
    assert_eq!(appearances, 1, "The same Inspector appeared in two windows");
    w.tick(|_, state| state.polls += 1);
    assert_eq!(w.state(id).polls, 1);
    assert_eq!(w.state(duplicate).polls, 1);
    assert_eq!(w.state(id).query, "First");
    assert_eq!(w.state(duplicate).query, "Second");
}

#[path = "multi_window/personal.rs"]
mod personal;
