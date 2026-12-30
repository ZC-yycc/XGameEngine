use xgc_reflect::reflect_methods;
use xgc_world::{Component, MethodAccess, Transform, Value, World};

#[derive(Clone, Default, Component)]
#[component(id = 0x3388, name = "test.health", methods)]
struct Health {
    hp: f32,
}

#[reflect_methods]
impl Health {
    #[xgc_function(script)]
    pub fn damage(&mut self, amount: f32) -> f32 {
        self.hp -= amount;
        self.hp
    }
    #[xgc_function]
    fn dead(&self) -> bool {
        self.hp <= 0.
    }
    pub fn hidden(&self) -> bool {
        self.dead()
    }
}

#[test]
fn custom_method_plans_once_and_reverts() {
    let mut world = World::new();
    world.register_component::<Health>();
    let key = world.spawn((Health { hp: 10. },));
    let id = world.entity(key).unwrap();
    let registry = world.registry();
    let schema = registry.by_name("test.health").unwrap();
    assert_eq!(schema.methods.len(), 2);
    assert_eq!(schema.methods[0].returns.as_ref().unwrap().ty, "f32");
    assert!(!world.get::<Health>(key).unwrap().hidden());
    let rev = world.revision();
    for args in [
        vec![],
        vec![Value::F64(f64::NAN)],
        vec![Value::I64(5)],
        vec![Value::F64(f64::MAX)],
        vec![Value::F64(1.); 2],
    ] {
        assert!(world.invoke(id, "test.health", "damage", &args).is_err());
    }
    assert!(world.invoke(id, "test.health", "hidden", &[]).is_err());
    assert!(world
        .plan_method(
            id,
            Health::ID,
            "damage",
            &[Value::F64(5.)],
            MethodAccess::Agent
        )
        .is_err());
    let call = world
        .plan_method(
            id,
            Health::ID,
            "damage",
            &[Value::F64(10.)],
            MethodAccess::Script,
        )
        .unwrap();
    assert_eq!(call.result, Some(Value::F64(0.)));
    assert_eq!(world.revision(), rev);
    let tx = world.apply(&world.plan(call.commands)).unwrap();
    let changed = world.revision();
    assert_eq!(
        world.invoke(id, "test.health", "dead", &[]).unwrap(),
        Some(Value::Bool(true))
    );
    assert_eq!(world.revision(), changed);
    world.revert(&tx).unwrap();
    assert_eq!(world.get::<Health>(key).unwrap().hp, 10.);
}

#[test]
fn transform_invocation_is_atomic() {
    let mut world = World::new();
    let key = world.spawn((Transform::default(),));
    let id = world.entity(key).unwrap();
    let delta = Value::Vec3([1., 2., 3.]);
    world
        .invoke(
            id,
            "core.transform",
            "translate",
            std::slice::from_ref(&delta),
        )
        .unwrap();
    assert_eq!(
        world
            .invoke(id, "core.transform", "local_position", &[])
            .unwrap(),
        Some(delta)
    );
    world.get_mut::<Transform>(key).unwrap().position[0] = f32::MAX;
    assert!(world
        .invoke(
            id,
            "core.transform",
            "translate",
            &[Value::Vec3([f32::MAX as f64, 1., 1.])]
        )
        .is_err());
    assert_eq!(
        world.get::<Transform>(key).unwrap().position,
        [f32::MAX, 2., 3.]
    );
}

#[test]
fn prefab_actions_keep_external_targets_and_move_local_ones() {
    use xgc_base::EntityId;
    use xgc_world::{remap_parent, Actions, ComponentData, EntityData, MethodAction};
    let local = EntityId::from_raw(4);
    let mapped = EntityId::from_raw(40);
    let mut entity = EntityData::new(EntityId::from_raw(1));
    let mut actions = Actions {
        bindings: vec![
            MethodAction {
                target: local,
                ..Default::default()
            },
            MethodAction {
                target: EntityId::from_raw(5),
                ..Default::default()
            },
        ],
    };
    entity
        .components
        .push(ComponentData::from_component(&actions));
    remap_parent(&mut entity, &[(local, mapped)].into());
    actions.bindings[0].target = mapped;
    assert_eq!(entity.components, [ComponentData::from_component(&actions)]);
}

#[test]
fn discovers_only_exported_methods() {
    let doc = serde_json::to_value(xgc_world::builtin_registry().schema()).unwrap();
    let transform = doc["types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "core.transform")
        .unwrap();
    let methods = transform["methods"]
        .as_array()
        .expect("missing component method catalog");
    let translate = methods.iter().find(|m| m["name"] == "translate").unwrap();
    assert_eq!(translate["parameters"][0]["ty"], "vec3");
    assert_eq!(translate["parameters"][0]["name"], "delta");
    assert_eq!(translate["mutable"], true);
    assert!(translate["returns"].is_null());
    assert!(!methods.iter().any(|m| m["name"] == "set_field"));
}
