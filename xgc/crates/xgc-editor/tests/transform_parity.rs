//! 三入口字节对表（编辑器侧）：在真实迁出项目副本上，走视口 Gizmo / Inspector 背后的
//! `transform_ops` 入口对同一父实体做移动 → 旋转 → 缩放三步并保存；脚本把保存后的场景字节
//! 与 MCP `edit.plan`+apply、JSON-RPC 的结果逐字节比对。
//!
//! 需要真实迁出副本，故默认 ignore；由 `tmp/xgc-m3-gaps/acceptance/verify_m3_transform.py` 驱动。

use std::path::PathBuf;

use xgc_base::EntityId;
use xgc_editor::EditorState;
use xgc_world::{GlobalTransform, Parent, Transform};

const PARENT: u64 = 13;
const CHILD: u64 = 14;
const GRANDCHILD: u64 = 15;
const MOVE: [f32; 3] = [2.5, 1.5, -4.0];
const SCALE: [f32; 3] = [1.5, 2.0, 0.75];

#[test]
#[ignore = "会保存真实迁出项目副本；由 verify_m3_transform.py 以 XGC_TRANSFORM_PARITY_PROJECT 驱动"]
fn transform_parity_migrated_project() {
    let project = PathBuf::from(
        std::env::var_os("XGC_TRANSFORM_PARITY_PROJECT").expect("须指定真实迁出项目副本"),
    );
    let mut state = EditorState::open(&project).unwrap();
    let parent = EntityId::from_raw(PARENT);
    let child = EntityId::from_raw(CHILD);
    let grandchild = EntityId::from_raw(GRANDCHILD);
    // 夹具契约自检：父节点 13 下面挂着 14、15 两个后代；否则三入口对的是另一棵树。
    assert_eq!(
        state
            .world()
            .get::<Parent>(state.world().key(child).unwrap())
            .map(|parent| parent.entity),
        Some(parent),
        "实体 14 的父节点应为 13"
    );
    assert_eq!(
        state
            .world()
            .get::<Parent>(state.world().key(grandchild).unwrap())
            .map(|parent| parent.entity),
        Some(child),
        "实体 15 的父节点应为 14"
    );
    assert_eq!(
        state.world().revision(),
        1,
        "真实迁出副本应从 revision 1 开始"
    );

    state.select(Some(parent));
    // 与视口 Gizmo 拖拽相同：按下记一次 checkpoint，拖动三帧分别走位置 / 旋转 / 缩放入口。
    state.checkpoint();
    state.set_entity_position(parent, MOVE).unwrap();
    state.rotate_entity(parent, [0.0, 1.0, 0.0], 90.0).unwrap();
    state.set_entity_scale(parent, SCALE).unwrap();

    // 旧实现先红点：父节点移动 / 旋转 / 缩放后子节点 GlobalTransform 未重算，仍停在落盘旧值；
    // 视口里父节点动了、子节点留在原地，保存后的字节也与无头入口不同。
    let child_global = *state
        .world()
        .get::<GlobalTransform>(state.world().key(child).unwrap())
        .unwrap();
    assert!(
        (child_global.position[0] - 2.5).abs() < 1e-4,
        "父节点变换后子节点世界位置未按父链重算：{:?}",
        child_global.position
    );
    assert!(
        (child_global.position[1] - 3.6).abs() < 1e-3,
        "子节点世界 Y 应为 3.6：{:?}",
        child_global.position
    );
    assert!(
        (child_global.position[2] + 4.0).abs() < 1e-4,
        "子节点世界 Z 应为 -4.0：{:?}",
        child_global.position
    );
    let grandchild_global = *state
        .world()
        .get::<GlobalTransform>(state.world().key(grandchild).unwrap())
        .unwrap();
    assert!(
        (grandchild_global.position[1] - 5.2).abs() < 1e-3,
        "孙节点世界 Y 应为 5.2：{:?}",
        grandchild_global.position
    );
    assert!(
        (grandchild_global.position[2] + 4.0).abs() < 1e-4,
        "孙节点世界 Z 应为 -4.0：{:?}",
        grandchild_global.position
    );

    // 只动局部：父节点局部四元数 / 子节点局部位置不被全局重算污染。
    let parent_transform = *state
        .world()
        .get::<Transform>(state.world().key(parent).unwrap())
        .unwrap();
    assert!(
        (parent_transform.rotation[1] - 0.707_106_77).abs() < 1e-4,
        "父节点局部朝向应为 Y +90°：{:?}",
        parent_transform.rotation
    );
    let child_transform = *state
        .world()
        .get::<Transform>(state.world().key(child).unwrap())
        .unwrap();
    assert!(
        (child_transform.position[1] - 1.05).abs() < 1e-3,
        "子节点局部位置不应被父节点重算改动：{:?}",
        child_transform.position
    );

    state.save().unwrap();
    assert!(!state.is_dirty());
    assert_eq!(state.world().revision(), 4, "三步变换后 revision 应为 4");
    println!("editor saved scene: {:?}", state.path());
}
