//! 实时提交、写入顺序和故障重试。
use super::*;

#[test]
fn submitted_save_finishes_on_profile_change_and_drop() {
    let root = Assets::new(
        "switch",
        r#"
        function update(ctx)
            assert(save_set(ctx,"n",7))
            save_game(ctx,"park")
        end
    "#,
    );
    let other = Assets::new("second", "");
    let mut runner = root.runner(script_world());
    runner.submit_step().unwrap();
    assert!(runner.save_pending());
    assert_eq!(runner.last_save_succeeded(), None);
    runner.set_user_data(other.profile());
    assert!(!runner.save_pending());
    assert_eq!(runner.last_save_succeeded(), None);
    let check = |a: &Assets| {
        assert_eq!(
            xgc_store::read_save(&a.profile().root().unwrap(), "park")
                .unwrap()
                .vars["n"],
            SaveValue::Number(7.)
        );
    };
    check(&root);
    assert!(!other.profile().root().unwrap().exists());
    runner.submit_step().unwrap();
    drop(runner);
    check(&other);
}

#[test]
fn polling_does_not_publish_a_newer_live_transform() {
    let root = Assets::new(
        "poll",
        r#"
        function start(ctx)
            set_pos(ctx, 4, 3, 2)
            save_game(ctx, "poll")
        end
    "#,
    );
    let mut runner = root.runner(script_world());
    runner.submit_step().unwrap();
    assert!(runner.save_pending());
    runner.rebase(xgc_world::WorldCell { x: 1, z: -2 });
    let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
    while !runner.settle_next_save(false) {
        assert!(std::time::Instant::now() < deadline);
        std::thread::yield_now();
    }
    assert!(!runner.save_pending());
    assert_eq!(runner.last_save_succeeded(), Some(true));
    assert!(!runner.settle_next_save(false));
    let save = xgc_store::read_save(&root.profile().root().unwrap(), "poll").unwrap();
    assert_eq!(save.origin, xgc_world::WorldCell::ZERO);
    assert_eq!(save.entities[0].position, [4., 3., 2.]);
}

#[test]
fn ordinary_steps_overlap_but_script_queries_and_loads_observe_prior_writes() {
    let root = Assets::new(
        "ordered",
        r#"local n = 0
        function update(ctx)
            n = n + 1
            set_pos(ctx, n, 1, 1)
            if n == 1 then save_game(ctx, "first")
            elseif n == 3 then
                assert(has_save(ctx, "first"))
                local slots = save_slots(ctx)
                assert(#slots == 1 and slots[1] == "first")
                save_game(ctx, "last")
            elseif n == 4 then
                assert(#save_slots(ctx) == 2)
                load_game(ctx, "last")
            end
        end"#,
    );
    let mut runner = root.runner(script_world());
    for step in 0..3 {
        assert_eq!(runner.submit_step().unwrap(), step);
        assert!(runner.save_pending());
        assert_eq!(runner.save_queue_full(), step == 2);
        assert_eq!(runner.last_save_succeeded(), None);
    }
    // 目录查询等待后，第一份回执仍能独立结算。第二份成功前不应提前显示成功。
    assert!(runner.settle_next_save(false));
    assert!(runner.last_save_times().is_some());
    assert!(!runner.save_queue_full());
    assert_eq!(runner.last_save_succeeded(), None);
    runner.submit_step().unwrap();
    assert!(!runner.save_pending());
    assert_eq!(runner.last_save_succeeded(), Some(true));
    let key = runner.world().entity_keys().next().unwrap().1;
    assert_eq!(
        runner.world().get::<Transform>(key).unwrap().position[0],
        3.
    );
    let profile = root.profile().root().unwrap();
    assert_eq!(
        xgc_store::read_save(&profile, "first").unwrap().entities[0].position[0],
        1.
    );
}

#[test]
fn queued_failure_retains_both_snapshots_and_only_retries_unfinished_slots() {
    let root = Assets::new(
        "queued-retry",
        r#"local n = 0
        function update(ctx)
            n = n + 1
            assert(save_set(ctx,"frame",n))
            save_game(ctx, n == 1 and "first" or "second")
        end"#,
    );
    let profile = root.profile().root().unwrap();
    let saves = profile.join("Saves");
    fs::create_dir_all(&saves).unwrap();
    let first = saves.join("first.sav");
    let second = saves.join("second.sav");
    fs::create_dir(&first).unwrap();
    let mut runner = root.runner(script_world());
    runner.submit_step().unwrap();
    runner.submit_step().unwrap();
    assert!(runner.save_queue_full());
    runner.wait_for_save();
    assert_eq!(runner.last_save_succeeded(), Some(false));
    assert!(!runner.save_pending() && !second.exists());
    assert!(!runner.retry_failed_save());
    fs::remove_dir(&first).unwrap();
    fs::create_dir(&second).unwrap();
    assert!(!runner.retry_failed_save());
    assert_eq!(
        xgc_store::read_save(&profile, "first").unwrap().vars["frame"],
        SaveValue::Number(1.)
    );
    // 把成功的槽位变成不可写的目录，证明重试第二份时没有重新写第一份。
    fs::remove_file(&first).unwrap();
    fs::create_dir(&first).unwrap();
    fs::remove_dir(&second).unwrap();
    assert!(runner.retry_failed_save());
    assert!(first.is_dir());
    assert_eq!(
        xgc_store::read_save(&profile, "second").unwrap().vars["frame"],
        SaveValue::Number(2.)
    );
}

#[test]
fn dropping_two_writes_to_the_same_slot_preserves_submission_order() {
    let root = Assets::new(
        "queued-drop",
        r#"local n = 0
        function update(ctx)
            n = n + 1
            set_pos(ctx, n, 0, 0)
            save_game(ctx,"journey")
        end"#,
    );
    let mut runner = root.runner(script_world());
    runner.submit_step().unwrap();
    runner.submit_step().unwrap();
    assert!(runner.save_queue_full());
    drop(runner);
    let save = xgc_store::read_save(&root.profile().root().unwrap(), "journey").unwrap();
    assert_eq!(save.entities[0].position, [2., 0., 0.]);
}
