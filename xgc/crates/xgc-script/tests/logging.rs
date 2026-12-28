//! 带 `ctx` 的 `warn` 和 `error` 只写日志。标准库 `error('msg')` 仍然抛错，
//! `warn('@on')` 仍控制警告开关。

mod support;
use support::Scratch;

use xgc_base::EntityKey;
use xgc_script::ScriptRuntime;
use xgc_world::{Script, Transform, World};

fn run_single(source: &str) -> (ScriptRuntime, World, EntityKey, Option<String>) {
    let scripts = Scratch::with_sources(&[("entity.lua", source)]);
    let mut world = World::new();
    let entity = world.spawn((
        Transform::default(),
        Script {
            paths: vec!["entity.lua".into()],
        },
    ));
    let mut runtime = scripts.runtime();
    runtime.run_frame(&mut world, 1.0 / 60.0);
    let error = runtime.take_error();
    (runtime, world, entity, error)
}

fn position(world: &World, entity: EntityKey) -> [f32; 3] {
    world
        .get::<Transform>(entity)
        .expect("实体仍有 Transform")
        .position
}

#[test]
fn entity_warn_and_error_log_without_raising() {
    let (runtime, world, entity, error) = run_single(
        r#"
        function start(ctx)
            warn(ctx, 'entity-warn-msg')
            error(ctx, 'entity-error-msg')
            xgc.set(ctx.entity, 'core.transform', 'position', {x = 11, y = 0, z = 0})
        end
        function update(ctx)
            -- start 里的两条日志不能终止钩子；update 仍须正常执行。
            xgc.set(ctx.entity, 'core.transform', 'position', {x = 22, y = 0, z = 0})
        end
        "#,
    );
    assert!(
        error.is_none(),
        "带 ctx 的 warn/error 不应让帧失败：{error:?}"
    );
    assert_eq!(
        position(&world, entity),
        [22.0, 0.0, 0.0],
        "日志后的 start 写入与 update 都应生效"
    );
    assert_eq!(runtime.entity_count(), 1);
}

#[test]
fn standard_error_still_raises_after_the_entity_wrapper() {
    let (_runtime, world, entity, error) = run_single(
        r#"
        function start(ctx)
            error('standard-boom')
            xgc.set(ctx.entity, 'core.transform', 'position', {x = 5, y = 0, z = 0})
        end
        "#,
    );
    let error = error.expect("标准 error('msg') 仍应抛出并让帧失败");
    assert!(error.contains("standard-boom"), "{error}");
    assert_eq!(
        position(&world, entity),
        [0.0, 0.0, 0.0],
        "error 之后的写入不应执行"
    );
}

#[test]
fn standard_warn_control_and_messages_are_preserved() {
    let (_runtime, world, entity, error) = run_single(
        r#"
        function start(ctx)
            warn('@on')
            warn('std-warn-ok')
            xgc.set(ctx.entity, 'core.transform', 'position', {x = 3, y = 0, z = 0})
        end
        "#,
    );
    assert!(
        error.is_none(),
        "标准 warn('@on')/warn('msg') 不应失败：{error:?}"
    );
    assert_eq!(position(&world, entity), [3.0, 0.0, 0.0]);
}
