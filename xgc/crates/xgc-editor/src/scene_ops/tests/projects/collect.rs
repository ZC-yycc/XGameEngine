//! 通过工程表单、窗口输入和正式存档检查模板。每个用例自备独立的试玩目录。
use super::*;
use xgc_host::window::WindowInput;
use xgc_sim::KeyCode;
use xgc_store::{DataScope, UserData};
use xgc_world::SaveValue;

fn entity(state: &EditorState, name: &str) -> EntityId {
    state
        .entities()
        .into_iter()
        .find(|row| row.name == name)
        .unwrap()
        .id
}

fn start(state: &mut EditorState, profile: &UserData) {
    state.play(Default::default()).unwrap();
    state
        .play
        .as_mut()
        .unwrap()
        .runner
        .set_user_data(profile.clone());
}

fn advance(state: &mut EditorState, input: &mut WindowInput, frames: usize) {
    let fixed = std::time::Duration::from_secs_f32(state.play.as_ref().unwrap().runner.fixed_dt());
    for _ in 0..frames {
        state
            .advance_play_with_io(fixed, Some(input), |_, _| {})
            .unwrap();
    }
}

fn drive(state: &mut EditorState, key: KeyCode, frames: usize) {
    let mut input = WindowInput::default();
    input.key(key, true);
    advance(state, &mut input, frames);
}

fn lit(profile: &UserData) -> Vec<u64> {
    xgc_store::read_save(&profile.root().unwrap(), "collect")
        .unwrap()
        .entities
        .into_iter()
        .filter(|e| matches!(e.vars.get("lit"), Some(SaveValue::Bool(true))))
        .map(|e| e.id)
        .collect()
}

fn progress(tmp: &Scratch) -> (EditorState, UserData) {
    let root = tmp.0.join("拾光");
    let mut state = create(&root, Template::Collect);
    let game = load_project(&root.join("project.xgc")).unwrap().game_id;
    let profile = UserData::at(&tmp.0, DataScope::Preview, &game);
    let star = entity(&state, "Star.1");
    start(&mut state, &profile);
    drive(&mut state, KeyCode::KeyW, 48);
    state.stop();
    assert_eq!(lit(&profile), [star.raw()]);
    (state, profile)
}

#[test]
fn collect_level_resume_keeps_the_authored_star_shape_and_background() {
    let tmp = Scratch::new();
    let (mut state, profile) = progress(&tmp);
    let star = entity(&state, "Star.2");
    let moon = entity(&state, "Moon");
    state.set_entity_scale(star, [0.62, 0.55, 1.]).unwrap();
    state.set_entity_rotation(star, [0., 0., 0., 1.]).unwrap();
    state.set_entity_position(moon, [1., 0.25, -2.5]).unwrap();
    let draft = state.world().world_data();
    let slot = profile.root().unwrap().join("Saves/collect.sav");
    let before = fs::read(&slot).unwrap();
    start(&mut state, &profile);
    advance(&mut state, &mut WindowInput::default(), 6);
    assert_eq!(state.entity_scale(star), Some([0.62, 0.55, 1.]));
    assert_eq!(state.entity_rotation(star), Some([0., 0., 0., 1.]));
    assert_eq!(state.entity_position(moon), Some([1., 0.25, -2.5]));
    let player = entity(&state, "Player");
    assert!(state.entity_position(player).unwrap()[1] > 0.8);
    state.stop();
    assert_eq!(state.world().world_data(), draft);
    assert_eq!(fs::read(&slot).unwrap(), before);
}

#[test]
fn collect_level_changed_route_restarts_at_the_edited_pose_and_retains_the_old_slot() {
    let tmp = Scratch::new();
    let (mut state, profile) = progress(&tmp);
    let player = entity(&state, "Player");
    let star = entity(&state, "Star.1");
    state.set_entity_position(player, [0., -1., 0.]).unwrap();
    state.set_entity_rotation(player, [0., 0., 1., 0.]).unwrap();
    state.set_entity_position(star, [1.5, -1., 0.]).unwrap();
    let slot = profile.root().unwrap().join("Saves/collect.sav");
    let before = fs::read(&slot).unwrap();
    start(&mut state, &profile);
    advance(&mut state, &mut WindowInput::default(), 6);
    assert_eq!(state.entity_position(player), Some([0., -1., 0.]));
    assert_eq!(state.entity_position(star), Some([1.5, -1., 0.]));
    // 脚本以角度表示朝向，往返四元数时允许舍入和整体取反。
    let q = state.entity_rotation(player).unwrap();
    assert!(
        q[2].abs() > 0.99999 && q[0].abs() + q[1].abs() + q[3].abs() < 0.00001,
        "{q:?}"
    );
    assert_eq!(fs::read(&slot).unwrap(), before);
    drive(&mut state, KeyCode::KeyD, 24);
    assert_ne!(fs::read(&slot).unwrap(), before);
    assert_eq!(lit(&profile), [star.raw()]);
    state.stop();
}

#[test]
fn collect_level_rearrange_save_resume_replay_and_copy_from_an_empty_folder() {
    let tmp = Scratch::new();
    let root = tmp.0.join("我的第一关");
    fs::create_dir(&root).unwrap();
    let mut state = create(&root, Template::Collect);
    let game = load_project(&root.join("project.xgc")).unwrap().game_id;
    let profile = UserData::at(&tmp.0, DataScope::Preview, &game);
    let slot = profile.root().unwrap().join("Saves/collect.sav");
    assert!(!root.join("Plugins").exists());
    let player = entity(&state, "Player");
    let origin = state.entity_position(player).unwrap();
    let stars = ["Star.1", "Star.2", "Star.3"].map(|name| entity(&state, name));
    for (i, id) in stars.iter().enumerate() {
        let x = origin[0] + (i + 1) as f32 * 1.5;
        state.set_entity_position(*id, [x, origin[1], 0.]).unwrap();
    }
    state.save().unwrap();
    let mut state = EditorState::open(&root).unwrap();
    state.select(Some(stars[0]));
    let draft = state.world().world_data();
    let original = fs::read(root.join(MAIN)).unwrap();
    let play = |state: &mut EditorState, key, frames| {
        start(state, &profile);
        drive(state, key, frames);
        let x = state.entity_position(player).unwrap()[0];
        state.stop();
        assert_eq!(state.selected(), Some(stars[0]));
        assert_eq!(state.world().world_data(), draft);
        assert!(!state.is_dirty());
        x
    };
    let first = play(&mut state, KeyCode::KeyD, 32);
    assert!(first > origin[0] + 1. && first < origin[0] + 2.5);
    let checkpoint = fs::read(&slot).unwrap();
    assert_eq!(lit(&profile), [stars[0].raw()]);
    let finish = play(&mut state, KeyCode::KeyD, 130);
    assert!((finish - (origin[0] + 4.5)).abs() < 0.6, "{finish}");
    assert_eq!(lit(&profile), stars.map(EntityId::raw));
    let won = fs::read(&slot).unwrap();
    assert_ne!(checkpoint, won);
    assert!((play(&mut state, KeyCode::KeyA, 12) - finish).abs() < 0.01);
    state.set_entity_position(stars[0], [0., 1., 0.]).unwrap();
    let edited = state.world().world_data();
    start(&mut state, &profile);
    advance(&mut state, &mut WindowInput::default(), 6);
    assert_eq!(state.entity_position(stars[0]), Some([0., 1., 0.]));
    assert_eq!(state.entity_position(player), Some(origin));
    state.stop();
    assert_eq!(state.world().world_data(), edited);
    assert!(state.is_dirty() && state.can_undo());
    assert_eq!(fs::read(&slot).unwrap(), won);
    let copy = tmp.0.join("关卡副本");
    let action = state.review_project_copy(&copy).unwrap();
    assert!(!copy.exists());
    action.commit(&mut state).unwrap();
    let new_game = load_project(&copy.join("project.xgc")).unwrap().game_id;
    assert_ne!(game, new_game);
    assert_eq!(
        EditorState::open(&copy).unwrap().world().world_data(),
        edited
    );
    assert_eq!(fs::read(root.join(MAIN)).unwrap(), original);
    for path in ["Scripts/Collect.lua", "locales.ron", "input.ron"] {
        assert_eq!(
            fs::read(copy.join(path)).unwrap(),
            fs::read(root.join(path)).unwrap()
        );
    }
    assert!(!root.join("Saves").exists() && !copy.join("Saves").exists());
    let fresh = UserData::at(&tmp.0, DataScope::Preview, &new_game);
    start(&mut state, &fresh);
    drive(&mut state, KeyCode::KeyD, 52);
    assert_eq!(lit(&fresh), [stars[1].raw()]);
    state.stop();
    assert_eq!(state.world().world_data(), edited);
    assert_eq!(fs::read(&slot).unwrap(), won);
}

#[test]
fn collect_level_rescue_and_invalid_route_never_replace_a_valid_checkpoint() {
    let tmp = Scratch::new();
    let (mut state, profile) = progress(&tmp);
    let player = entity(&state, "Player");
    let star = entity(&state, "Star.2");
    let jet = entity(&state, "Jet");
    let origin = state.entity_position(player).unwrap();
    let offset = state.entity_position(jet).unwrap()[1] - origin[1];
    let slot = profile.root().unwrap().join("Saves/collect.sav");
    let checkpoint = fs::read(&slot).unwrap();
    start(&mut state, &profile);
    advance(&mut state, &mut WindowInput::default(), 5);
    let resumed = state.entity_position(player).unwrap();
    assert!(resumed[1] > 0.8);
    assert!((state.entity_position(jet).unwrap()[1] - resumed[1] - offset).abs() < 0.0001);
    drive(&mut state, KeyCode::KeyR, 3);
    assert_eq!(state.entity_position(player), Some(origin));
    assert_eq!(fs::read(&slot).unwrap(), checkpoint);
    state.stop();
    state.set_entity_position(star, [0., 15., 0.]).unwrap();
    let invalid = state.world().world_data();
    start(&mut state, &profile);
    let _ = state.advance_play(std::time::Duration::from_millis(100));
    assert!(state
        .play_log
        .entries
        .iter()
        .any(|(_, issue)| issue.message.contains("Star.2")
            && issue.message.contains("2.7")
            && issue.line.is_some()));
    state.stop();
    assert_eq!(state.world().world_data(), invalid);
    assert_eq!(fs::read(&slot).unwrap(), checkpoint);
}

#[test]
fn collect_level_standard_route_can_restart_after_reopening_the_winning_slot() {
    let tmp = Scratch::new();
    let root = tmp.0.join("重玩");
    let mut state = create(&root, Template::Collect);
    let game = load_project(&root.join("project.xgc")).unwrap().game_id;
    let profile = UserData::at(&tmp.0, DataScope::Preview, &game);
    let stars = ["Star.1", "Star.2", "Star.3"].map(|name| entity(&state, name).raw());
    let player = entity(&state, "Player");
    let origin = state.entity_position(player);
    let world = state.world().world_data();
    start(&mut state, &profile);
    for (i, (key, frames)) in [
        (KeyCode::KeyW, 48),
        (KeyCode::KeyD, 96),
        (KeyCode::KeyS, 48),
    ]
    .into_iter()
    .enumerate()
    {
        drive(&mut state, key, frames);
        assert_eq!(lit(&profile), stars[..=i]);
    }
    state.stop();
    assert_eq!(state.world().world_data(), world);
    let mut state = EditorState::open(&root).unwrap();
    start(&mut state, &profile);
    advance(&mut state, &mut WindowInput::default(), 5);
    drive(&mut state, KeyCode::KeyE, 3);
    assert!(lit(&profile).is_empty());
    assert_eq!(state.entity_position(player), origin);
    state.stop();
    assert_eq!(state.world().world_data(), world);
}
