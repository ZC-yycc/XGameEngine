//! 旧端销毁契约：本步已销毁（pending destroy）的实体不再收到残余生命周期钩子，
//! 链式销毁每环仍恰好一次且按顺序；重复 destroy 不重复通知。
//!
//! 记录方式：每个链接把 S/U/F/C 追加到**自己专属的观察者实体**的 UI 文本（实体销毁后
//! 自身组件不可读，观察者存活）；`on_destroy` / `on_anim_event` 追加到日志实体。
//! 每个观察者只有一个写者，避免跨实体同帧追加时各自命令队列互相覆盖。

use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};

use xgc_base::EntityKey;
use xgc_script::ScriptRuntime;
use xgc_world::{CollisionEvent, FiredAnimEvent, Script, Transform, UiElement, World};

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

fn mounts(paths: &[&str]) -> Script {
    Script {
        paths: paths.iter().map(|path| (*path).into()).collect(),
    }
}

fn self_text(world: &World, key: EntityKey) -> String {
    world
        .get::<UiElement>(key)
        .map(|element| element.text.clone())
        .unwrap_or_default()
}

#[test]
fn residual_hooks_are_skipped_and_chain_fires_once_in_order() {
    let scripts = Scripts::new("destroy_chain_hooks");
    let mut world = World::new();
    let log = world.spawn((UiElement::default(),));
    let log_id = world.entity(log).unwrap().raw();
    // 每个链接一个专属观察者，实体本身销毁后仍可读回它收到的钩子。
    let observers: Vec<_> = (0..8)
        .map(|_| world.spawn((UiElement::default(),)))
        .collect();
    let links: Vec<_> = (0..8)
        .map(|_| {
            world.spawn((
                Transform::default(),
                UiElement::default(),
                mounts(&["chain.lua"]),
            ))
        })
        .collect();
    let ids: Vec<u64> = links
        .iter()
        .map(|&key| world.entity(key).unwrap().raw())
        .collect();
    assert!(
        ids.windows(2).all(|pair| pair[1] == pair[0] + 1),
        "链接实体应连续分配 ID：{ids:?}"
    );
    let first = ids[0];
    let last = ids[7];
    let observer_base = world.entity(observers[0]).unwrap().raw();

    scripts.write(
        "chain.lua",
        &format!(
            r#"
local LOG, FIRST, LAST, OBS_BASE = {log_id}, {first}, {last}, {observer_base}
local function mark_self(ctx, tag)
    local me = self_id(ctx)
    local obs = OBS_BASE + me - FIRST
    ui_set_text(ctx, obs, ui_text(ctx, obs) .. tag)
end
local function mark_log(ctx, tag)
    ui_set_text(ctx, LOG, ui_text(ctx, LOG) .. tag .. ';')
end
function start(ctx)
    local me = self_id(ctx)
    mark_self(ctx, 'S')
    if me == FIRST then destroy(ctx, me + 1) end
end
function update(ctx)
    mark_self(ctx, 'U')
end
function fixed_update(ctx)
    mark_self(ctx, 'F')
end
function on_collision_enter(ctx, _other)
    mark_self(ctx, 'C')
end
function on_anim_event(ctx, name)
    mark_log(ctx, 'E' .. self_id(ctx) .. name)
end
function on_destroy(ctx)
    local me = self_id(ctx)
    mark_log(ctx, 'D' .. me)
    if me < LAST then destroy(ctx, me + 1) end
end
"#
        ),
    );
    let mut runtime = scripts.runtime();
    // 第一条 start 已销毁第二个链接；同一帧给它排碰撞与动画事件，验证残余钩子同样跳过。
    world.push_collision_event(CollisionEvent {
        entity: world.entity(links[1]).unwrap(),
        other: world.entity(links[0]).unwrap(),
        enter: true,
    });
    world.push_animation_event(FiredAnimEvent {
        entity: world.entity(links[1]).unwrap(),
        name: "hit".into(),
    });
    for frame in 1..=10 {
        runtime.run_frame(&mut world, 1.0 / 60.0);
        let error = runtime.take_error();
        assert!(error.is_none(), "第 {frame} 帧失败：{error:?}");
    }

    // 销毁日志：第二环起每帧通知一个，严格按实体顺序且各一次；被销毁者没有残余事件。
    let log_text = self_text(&world, log);
    let tokens: Vec<&str> = log_text
        .split(';')
        .filter(|token| !token.is_empty())
        .collect();
    let expected_destroyed: Vec<String> = ids[1..].iter().map(|id| format!("D{id}")).collect();
    let expected_destroyed: Vec<&str> = expected_destroyed.iter().map(String::as_str).collect();
    assert_eq!(
        destroyed(&tokens),
        expected_destroyed,
        "销毁顺序/次数不符：{log_text}"
    );
    assert!(
        !tokens.iter().any(|token| token.starts_with('E')),
        "被销毁实体不应收到 on_anim_event：{log_text}"
    );

    // 链头始终存活：start 只跑一次，之后每帧 update/fixed。
    assert_eq!(
        self_text(&world, observers[0]),
        format!("SUF{}", "UF".repeat(9))
    );
    // 第二个链接在 start 阶段就被销毁：start/update/fixed/碰撞/动画钩子全不派发。
    assert_eq!(
        self_text(&world, observers[1]),
        "",
        "被销毁实体仍收到残余钩子"
    );
    // 第 i 个链接（0 起，i>=2）在第 i 帧被上一环 on_destroy 销毁：存活帧为 1..=i-1。
    for (index, &observer) in observers.iter().enumerate().take(8).skip(2) {
        let expected = format!("SUF{}", "UF".repeat(index - 2));
        assert_eq!(
            self_text(&world, observer),
            expected,
            "链接 index={index} 的钩子记录不符"
        );
    }

    // 链尾之后只剩链头；世界里的脚本组件也只剩链头。
    assert_eq!(runtime.entity_count(), 1);
    assert!(world.get::<Script>(links[0]).is_some());
    for &link in &links[1..] {
        assert!(world.get::<Script>(link).is_none());
    }
}

fn destroyed<'a>(tokens: &'a [&'a str]) -> Vec<&'a str> {
    tokens
        .iter()
        .copied()
        .filter(|token| token.starts_with('D'))
        .collect()
}

#[test]
fn duplicate_destroy_notifies_once_and_skips_the_targets_hooks() {
    let scripts = Scripts::new("duplicate_destroy");
    let mut world = World::new();
    let log = world.spawn((UiElement::default(),));
    let log_id = world.entity(log).unwrap().raw();
    let observers: Vec<_> = (0..3)
        .map(|_| world.spawn((UiElement::default(),)))
        .collect();
    let links: Vec<_> = (0..3)
        .map(|_| {
            world.spawn((
                Transform::default(),
                UiElement::default(),
                mounts(&["double.lua"]),
            ))
        })
        .collect();
    let ids: Vec<u64> = links
        .iter()
        .map(|&key| world.entity(key).unwrap().raw())
        .collect();
    let (first, second, last) = (ids[0], ids[1], ids[2]);
    let observer_base = world.entity(observers[0]).unwrap().raw();

    scripts.write(
        "double.lua",
        &format!(
            r#"
local LOG, FIRST, SECOND, LAST, OBS_BASE = {log_id}, {first}, {second}, {last}, {observer_base}
local function mark_self(ctx, tag)
    local obs = OBS_BASE + self_id(ctx) - FIRST
    ui_set_text(ctx, obs, ui_text(ctx, obs) .. tag)
end
function start(ctx)
    local me = self_id(ctx)
    mark_self(ctx, 'S')
    if me == FIRST then
        destroy(ctx, SECOND)
        destroy(ctx, SECOND)
    end
    if me == LAST then destroy(ctx, SECOND) end
end
function update(ctx)
    mark_self(ctx, 'U')
end
function on_destroy(ctx)
    ui_set_text(ctx, LOG, ui_text(ctx, LOG) .. 'D' .. self_id(ctx) .. ';')
end
"#
        ),
    );
    let mut runtime = scripts.runtime();
    for frame in 1..=4 {
        runtime.run_frame(&mut world, 1.0 / 60.0);
        let error = runtime.take_error();
        assert!(error.is_none(), "第 {frame} 帧失败：{error:?}");
    }

    let log_text = self_text(&world, log);
    let tokens: Vec<&str> = log_text
        .split(';')
        .filter(|token| !token.is_empty())
        .collect();
    let expected = format!("D{second}");
    assert_eq!(
        destroyed(&tokens),
        vec![expected.as_str()],
        "重复 destroy 只通知一次：{log_text}"
    );

    assert_eq!(
        self_text(&world, observers[0]),
        "SUUUU",
        "首实体应收到 1 次 start、4 次 update"
    );
    assert_eq!(
        self_text(&world, observers[2]),
        "SUUUU",
        "末实体应收到 1 次 start、4 次 update"
    );
    assert_eq!(
        self_text(&world, observers[1]),
        "",
        "被重复销毁的实体不应收到 start/update"
    );

    assert_eq!(runtime.entity_count(), 2);
    assert!(world.get::<Script>(links[1]).is_none());
    assert!(world.get::<Script>(links[0]).is_some());
    assert!(world.get::<Script>(links[2]).is_some());
}
