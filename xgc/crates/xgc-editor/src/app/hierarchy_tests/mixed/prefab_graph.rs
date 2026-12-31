//! 来源和实例的状态、转场顺序可以不同。核对身份而不是按首项拷贝。
use super::{click, egui, id, slots::fixture, text};
use xgc_world::{AnimationState, Component};

fn graph() -> AnimationState {
    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects/XGame");
    let mut w = xgc_world::World::new();
    w.restore_world_data(&xgc_store::load_world(&sample.join("scenes/showcase.json")).unwrap())
        .unwrap();
    w.get::<AnimationState>(w.key(id(25)).unwrap())
        .unwrap()
        .clone()
}

#[test]
fn prefab_graph_single_keeps_state_identity_when_order_differs() {
    let mut source = graph();
    source.machine.states[0].speed = 2.;
    source.machine.states[2].speed = 4.;
    let mut local = source.clone();
    local.machine.states.reverse();
    local.machine.states[2].speed = 9.;
    assert_eq!(local.machine.states[2].name, "Idle");
    let (_tmp, mut ui) = fixture([local.clone(), local.clone()], [source.clone(), source]);
    ui.app
        .state
        .revert_prefab_field(id(23), AnimationState::ID.0, "machine.states[2].speed")
        .unwrap();
    let w = ui.app.state.world();
    let got = w.get::<AnimationState>(w.key(id(23)).unwrap()).unwrap();
    assert_eq!(got.machine.states[2].speed, 2., "Idle 误读了 Run 的速度");
    local.machine.states[2].speed = 2.;
    assert_eq!(got, &local);
}

#[test]
fn prefab_graph_group_keeps_distinct_source_and_instance_paths() {
    let mut first = graph();
    first.machine.states[0].speed = 2.;
    let mut second = first.clone();
    second.machine.states[0].speed = 3.;
    second.machine.states.reverse();
    let mut a = second.clone();
    a.machine.states[2].speed = 9.;
    let mut b = first.clone();
    b.machine.states[0].speed = 9.;
    let (_tmp, mut ui) = fixture([a.clone(), b.clone()], [first, second]);
    let before = ui.app.state.world().world_data();
    ui.app.state.select_many(vec![id(23), id(24)]);
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("idle speed".into())]);
    click(&mut ui, "Speed");
    click(&mut ui, "Compare Prefabs");
    text(&ui.frame(vec![]), "2 of 2 differ");
    click(&mut ui, "Revert Field");
    a.machine.states[2].speed = 2.;
    b.machine.states[0].speed = 3.;
    let world = ui.app.state.world();
    assert_eq!(
        world.get::<AnimationState>(world.key(id(23)).unwrap()),
        Some(&a)
    );
    assert_eq!(
        world.get::<AnimationState>(world.key(id(24)).unwrap()),
        Some(&b)
    );
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == before);
}
#[test]
fn prefab_graph_single_parallel_transitions_match_condition_and_reject_ambiguity() {
    use xgc_world::TransitionCondition;
    let mut source = graph();
    source.machine.transitions.truncate(1);
    source.machine.transitions[0].duration = 0.25;
    let mut parallel = source.machine.transitions[0].clone();
    parallel.when = Some(TransitionCondition::Below {
        parameter: "speed".into(),
        value: 3.,
    });
    parallel.duration = 0.75;
    source.machine.transitions.push(parallel.clone());
    let mut local = source.clone();
    local.machine.transitions.reverse();
    local.machine.transitions[0].duration = 1.;
    let (tmp, mut ui) = fixture(
        [local.clone(), local.clone()],
        [source.clone(), source.clone()],
    );
    let path = "machine.transitions[0].duration";
    ui.app
        .state
        .revert_prefab_field(id(23), AnimationState::ID.0, path)
        .unwrap();
    let w = ui.app.state.world();
    let got = w.get::<AnimationState>(w.key(id(23)).unwrap()).unwrap();
    assert_eq!(got.machine.transitions[0].duration, 0.75);
    source.machine.transitions.push(parallel);
    super::slots::components(&tmp.0, [source.clone(), source]);
    assert!(ui
        .app
        .state
        .revert_prefab_field(id(24), AnimationState::ID.0, path)
        .is_err());
}

#[test]
fn prefab_graph_recheck_reordered_source_with_same_values_and_recover_missing_layer() {
    use xgc_world::{AnimLayer, AnimationLayers};
    let layer = |name: &str, weight| AnimLayer {
        name: name.into(),
        weight,
        ..Default::default()
    };
    let pair = |a, b| AnimationLayers {
        layers: vec![layer("upper", a), layer("belt", b)],
    };
    let first = pair(0.25, 0.55);
    let mut second = pair(0.75, 0.35);
    second.layers.reverse();
    let a = pair(1., 0.4);
    let mut b = pair(1., 0.8);
    b.layers.reverse();
    let (tmp, mut ui) = fixture([a.clone(), b.clone()], [first.clone(), second.clone()]);
    let original = ui.app.state.world().world_data();
    ui.app.state.select_many(vec![id(23), id(24)]);
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("upper weight".into())]);
    click(&mut ui, "Weight");
    click(&mut ui, "Compare Prefabs");
    text(&ui.frame(vec![]), "2 of 2 differ");
    second.layers.reverse();
    super::slots::components(&tmp.0, [first.clone(), second.clone()]);
    click(&mut ui, "Revert Field");
    text(
        &ui.frame(vec![]),
        "Source or instance changed. Refresh and review again.",
    );
    assert!(ui.app.state.world().world_data() == original && !ui.app.state.can_undo());
    let mut bad = second.clone();
    bad.layers.remove(0);
    super::slots::components(&tmp.0, [first.clone(), bad]);
    click(&mut ui, "Refresh Sources");
    assert!(super::visible_text(&ui.frame(vec![]), "Revert Field").is_none());
    super::slots::components(&tmp.0, [first, second]);
    click(&mut ui, "Refresh Sources");
    click(&mut ui, "Revert Field");
    let world = ui.app.state.world();
    let mut expected = [a, b];
    expected[0].layers[0].weight = 0.25;
    expected[1].layers[1].weight = 0.75;
    for (i, n) in [23, 24].into_iter().enumerate() {
        assert_eq!(
            world.get::<AnimationLayers>(world.key(id(n)).unwrap()),
            Some(&expected[i])
        );
    }
    click(&mut ui, "Undo");
    assert!(ui.app.state.world().world_data() == original);
}

#[test]
fn prefab_graph_paths_preserve_escaped_parameters_and_nested_layers() {
    use xgc_world::{AnimLayer, AnimationLayers, FieldPath};
    let key = r#"engine"].states[2].speed["x\\中"#;
    let mut main = AnimLayer {
        name: "upper".into(),
        ..Default::default()
    };
    main.parameters.insert(key.into(), 0.25);
    let spare = AnimLayer {
        name: "lower".into(),
        ..Default::default()
    };
    let src = AnimationLayers {
        layers: vec![main.clone(), spare.clone()],
    };
    main.parameters.insert(key.into(), 10.);
    let local = AnimationLayers {
        layers: vec![spare, main],
    };
    let (_tmp, mut ui) = fixture([local.clone(), local.clone()], [src.clone(), src]);
    let path = format!("layers[01].parameters{}", FieldPath::key_segment(key));
    ui.app
        .state
        .revert_prefab_field(id(23), AnimationLayers::ID.0, &path)
        .unwrap();
    let w = ui.app.state.world();
    let got = w.get::<AnimationLayers>(w.key(id(23)).unwrap()).unwrap();
    assert_eq!(got.layers[1].parameters[key], 0.25);
    assert_eq!(got.layers[0], local.layers[0]);
}

#[test]
fn prefab_graph_invalid_weight_does_not_clamp_or_write_siblings() {
    use xgc_world::{AnimLayer, AnimationLayers};
    let upper = |weight| AnimationLayers {
        layers: vec![AnimLayer {
            name: "upper".into(),
            weight,
            ..Default::default()
        }],
    };
    let (_tmp, mut ui) = fixture([upper(0.3), upper(0.4)], [upper(0.15), upper(2.)]);
    let before = ui.app.state.world().world_data();
    ui.app.state.select_many(vec![id(23), id(24)]);
    click(&mut ui, "Search common properties");
    ui.frame(vec![egui::Event::Text("upper weight".into())]);
    click(&mut ui, "Weight");
    click(&mut ui, "Compare Prefabs");
    let screen = ui.frame(vec![]);
    if super::visible_text(&screen, "Revert Field").is_some() {
        click(&mut ui, "Revert Field");
    }
    assert!(
        ui.app.state.world().world_data() == before && !ui.app.state.can_undo(),
        "整组写入了超限权重"
    );
}
