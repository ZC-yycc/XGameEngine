//! 旧端 `warn(ctx, msg)` / `error(ctx, msg)` 是非抛出日志；标准库 `error('msg')`
//! 与 `warn('@on')` 的既有语义必须保留。

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_base::EntityKey;
use xgc_script::ScriptRuntime;
use xgc_world::{Script, Transform, World};

struct Scripts(PathBuf);

impl Scripts {
    fn new(label: &str) -> Self {
        let nonce = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("xgc_script_{label}_{}_{nonce}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        Self(root)
    }

    fn write(&self, path: &str, source: &str) {
        std::fs::write(self.0.join(path), source).unwrap();
    }

    fn runtime(&self) -> ScriptRuntime {
        ScriptRuntime::new(&self.0)
    }
}

impl Drop for Scripts {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn run_single(label: &str, source: &str) -> (ScriptRuntime, World, EntityKey, Option<String>) {
    let scripts = Scripts::new(label);
    scripts.write("legacy.lua", source);
    let mut world = World::new();
    let entity = world.spawn((
        Transform::default(),
        Script {
            paths: vec!["legacy.lua".into()],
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
fn legacy_warn_and_error_log_without_raising() {
    let (runtime, world, entity, error) = run_single(
        "legacy_messages_ok",
        r#"
        function start(ctx)
            warn(ctx, 'legacy-warn-msg')
            error(ctx, 'legacy-error-msg')
            xgc.set(ctx.entity, 'core.transform', 'position', {x = 11, y = 0, z = 0})
        end
        function update(ctx)
            -- start 里的两条日志不能终止钩子；update 仍须正常执行。
            xgc.set(ctx.entity, 'core.transform', 'position', {x = 22, y = 0, z = 0})
        end
        "#,
    );
    assert!(error.is_none(), "旧签名 warn/error 不应让帧失败：{error:?}");
    assert_eq!(
        position(&world, entity),
        [22.0, 0.0, 0.0],
        "日志后的 start 写入与 update 都应生效"
    );
    assert_eq!(runtime.entity_count(), 1);
}

#[test]
fn standard_error_still_raises_after_the_legacy_wrapper() {
    let (_runtime, world, entity, error) = run_single(
        "standard_error_raises",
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
        "standard_warn_ok",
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
