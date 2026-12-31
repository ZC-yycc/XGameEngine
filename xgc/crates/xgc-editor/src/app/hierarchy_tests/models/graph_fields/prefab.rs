//! 对同一测试工程里的两个 Fox，实例与资产的状态、转场和层次序分别相反。
use super::{
    alternate, click, egui, graph, layers, pair, play, search, selected, text, visible_text,
    AnimationLayers, AnimationState, Component, EditorState, Scratch, TransitionCondition, COPY,
    FOX,
};
use std::fs;
use xgc_world::{ComponentData, PrefabInstance};

const FILE: &str = "Prefabs/Fox.prefab.json";
const SECOND: &str = "Prefabs/Ridge.prefab.json";
const FILES: [&str; 2] = [FILE, SECOND];
const GUIDS: [&str; 2] = [
    "guid://00000000000000000000000000000126",
    "guid://00000000000000000000000000000127",
];

fn source(tmp: &Scratch, broken: bool) {
    let state = EditorState::open(&tmp.0).unwrap();
    let mut world = state.world().world_data();
    world.entities.retain(|e| [FOX, COPY].contains(&e.id));
    for row in &mut world.entities {
        let mut base = graph(&state, row.id).clone();
        let mut stack = layers(&state, row.id).clone();
        base.machine.states.reverse();
        base.machine.transitions.reverse();
        stack.layers.reverse();
        let upper = stack.layers.iter_mut().find(|l| l.name == "upper").unwrap();
        let m = upper.machine.as_mut().unwrap();
        m.transitions.reverse();
        m.states.reverse();
        for (machine, initial, first, second) in [
            (&mut base.machine, "Idle", 0., 1.25),
            (m, "Natural", 0., 5.),
        ] {
            let edge = machine
                .transitions
                .iter_mut()
                .find(|t| t.from.as_deref() == Some(initial))
                .unwrap();
            let Some(TransitionCondition::AtLeast { value, .. }) = &mut edge.when else {
                panic!("缺少测试转场")
            };
            *value = if row.id == FOX { first } else { second };
            if broken && row.id == COPY {
                let duplicate = edge.clone();
                machine.transitions.push(duplicate);
            }
        }
        row.components.retain(|c| {
            ![PrefabInstance::ID, AnimationState::ID, AnimationLayers::ID].contains(&c.component)
        });
        row.components.push(ComponentData::from_component(&base));
        row.components.push(ComponentData::from_component(&stack));
    }
    // 每个来源有且只有一个根，层级栏也能据此计算实例覆盖。
    for (id, file) in [FOX, COPY].into_iter().zip(FILES) {
        let mut world = world.clone();
        world.entities.retain(|e| e.id == id);
        xgc_store::save_prefab(
            &tmp.0.join(file),
            &xgc_store::PrefabDefinition::Flat { world },
        )
        .unwrap();
    }
}

fn project() -> Scratch {
    let tmp = pair(alternate);
    fs::create_dir_all(tmp.0.join("Prefabs")).unwrap();
    source(&tmp, false);
    for (file, guid) in FILES.into_iter().zip(GUIDS) {
        fs::write(
            tmp.0.join(format!("{file}.meta")),
            format!("(guid: \"{}\", kind: Prefab)", &guid[7..]),
        )
        .unwrap();
    }
    let scene = tmp.0.join("showcase.json");
    let mut world = xgc_store::load_world(&scene).unwrap();
    for row in world
        .entities
        .iter_mut()
        .filter(|r| [FOX, COPY].contains(&r.id))
    {
        row.components
            .push(ComponentData::from_component(&PrefabInstance {
                source: GUIDS[usize::from(row.id == COPY)].into(),
                source_id: row.id.raw(),
                root: true,
            }));
    }
    xgc_store::save_world(&scene, &world).unwrap();
    tmp
}

#[test]
fn prefab_graph_base_and_upper_reopen_play_undo_without_touching_neighbors() {
    for (query, expected) in [
        (
            "idle walk threshold at least",
            [
                ("Walk".into(), "Natural".into()),
                ("Idle".into(), "Survey".into()),
            ],
        ),
        (
            "upper natural survey threshold at least",
            [
                ("Idle".into(), "Survey".into()),
                ("Walk".into(), "Natural".into()),
            ],
        ),
    ] {
        let tmp = project();
        let bytes = FILES.map(|file| fs::read(tmp.0.join(file)).unwrap());
        let mut ui = selected(&tmp);
        let before = ui.app.state.world().world_data();
        let original = play(&mut ui.app.state);
        assert_eq!(
            original,
            [
                ("Idle".into(), "Natural".into()),
                ("Walk".into(), "Survey".into())
            ]
        );
        search(&mut ui, query);
        for name in ["Threshold", "Compare Prefabs", "Revert Field"] {
            click(&mut ui, name);
        }
        assert_eq!(play(&mut ui.app.state), expected);
        click(&mut ui, "Undo");
        assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
        assert_eq!(play(&mut ui.app.state), original);
        click(&mut ui, "Redo");
        click(&mut ui, "Save");
        let mut reopened = EditorState::open(&tmp.0).unwrap();
        assert_eq!(play(&mut reopened), expected);
        assert_eq!(FILES.map(|file| fs::read(tmp.0.join(file)).unwrap()), bytes);
    }
}

#[test]
fn prefab_graph_hidden_draft_blocks_compare_but_allows_resume() {
    let tmp = project();
    let mut ui = selected(&tmp);
    ui.app.state.select(Some(FOX));
    for label in ["Window", "Animator", "Edit Graph", "Add State", "Hide"] {
        click(&mut ui, label);
    }
    let before = ui.app.state.world().world_data();
    ui.app.state.select_many(vec![FOX, COPY]);
    search(&mut ui, "idle walk threshold");
    click(&mut ui, "Threshold");
    let out = ui.frame(vec![]);
    text(&out, "Graph draft on #25");
    assert!(visible_text(&out, "Compare Prefabs").is_none());
    assert!(ui.app.state.world().world_data() == before && !ui.app.state.can_undo());
    for label in ["Resume Graph", "Return to Object", "Apply Graph"] {
        click(&mut ui, label);
    }
    assert_eq!(graph(&ui.app.state, FOX).machine.states.len(), 4);
}

#[test]
#[ignore = "独立 Fox 副本，需 GPU 和 XGC_WINDOWS_OUTPUT"]
fn prefab_graph_reordered_at_three_widths() {
    use super::super::super::gpu::{frames_at, press};
    use std::{path::PathBuf, time::Instant};
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (w, h) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let tmp = project();
        let mut state = EditorState::open(&tmp.0).unwrap();
        let before = state.world().world_data();
        let initial = play(&mut state);
        state.select_many(vec![FOX, COPY]);
        let mut app = super::super::EditorApp::new(state, Default::default());
        app.content_open = Some(false);
        let mut frame = frames_at(w, h, Instant::now);
        let shot = |tag: &str| out.join(format!("source-{tag}-{w}.png"));
        press(w, &mut frame, &mut app, "Search common properties", None);
        frame(
            &mut app,
            vec![egui::Event::Text(
                "upper natural survey threshold at least".into(),
            )],
            None,
        );
        press(w, &mut frame, &mut app, "Threshold", None);
        press(
            w,
            &mut frame,
            &mut app,
            "Compare Prefabs",
            Some(&shot("options")),
        );
        frame(&mut app, vec![], None);
        let screen = frame(&mut app, vec![], Some(&shot("review"))).0;
        text(&screen, "2 of 2 differ");
        assert!(text(&screen, "Revert Field").y < h as f32 - 30.);
        source(&tmp, true);
        press(w, &mut frame, &mut app, "Revert Field", None);
        let error = frame(&mut app, vec![], Some(&shot("blocked"))).0;
        assert!(visible_text(&error, "Revert Field").is_none());
        assert!(app.state.world().world_data() == before && !app.state.can_undo());
        source(&tmp, false);
        press(w, &mut frame, &mut app, "Refresh Sources", None);
        press(w, &mut frame, &mut app, "Revert Field", None);
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], Some(&shot("restored")));
        let result = play(&mut app.state);
        eprintln!("{w}     {initial:?} → {result:?}");
        assert_eq!(
            result,
            [
                ("Idle".into(), "Survey".into()),
                ("Walk".into(), "Natural".into())
            ]
        );
        press(w, &mut frame, &mut app, "Undo", None);
        assert!(app.state.world().world_data() == before);
        assert_eq!(play(&mut app.state), initial);
    }
}
