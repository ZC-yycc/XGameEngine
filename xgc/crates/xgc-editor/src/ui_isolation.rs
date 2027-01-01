//! 通过真实控件实例检查工程目录和世界隔离。控件库不接触游戏世界。
use xgc_reflect::{FieldPath, Value};
use xgc_ui::{Button, Container, NumberBox, WidgetTree};

fn assert_world_isolated(world: &xgc_world::World) {
    let snapshot = world.world_data();
    let hash = world.state_hash();
    let catalog = || serde_json::to_vec(&world.registry().schema()).unwrap();
    let before = catalog();
    let mut tree = WidgetTree::new();
    let panel = tree.mount(tree.root(), Container::default()).unwrap();
    let button = tree.mount(panel, Button::new("Save")).unwrap();
    let number = tree.mount(panel, NumberBox::default()).unwrap();
    tree.write(
        button,
        &FieldPath::parse("button.label").unwrap(),
        Value::String("Apply".into()),
    )
    .unwrap();
    tree.invoke(number, "increment", &[]).unwrap();
    for id in [panel, button, number] {
        assert!(world
            .registry()
            .by_name(&tree.schema(id).unwrap().name)
            .is_none());
    }
    tree.destroy(panel).unwrap();
    assert!(catalog() == before, "控件改变了组件目录");
    assert_eq!(world.world_data(), snapshot);
    assert_eq!(world.state_hash(), hash);
}

#[test]
fn registration_leaves_builtin_ids_and_world_unchanged() {
    let catalog = || serde_json::to_vec(&xgc_world::builtin_registry().schema()).unwrap();
    let before = catalog();
    let state = crate::EditorState::demo();
    assert!(!state.world().is_empty());
    assert_world_isolated(state.world());
    assert!(catalog() == before, "内置组件声明或顺序改变");
}

#[cfg(windows)]
#[test]
fn registration_does_not_change_project_plugins_or_their_columns() {
    use crate::fixtures::plugins::{plugin_sources, write_project, SPINNER};
    use crate::fixtures::{invoke_mcp, project::SCENE};
    use crate::scratch::Scratch;
    use serde_json::{json, Value as Json};
    use xgc_agent::Mcp;
    use xgc_store::ProjectSession;

    let temp = Scratch::new();
    write_project(&temp.0);
    let files = plugin_sources(&temp.0);
    let session = ProjectSession::open(&temp.0).unwrap();
    let catalog = || serde_json::to_vec(&session.project_components().registry().schema()).unwrap();
    let before = catalog();
    let state = crate::EditorState::open(&temp.0).unwrap();
    let world = state.world();
    let registry = world.registry();
    assert_eq!(registry.by_name("behaviors.spinner").unwrap().id, SPINNER.0);
    assert_eq!(
        registry.schema().types.len(),
        xgc_world::builtin_registry().schema().types.len() + 2
    );
    let mut mcp = Mcp::new();
    invoke_mcp(&mut mcp, "world_load", json!({"path":temp.0.join(SCENE)}));
    let snapshot = |mcp: &mut Mcp| {
        let schema = invoke_mcp(mcp, "engine_describe", Json::Null);
        let digest = invoke_mcp(mcp, "world_digest", Json::Null);
        (schema, digest)
    };
    let original = snapshot(&mut mcp);
    assert_eq!(
        original.0["components"]["types"].as_array().unwrap().len(),
        registry.schema().types.len()
    );
    assert_world_isolated(world);
    assert!(snapshot(&mut mcp) == original, "MCP 的组件或世界摘要改变");
    assert!(catalog() == before, "插件登记改变");
    let reopened = crate::EditorState::open(&temp.0).unwrap();
    assert!(serde_json::to_vec(&reopened.world().registry().schema()).unwrap() == before);
    assert_eq!(reopened.world().state_hash(), world.state_hash());
    assert!(plugin_sources(&temp.0) == files);
}
