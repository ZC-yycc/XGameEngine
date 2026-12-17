//! 变换操作回归：编辑器变换入口（视口 Gizmo / Inspector 数值框背后的 `transform_ops`）
//! 必须与无头共享计划 `xgc_world::plan_transform` 同解：父节点移动 / 旋转 / 缩放后，
//! 子节点与孙节点的 `GlobalTransform` 按父链重算；子节点世界位置、世界轴旋转换算回局部。
//!
//! 这些用例在旧实现（只写目标自身 `Transform`，且只在无父节点时写 `GlobalTransform`）
//! 下会红：子节点全局变换停在落盘旧值，编辑器视口与无头保存各说各话。

use xgc_base::EntityId;
use xgc_editor::EditorState;
use xgc_reflect::{Component, Value};
use xgc_world::{plan_transform, GlobalTransform, Name, Parent, Transform, TransformIntent, World};

const Y90: [f32; 4] = [0.0, 0.707_106_77, 0.0, 0.707_106_77];
const Y180: [f32; 4] = [0.0, 1.0, 0.0, 0.0];

struct Chain {
    editor: EditorState,
    parent: EntityId,
    child: EntityId,
    grandchild: EntityId,
}

fn transform(position: [f32; 3]) -> Transform {
    Transform {
        position,
        rotation: [0.0, 0.0, 0.0, 1.0],
        scale: [1.0; 3],
    }
}

/// 父（可指定初始位置与朝向）→ 子（局部 `(1,0,0)`）→ 孙（局部 `(0,2,0)`）。
/// 子与孙的 `GlobalTransform` 按父链算好：这是「保存前的正常场景」形态，
/// 变换后的期望值可以直接与它对比；过期全局的修复由 `stale_chain` 单独钉住。
fn chain(parent_position: [f32; 3], parent_rotation: [f32; 4]) -> Chain {
    let mut world = World::new();
    let parent_global = GlobalTransform {
        position: parent_position,
        rotation: parent_rotation,
        scale: [1.0; 3],
    };
    let parent_key = world.spawn((
        Name {
            value: "parent".into(),
        },
        Transform {
            position: parent_position,
            rotation: parent_rotation,
            scale: [1.0; 3],
        },
        parent_global,
    ));
    let parent = world.entity(parent_key).unwrap();
    let child_local = transform([1.0, 0.0, 0.0]);
    let child_global = GlobalTransform::compose(&parent_global, &child_local);
    let child_key = world.spawn((
        Name {
            value: "child".into(),
        },
        child_local,
        Parent { entity: parent },
        child_global,
    ));
    let child = world.entity(child_key).unwrap();
    let grandchild_local = transform([0.0, 2.0, 0.0]);
    let grandchild_global = GlobalTransform::compose(&child_global, &grandchild_local);
    let grandchild_key = world.spawn((
        Name {
            value: "grandchild".into(),
        },
        grandchild_local,
        Parent { entity: child },
        grandchild_global,
    ));
    let grandchild = world.entity(grandchild_key).unwrap();
    Chain {
        editor: EditorState::new(world),
        parent,
        child,
        grandchild,
    }
}

/// 与 `chain` 同构，但子 / 孙的 `GlobalTransform` 停在过期值（旧实现落盘的典型形态）。
fn stale_chain(parent_position: [f32; 3], parent_rotation: [f32; 4]) -> Chain {
    let mut world = World::new();
    let parent_key = world.spawn((
        Name {
            value: "parent".into(),
        },
        Transform {
            position: parent_position,
            rotation: parent_rotation,
            scale: [1.0; 3],
        },
        GlobalTransform {
            position: parent_position,
            rotation: parent_rotation,
            scale: [1.0; 3],
        },
    ));
    let parent = world.entity(parent_key).unwrap();
    let child_key = world.spawn((
        Name {
            value: "child".into(),
        },
        transform([1.0, 0.0, 0.0]),
        Parent { entity: parent },
        GlobalTransform::default(),
    ));
    let child = world.entity(child_key).unwrap();
    let grandchild_key = world.spawn((
        Name {
            value: "grandchild".into(),
        },
        transform([0.0, 2.0, 0.0]),
        Parent { entity: child },
        GlobalTransform::default(),
    ));
    let grandchild = world.entity(grandchild_key).unwrap();
    Chain {
        editor: EditorState::new(world),
        parent,
        child,
        grandchild,
    }
}

fn global(editor: &EditorState, id: EntityId) -> GlobalTransform {
    *editor
        .world()
        .get::<GlobalTransform>(editor.world().key(id).unwrap())
        .unwrap()
}

fn transform_of(editor: &EditorState, id: EntityId) -> Transform {
    *editor
        .world()
        .get::<Transform>(editor.world().key(id).unwrap())
        .unwrap()
}

fn assert_vec3(actual: [f32; 3], expected: [f32; 3], label: &str) {
    for axis in 0..3 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-4,
            "{label}：期望 {expected:?}，实际 {actual:?}"
        );
    }
}

fn assert_quat(actual: [f32; 4], expected: [f32; 4], label: &str) {
    for axis in 0..4 {
        assert!(
            (actual[axis] - expected[axis]).abs() < 1e-4,
            "{label}：期望 {expected:?}，实际 {actual:?}"
        );
    }
}

#[test]
fn moving_parent_recomputes_child_and_grandchild_globals() {
    let mut scene = chain([0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
    scene
        .editor
        .set_entity_position(scene.parent, [5.0, 1.0, -2.0])
        .unwrap();

    assert_vec3(
        global(&scene.editor, scene.parent).position,
        [5.0, 1.0, -2.0],
        "父全局位置",
    );
    assert_vec3(
        global(&scene.editor, scene.child).position,
        [6.0, 1.0, -2.0],
        "子全局位置",
    );
    assert_vec3(
        global(&scene.editor, scene.grandchild).position,
        [6.0, 3.0, -2.0],
        "孙全局位置",
    );
    assert_eq!(
        scene.editor.entity_position(scene.child),
        Some([6.0, 1.0, -2.0]),
        "编辑器读取的子节点世界位置应与重算后的 GlobalTransform 一致"
    );
    // 只动位置：子 / 孙的局部变换与朝向、缩放原样保留。
    assert_eq!(
        transform_of(&scene.editor, scene.child),
        transform([1.0, 0.0, 0.0])
    );
    assert_vec3(
        transform_of(&scene.editor, scene.parent).position,
        [5.0, 1.0, -2.0],
        "父局部位置",
    );
}

#[test]
fn rotating_parent_recomputes_children_and_keeps_local_transforms() {
    let mut scene = chain([0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
    scene
        .editor
        .rotate_entity(scene.parent, [0.0, 1.0, 0.0], 90.0)
        .unwrap();

    // 绕 Y 轴 +90° 把局部 +X 转到 -Z：子节点世界位置 (1,0,0) → (0,0,-1)，孙 (0,2,0) 不动。
    assert_vec3(
        global(&scene.editor, scene.child).position,
        [0.0, 0.0, -1.0],
        "子全局位置",
    );
    assert_quat(
        global(&scene.editor, scene.child).rotation,
        Y90,
        "子全局朝向",
    );
    assert_vec3(
        global(&scene.editor, scene.grandchild).position,
        [0.0, 2.0, -1.0],
        "孙全局位置",
    );
    assert_quat(
        global(&scene.editor, scene.grandchild).rotation,
        Y90,
        "孙全局朝向",
    );
    // 局部变换不能被子节点重算污染。
    assert_eq!(
        transform_of(&scene.editor, scene.child),
        transform([1.0, 0.0, 0.0])
    );
    assert_eq!(
        transform_of(&scene.editor, scene.grandchild),
        transform([0.0, 2.0, 0.0])
    );
    assert_quat(
        transform_of(&scene.editor, scene.parent).rotation,
        Y90,
        "父局部朝向",
    );
}

#[test]
fn scaling_parent_recomputes_children_globals() {
    let mut scene = chain([0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
    scene
        .editor
        .set_entity_scale(scene.parent, [2.0, 3.0, 4.0])
        .unwrap();

    assert_vec3(
        global(&scene.editor, scene.child).position,
        [2.0, 0.0, 0.0],
        "子全局位置",
    );
    assert_vec3(
        global(&scene.editor, scene.child).scale,
        [2.0, 3.0, 4.0],
        "子全局缩放",
    );
    assert_vec3(
        global(&scene.editor, scene.grandchild).position,
        [2.0, 6.0, 0.0],
        "孙全局位置",
    );
    assert_vec3(
        global(&scene.editor, scene.grandchild).scale,
        [2.0, 3.0, 4.0],
        "孙全局缩放",
    );
    // 局部缩放不变：只改父节点，子节点局部保持 (1,1,1)。
    assert_eq!(transform_of(&scene.editor, scene.child).scale, [1.0; 3]);
}

#[test]
fn child_world_position_and_world_axis_rotation_are_converted_through_parent() {
    // 父在 (10,0,0)、绕 Y +90°、单位缩放；子局部 (1,0,0) → 真实世界 (10,0,-1)。
    let mut scene = chain([10.0, 0.0, 0.0], Y90);
    assert_vec3(
        global(&scene.editor, scene.child).position,
        [10.0, 0.0, -1.0],
        "初始子全局位置",
    );

    // 把子节点世界位置放到 (10,0,-3)：局部应换算成 (3,0,0)，而不是把世界值直接写进局部。
    scene
        .editor
        .set_entity_position(scene.child, [10.0, 0.0, -3.0])
        .unwrap();
    assert_vec3(
        transform_of(&scene.editor, scene.child).position,
        [3.0, 0.0, 0.0],
        "子局部位置（世界位置经父变换逆换算）",
    );
    assert_vec3(
        global(&scene.editor, scene.child).position,
        [10.0, 0.0, -3.0],
        "子全局位置",
    );

    // 再绕世界 Y 轴 +90°：子世界朝向 90° → 180°，局部朝向应为 90°，而不是直接 180°。
    scene
        .editor
        .rotate_entity(scene.child, [0.0, 1.0, 0.0], 90.0)
        .unwrap();
    assert_quat(
        transform_of(&scene.editor, scene.child).rotation,
        Y90,
        "子局部朝向（世界轴增量换算回父空间）",
    );
    assert_quat(
        global(&scene.editor, scene.child).rotation,
        Y180,
        "子全局朝向",
    );
    assert_vec3(
        transform_of(&scene.editor, scene.child).position,
        [3.0, 0.0, 0.0],
        "旋转不应改局部位置",
    );
}

#[test]
fn parent_chain_is_recomputed_from_locals_even_when_ancestor_globals_are_stale() {
    // 父 (10,0,0) 绕 Y 90°；子局部 (1,0,0) 但 Global 过期成 (0,0,0)；孙局部 (0,2,0)。
    let mut scene = stale_chain([10.0, 0.0, 0.0], Y90);
    let world_before = scene.editor.world().world_data();
    assert!(world_before
        .entities
        .iter()
        .find(|data| data.id == scene.child)
        .is_some_and(|data| data
            .components
            .iter()
            .any(|component| component.component == GlobalTransform::ID)));

    // 把孙节点放到世界 (12,2,-1)：先由局部重算父链，再把世界位置逆换算成孙的局部 (0,2,2)。
    scene
        .editor
        .set_entity_position(scene.grandchild, [12.0, 2.0, -1.0])
        .unwrap();

    assert_vec3(
        transform_of(&scene.editor, scene.grandchild).position,
        [0.0, 2.0, 2.0],
        "孙局部位置（经重算后的父链逆换算）",
    );
    assert_vec3(
        global(&scene.editor, scene.child).position,
        [10.0, 0.0, -1.0],
        "过期子全局被修正",
    );
    assert_vec3(
        global(&scene.editor, scene.grandchild).position,
        [12.0, 2.0, -1.0],
        "孙全局位置",
    );
}

#[test]
fn each_intent_only_rewrites_its_own_fields() {
    let mut scene = chain([1.0, 2.0, 3.0], Y90);

    scene
        .editor
        .set_entity_position(scene.parent, [4.0, 5.0, 6.0])
        .unwrap();
    assert_quat(
        transform_of(&scene.editor, scene.parent).rotation,
        Y90,
        "只动位置不应改朝向",
    );
    assert_eq!(
        transform_of(&scene.editor, scene.parent).scale,
        [1.0; 3],
        "只动位置不应改缩放"
    );

    scene
        .editor
        .rotate_entity(scene.parent, [0.0, 1.0, 0.0], 90.0)
        .unwrap();
    assert_vec3(
        transform_of(&scene.editor, scene.parent).position,
        [4.0, 5.0, 6.0],
        "只转朝向不应改位置",
    );
    assert_eq!(
        transform_of(&scene.editor, scene.parent).scale,
        [1.0; 3],
        "只转朝向不应改缩放"
    );

    scene
        .editor
        .set_entity_scale(scene.parent, [2.0, 2.0, 2.0])
        .unwrap();
    assert_vec3(
        transform_of(&scene.editor, scene.parent).position,
        [4.0, 5.0, 6.0],
        "只改缩放不应改位置",
    );
    assert_quat(
        transform_of(&scene.editor, scene.parent).rotation,
        Y180,
        "只改缩放不应改朝向",
    );
}

/// 旧实现先红的核心用例：编辑器三步（移动 / 旋转 / 缩放）与无头三步共享计划必须得到
/// 完全一致的 `WorldData`（含 revision、子节点 GlobalTransform 与命令级逆操作）。
#[test]
fn transform_ops_match_shared_headless_plan() {
    let mut editor_scene = chain([0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
    let mut headless = World::new();
    let parent = headless.spawn((
        Name {
            value: "parent".into(),
        },
        Transform::default(),
        GlobalTransform::default(),
    ));
    let parent_id = headless.entity(parent).unwrap();
    let child = headless.spawn((
        Name {
            value: "child".into(),
        },
        transform([1.0, 0.0, 0.0]),
        Parent { entity: parent_id },
        GlobalTransform::default(),
    ));
    let child_id = headless.entity(child).unwrap();
    headless.spawn((
        Name {
            value: "grandchild".into(),
        },
        transform([0.0, 2.0, 0.0]),
        Parent { entity: child_id },
        GlobalTransform::default(),
    ));

    // 编辑器：Gizmo 按下记一次 checkpoint，拖动三帧分别走位置 / 旋转 / 缩放 setter。
    editor_scene.editor.checkpoint();
    editor_scene
        .editor
        .set_entity_position(editor_scene.parent, [2.5, 1.5, -4.0])
        .unwrap();
    editor_scene
        .editor
        .rotate_entity(editor_scene.parent, [0.0, 1.0, 0.0], 90.0)
        .unwrap();
    editor_scene
        .editor
        .set_entity_scale(editor_scene.parent, [1.5, 2.0, 0.75])
        .unwrap();

    // 无头：同一组意图经共享计划展开成命令，再交 `World::plan` / `World::apply`。
    let intents = [
        TransformIntent::new(parent_id).position([2.5, 1.5, -4.0]),
        TransformIntent::new(parent_id).rotate([0.0, 1.0, 0.0], 90.0),
        TransformIntent::new(parent_id).scale([1.5, 2.0, 0.75]),
    ];
    for intent in &intents {
        let commands = plan_transform(&headless, intent).unwrap();
        assert!(!commands.is_empty(), "每一步变换都应产生命令");
        let plan = headless.plan(commands);
        assert!(
            plan.is_valid(),
            "共享计划应通过 World::plan 校验：{:?}",
            plan.diagnostics
        );
        headless.apply(&plan).unwrap();
    }

    assert_eq!(
        editor_scene.editor.world().revision(),
        headless.revision(),
        "三步入栈后 revision 应一致（编辑器三次 apply 对无头三次 plan）"
    );
    assert_eq!(
        editor_scene.editor.world().world_data(),
        headless.world_data(),
        "编辑器变换入口与无头共享计划必须逐字段一致"
    );

    // 再对一次「合并意图 = 三步顺序执行」的终态（revision 之外完全相同）。
    let mut combined = World::new();
    let parent = combined.spawn((
        Name {
            value: "parent".into(),
        },
        Transform::default(),
        GlobalTransform::default(),
    ));
    let parent_id2 = combined.entity(parent).unwrap();
    let child = combined.spawn((
        Name {
            value: "child".into(),
        },
        transform([1.0, 0.0, 0.0]),
        Parent { entity: parent_id2 },
        GlobalTransform::default(),
    ));
    let child_id2 = combined.entity(child).unwrap();
    combined.spawn((
        Name {
            value: "grandchild".into(),
        },
        transform([0.0, 2.0, 0.0]),
        Parent { entity: child_id2 },
        GlobalTransform::default(),
    ));
    let intent = TransformIntent::new(parent_id2)
        .position([2.5, 1.5, -4.0])
        .rotate([0.0, 1.0, 0.0], 90.0)
        .scale([1.5, 2.0, 0.75]);
    let commands = plan_transform(&combined, &intent).unwrap();
    let plan = combined.plan(commands);
    assert!(
        plan.is_valid(),
        "合并意图应通过 World::plan 校验：{:?}",
        plan.diagnostics
    );
    combined.apply(&plan).unwrap();
    // 合并意图只推进一次 revision，三步各推进一次；实体级 revision 因此不同，
    // 这里只比「实体 ID + 组件数据」这一语义终态。
    let strip = |data: &xgc_world::WorldData| {
        data.entities
            .iter()
            .map(|entity| (entity.id, entity.components.clone()))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        strip(&combined.world_data()),
        strip(&headless.world_data()),
        "合并意图与三步顺序执行的终态实体应完全一致（逐实体 revision 除外）"
    );
}

#[test]
fn checkpoint_undo_and_redo_restore_parent_and_children_together() {
    let mut scene = chain([0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
    let before = scene.editor.world().world_data();

    scene.editor.checkpoint();
    scene
        .editor
        .set_entity_position(scene.parent, [5.0, 0.0, 0.0])
        .unwrap();
    scene
        .editor
        .rotate_entity(scene.parent, [0.0, 1.0, 0.0], 90.0)
        .unwrap();
    assert_vec3(
        global(&scene.editor, scene.child).position,
        [5.0, 0.0, -1.0],
        "拖拽后子全局位置",
    );

    assert!(scene.editor.undo().unwrap(), "一次撤销应覆盖整段拖拽");
    assert_eq!(
        scene.editor.world().world_data(),
        before,
        "撤销后父与子节点应一起回到拖拽前"
    );
    assert!(scene.editor.redo().unwrap());
    assert_vec3(
        global(&scene.editor, scene.child).position,
        [5.0, 0.0, -1.0],
        "重做后子全局位置",
    );
}

#[test]
fn inspector_transform_fields_use_shared_plan_and_keep_global_in_sync() {
    // Inspector 的 Transform 字段是局部值：改子节点局部位置后，世界位置应由父链重算。
    let mut scene = chain([10.0, 0.0, 0.0], Y90);
    scene
        .editor
        .edit_field(
            scene.child,
            Transform::ID.0,
            "position",
            Value::Vec3([3.0, 0.0, 0.0]),
        )
        .unwrap();
    assert_vec3(
        transform_of(&scene.editor, scene.child).position,
        [3.0, 0.0, 0.0],
        "Inspector 局部位置",
    );
    assert_vec3(
        global(&scene.editor, scene.child).position,
        [10.0, 0.0, -3.0],
        "Inspector 改局部位置后子全局位置",
    );

    // 一次字段编辑 = 一次撤销点：撤销应把局部与重算出的子 / 孙全局一起还原。
    assert!(scene.editor.undo().unwrap());
    assert_vec3(
        transform_of(&scene.editor, scene.child).position,
        [1.0, 0.0, 0.0],
        "撤销后子局部位置",
    );
    assert_vec3(
        global(&scene.editor, scene.child).position,
        [10.0, 0.0, -1.0],
        "撤销后子全局位置",
    );

    // 编辑父节点缩放字段：子 / 孙全局缩放与位置一并重算。
    scene
        .editor
        .edit_field(
            scene.parent,
            Transform::ID.0,
            "scale",
            Value::Vec3([2.0, 2.0, 2.0]),
        )
        .unwrap();
    assert_vec3(
        global(&scene.editor, scene.child).position,
        [10.0, 0.0, -2.0],
        "Inspector 改父缩放后子全局位置",
    );
    assert_vec3(
        global(&scene.editor, scene.child).scale,
        [2.0, 2.0, 2.0],
        "Inspector 改父缩放后子全局缩放",
    );
}

#[test]
fn invalid_transform_requests_fail_without_side_effects() {
    let mut scene = chain([0.0, 0.0, 0.0], [0.0, 0.0, 0.0, 1.0]);
    let before = scene.editor.world().world_data();

    assert_eq!(
        scene
            .editor
            .set_entity_position(EntityId::from_raw(999), [1.0, 0.0, 0.0]),
        Err("实体 999 不存在".to_string())
    );
    assert!(scene
        .editor
        .rotate_entity(EntityId::from_raw(999), [0.0, 1.0, 0.0], 10.0)
        .is_err());
    assert_eq!(scene.editor.world().world_data(), before);

    // 共享计划层面的参数冲突：世界/局部位置、局部四元数/世界轴增量互斥。
    let world = scene.editor.world();
    let both = TransformIntent::new(scene.parent)
        .position([1.0, 0.0, 0.0])
        .local_position([1.0, 0.0, 0.0]);
    assert!(plan_transform(world, &both).is_err());
    let two_rotations = TransformIntent::new(scene.parent)
        .rotation([0.0, 0.0, 0.0, 1.0])
        .rotate([0.0, 1.0, 0.0], 10.0);
    assert!(plan_transform(world, &two_rotations).is_err());
    let empty = TransformIntent::new(scene.parent);
    assert!(plan_transform(world, &empty).is_err());
    let nan = TransformIntent::new(scene.parent).position([f32::NAN, 0.0, 0.0]);
    assert!(plan_transform(world, &nan).is_err());

    // 零轴旋转沿用旧语义：静默 no-op，不改世界、不产生命令。
    let noop = TransformIntent::new(scene.parent).rotate([0.0, 0.0, 0.0], 45.0);
    assert!(plan_transform(world, &noop).unwrap().is_empty());
    // 非零轴旋转确实改变朝向（单轴旋转不够，这里同时验证只改朝向、不动位置）。
    // 注意：只动父节点的局部 `Transform.rotation`；子节点的 `GlobalTransform` 允许随之重算
    // （位置 / 朝向都会变），所以这里按「目标实体 + Transform 组件」限定字段。
    let rotate = TransformIntent::new(scene.parent).rotate([0.0, 1.0, 0.0], 90.0);
    let commands = plan_transform(world, &rotate).unwrap();
    assert!(commands.iter().all(|command| !matches!(
        command,
        xgc_world::Command::SetField { entity, component, field, .. }
            if *entity == scene.parent && *component == Transform::ID && field != "rotation"
    )));
    assert!(commands.iter().any(|command| matches!(
        command,
        xgc_world::Command::SetField { entity, component, field, .. }
            if *entity == scene.parent && *component == Transform::ID && field == "rotation"
    )));
}
