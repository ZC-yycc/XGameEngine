//! 测量带真实结构化组件的世界哈希，只计预热后的调用。

mod support;

use std::hint::black_box;
use std::time::Instant;

use support::{reset_counter, snapshot};
use xgc_world::{
    AnimLayer, AnimationLayers, AnimationState, Component, LayerMode, LodGroup, LodLevel, StateDef,
    StateMachine, TransitionCondition, TransitionDef, World,
};

fn machine() -> StateMachine {
    StateMachine {
        initial: "idle".into(),
        states: vec![
            StateDef {
                name: "idle".into(),
                clip: "Idle".into(),
                ..StateDef::default()
            },
            StateDef {
                name: "run".into(),
                clip: "Run".into(),
                speed: 1.25,
                ..StateDef::default()
            },
        ],
        transitions: vec![
            TransitionDef {
                from: Some("idle".into()),
                to: "run".into(),
                when: Some(TransitionCondition::AtLeast {
                    parameter: "speed".into(),
                    value: 0.75,
                }),
                duration: 0.2,
            },
            TransitionDef {
                from: None,
                to: "idle".into(),
                when: Some(TransitionCondition::Below {
                    parameter: "speed".into(),
                    value: 0.25,
                }),
                duration: 0.1,
            },
            TransitionDef {
                to: "idle".into(),
                ..TransitionDef::default()
            },
        ],
    }
}

fn animation_layers() -> World {
    let mut world = World::new();
    for i in 0..128 {
        world.spawn((AnimationLayers {
            layers: vec![
                AnimLayer {
                    name: format!("骨骼层{i}"),
                    mode: LayerMode::Override,
                    weight: 0.6,
                    speed: 1.25,
                    looping: false,
                    mask: vec!["根骨骼".into(), "hip".into()],
                    machine: Some(machine()),
                    state: "run".into(),
                    time: 0.75,
                    parameters: [("speed".into(), 1.5), ("斜率".into(), -0.0)].into(),
                    fade_from: "Idle".into(),
                    fade_from_time: 0.5,
                    fade_from_speed: 1.25,
                    fade_from_looping: false,
                    fade_elapsed: 0.125,
                    fade_duration: 0.25,
                    ..AnimLayer::default()
                },
                AnimLayer {
                    name: "breathing".into(),
                    clip: "Breath".into(),
                    ..AnimLayer::default()
                },
            ],
        },));
    }
    world
}

fn animation_states() -> World {
    let mut world = World::new();
    for i in 0..128 {
        world.spawn((AnimationState {
            machine: machine(),
            state: "run".into(),
            time: i as f32 * 0.125,
            parameters: [("speed".into(), 1.5), ("斜率".into(), -0.0)].into(),
        },));
    }
    world
}

fn lods() -> World {
    let mut world = World::new();
    for i in 0..128 {
        world.spawn((LodGroup {
            levels: vec![
                LodLevel {
                    model: "builtin://sphere".into(),
                    max_distance: 10.0 + i as f32,
                },
                LodLevel {
                    model: "builtin://cube".into(),
                    max_distance: 50.0,
                },
                LodLevel {
                    model: "builtin://plane".into(),
                    max_distance: -0.0,
                },
            ],
        },));
    }
    world
}

fn measure<T: Component>(
    label: &str,
    mut world: World,
    expected: u64,
    field: fn(&mut T) -> &mut f32,
) {
    const HASHES: u64 = 60;
    let mut last = None;
    world.for_each::<T>(|key, _| last = Some(key));
    let key = last.expect("夹具必须包含待测列");
    assert_eq!(world.state_hash(), expected, "{label} 的旧哈希应保持不变");
    // 每次交换末行的一个字段，偶数次后精确还原。连续只读会命中缓存，漏掉整表重算的分配。
    let mut alternate = 0.25;
    reset_counter();
    let start = Instant::now();
    let mut previous = expected;
    for i in 0..HASHES {
        std::mem::swap(field(world.get_mut::<T>(key).unwrap()), &mut alternate);
        let hash = black_box(&world).state_hash();
        assert_ne!(hash, previous, "只读到了缓存，未覆盖修改后的重算");
        assert_eq!(black_box(&world).state_hash(), hash);
        if i % 2 == 1 {
            assert_eq!(hash, expected);
        }
        previous = hash;
    }
    let elapsed = start.elapsed();
    let (allocations, bytes) = snapshot().expect("量测线程的计数器");
    eprintln!("{label}: hash={expected:016x}, {} entities × {HASHES} 次重算和复用, {allocations} allocations, {bytes} bytes, {elapsed:?}", world.len());
    assert_eq!((allocations, bytes), (0, 0), "{label} 的稳态哈希分配");
}

#[test]
fn hash_animation_layers() {
    measure(
        "animation.layers",
        animation_layers(),
        0x7ad25120368a8169,
        |v: &mut AnimationLayers| &mut v.layers[0].weight,
    );
}

#[test]
fn hash_animation_states() {
    measure(
        "animation.state",
        animation_states(),
        0x95a1837ce6c4a925,
        |v: &mut AnimationState| &mut v.time,
    );
}

#[test]
fn hash_lod_levels() {
    measure(
        "render.lod",
        lods(),
        0xe5b155b5f041e325,
        |v: &mut LodGroup| &mut v.levels[0].max_distance,
    );
}
