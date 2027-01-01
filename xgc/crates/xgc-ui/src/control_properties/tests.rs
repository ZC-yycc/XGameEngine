//! 一个普通滑块贯穿描述、路径与方法测试。
use super::{ControlType, FieldPath, Value};
use xgc_reflect::{reflect_methods, FieldType, ReflectValue};

#[derive(Clone, Debug, Default, PartialEq, ReflectValue)]
struct Metrics {
    width: f32,
}

#[derive(Clone, Debug, Default, PartialEq, ReflectValue)]
struct Style {
    #[field(range = (0.0, 1.0), step = 0.05)]
    opacity: f32,
    #[field(read_only)]
    measured: Metrics,
}

#[derive(Clone, Debug, Default, PartialEq, ReflectValue)]
struct Tick {
    #[field(range = (0.0, 1.0))]
    position: f32,
}

// 枚举按现有反射协议投影，分支描述同时用于路径和默认值。
#[derive(Clone, Debug, PartialEq)]
enum Width {
    Pixels(f32),
    Percent(u32),
}

impl Default for Width {
    fn default() -> Self {
        Self::Pixels(120.0)
    }
}

impl ReflectValue for Width {
    fn field_type() -> FieldType {
        FieldType::Enum(vec![
            f32::descriptor("Pixels", &120.0).range(0.0, 4096.0),
            u32::descriptor("Percent", &100).range(0.0, 100.0),
        ])
    }

    fn to_value(&self) -> Value {
        let (variant, payload) = match self {
            Self::Pixels(v) => ("Pixels", v.to_value()),
            Self::Percent(v) => ("Percent", v.to_value()),
        };
        Value::Enum {
            variant: variant.into(),
            payload: Box::new(payload),
        }
    }

    fn from_value(value: &Value) -> Result<Self, String> {
        if let Value::Enum { variant, payload } = value {
            match variant.as_str() {
                "Pixels" => return f32::from_value(payload).map(Self::Pixels),
                "Percent" => return u32::from_value(payload).map(Self::Percent),
                _ => {}
            }
        }
        Err("Invalid width".into())
    }
}

#[derive(Clone, Debug, Default, PartialEq, ReflectValue)]
struct Slider {
    style: Style,
    width: Width,
    ticks: Vec<Tick>,
}

#[reflect_methods]
impl Slider {
    #[xgc_function(editor)]
    fn set_opacity(&mut self, next: f32) -> f32 {
        self.style.opacity = next;
        next
    }

    #[xgc_function(editor)]
    fn invalid_result(&mut self) -> f32 {
        self.style.opacity = 0.5;
        f32::NAN
    }

    #[xgc_function(editor)]
    fn overwrite_metrics(&mut self) {
        self.style.opacity = 1.0;
        self.style.measured.width = 300.0;
    }

    #[xgc_function(editor)]
    fn add_tick(&mut self, tick: Tick) {
        self.ticks.push(tick);
    }

    #[xgc_function(editor)]
    fn bad_tick(&self) -> Tick {
        Tick { position: 2.0 }
    }

    #[xgc_function(script)]
    fn private_action(&mut self) {
        self.style.opacity = 1.0;
    }
}

fn slider() -> ControlType<Slider> {
    ControlType::register("slider", Slider::reflected_methods()).unwrap()
}

fn path(text: &str) -> FieldPath {
    FieldPath::parse(text).unwrap()
}

#[test]
fn slider_reuses_order_defaults_and_methods_without_a_world() {
    let control = slider();
    let schema = control.schema();
    let fields: Vec<_> = schema.fields.iter().map(|f| f.name.as_str()).collect();
    assert_eq!(fields, ["style", "width", "ticks"]);
    assert_eq!(schema.default, Slider::default().to_value());
    let width = path("slider.width").schema(schema).unwrap();
    assert_eq!(width.default, Width::Pixels(120.0).to_value());
    assert_eq!(width.variant("Percent").unwrap().default, Value::I64(100));
    let opacity = path("slider.style.opacity")
        .writable_schema(schema)
        .unwrap();
    assert_eq!(
        (opacity.min, opacity.max, opacity.step),
        (Some(0.), Some(1.), Some(0.05))
    );
    let methods: Vec<_> = control.methods().map(|m| m.name.as_str()).collect();
    assert_eq!(
        methods,
        [
            "set_opacity",
            "invalid_result",
            "overwrite_metrics",
            "add_tick",
            "bad_tick"
        ]
    );
    assert!(ControlType::<Slider>::register("slider.value", &[]).is_err());
}

#[test]
fn slider_fields_round_to_storage_and_require_live_paths() {
    let control = slider();
    let mut target = Slider::default();
    let opacity = path("slider.style.opacity");
    assert!(control
        .write(&mut target, &opacity, Value::F64(0.6))
        .unwrap());
    assert!(!control
        .write(&mut target, &opacity, Value::F64(0.6))
        .unwrap());
    assert_eq!(control.read(&target, &opacity).unwrap(), 0.6_f32.to_value());
    assert_eq!(
        control
            .read(&target, &path("slider.style.measured.width"))
            .unwrap(),
        Value::F64(0.0)
    );

    let pixels = path("slider.width.Pixels");
    let width = path("slider.width");
    assert!(control
        .write(&mut target, &pixels, Value::F64(60.))
        .unwrap());
    assert_eq!(target.width, Width::Pixels(60.));
    assert!(control
        .write(&mut target, &width, Width::Percent(75).to_value())
        .unwrap());
    assert!(control.read(&target, &pixels).is_err());
    assert!(control
        .write(&mut target, &pixels, Value::F64(95.))
        .is_err());
    assert_eq!(target.width, Width::Percent(75));

    let tick = Tick { position: 0.5 };
    assert_eq!(
        control
            .invoke(&mut target, "add_tick", &[tick.to_value()])
            .unwrap(),
        (None, true)
    );
    assert!(control
        .write(
            &mut target,
            &path("slider.ticks[0].position"),
            Value::F64(1.)
        )
        .unwrap());
    assert_eq!(target.ticks[0].position, 1.);
}

#[test]
fn range_rejection_preserves_slider() {
    let control = slider();
    let mut target = Slider::default();
    let before = target.clone();
    let mut style = target.style.clone();
    style.opacity = 0.75;
    style.measured.width = 90.;
    let invalid = Tick { position: 1.25 };
    for (address, value) in [
        ("other.style.opacity", Value::F64(0.75)),
        ("slider.missing", Value::Bool(true)),
        ("slider.style.opacity", Value::F64(1.25)),
        ("slider.style.opacity", Value::F64(f64::NAN)),
        ("slider.style.opacity", Value::I64(1)),
        ("slider.style.measured.width", Value::F64(250.)),
        ("slider.style", style.to_value()),
        ("slider.width", Width::Percent(101).to_value()),
        ("slider.width.Pixels", Value::F64(f64::MAX)),
        ("slider.ticks[0].position", Value::F64(0.5)),
        ("slider.ticks", vec![Tick::default(), invalid].to_value()),
    ] {
        assert!(
            control.write(&mut target, &path(address), value).is_err(),
            "{address}"
        );
        assert_eq!(target, before, "{address}");
    }
    // 结构匹配和有限值检查单独使用时会接受越界值。
    let field = path("slider.style.opacity")
        .writable_schema(control.schema())
        .unwrap();
    assert!(field.fits(&Value::F64(1.25)));
}

#[test]
fn failed_method_preserves_slider() {
    let control = slider();
    let mut target = Slider::default();
    let args = [Value::F64(0.25)];
    assert_eq!(
        control.invoke(&mut target, "set_opacity", &args).unwrap(),
        (Some(args[0].clone()), true)
    );
    assert_eq!(
        control.invoke(&mut target, "set_opacity", &args).unwrap(),
        (Some(args[0].clone()), false)
    );
    let before = target.clone();
    for (name, args) in [
        ("missing", vec![]),
        ("private_action", vec![]),
        ("set_opacity", vec![]),
        ("set_opacity", vec![Value::Bool(true)]),
        ("set_opacity", vec![Value::F64(f64::INFINITY)]),
        ("set_opacity", vec![Value::F64(-0.5)]),
        ("add_tick", vec![Tick { position: 1.5 }.to_value()]),
        ("invalid_result", vec![]),
        ("bad_tick", vec![]),
        ("overwrite_metrics", vec![]),
    ] {
        assert!(control.invoke(&mut target, name, &args).is_err(), "{name}");
        assert_eq!(target, before, "{name}");
    }
}

impl crate::Control for Slider {
    fn control_type() -> &'static ControlType<Self> {
        static TYPE: std::sync::OnceLock<ControlType<Slider>> = std::sync::OnceLock::new();
        TYPE.get_or_init(slider)
    }
}

#[test]
fn instance_denials_preserve_nested_values_and_dispatch_nothing() {
    let mut tree = crate::WidgetTree::new();
    let id = tree.mount(tree.root(), Slider::default()).unwrap();
    tree.take_updates();
    let calls = std::rc::Rc::new(std::cell::Cell::new(0));
    let count = calls.clone();
    tree.on_change(id, move |_, _| count.set(count.get() + 1))
        .unwrap();
    assert!(tree
        .methods(id)
        .unwrap()
        .iter()
        .all(|m| m.name != "private_action"));
    for name in [
        "private_action",
        "overwrite_metrics",
        "invalid_result",
        "bad_tick",
    ] {
        assert!(tree.invoke(id, name, &[]).is_err());
    }
    for key in [
        "slider.style.measured.width",
        "slider.style.opacity",
        "slider.ticks[0].position",
        "slider.width.Percent",
    ] {
        assert!(tree.write(id, &path(key), Value::F64(3.)).is_err());
    }
    assert_eq!(tree.get::<Slider>(id), Some(&Slider::default()));
    assert_eq!(calls.get(), 0);
    assert!(tree.take_updates().is_empty());
    assert_eq!(
        tree.invoke(id, "set_opacity", &[Value::F64(0.5)]).unwrap(),
        Some(Value::F64(0.5))
    );
    assert_eq!(
        tree.read(id, &path("slider.style.opacity")).unwrap(),
        Value::F64(0.5)
    );
    assert_eq!(calls.get(), 1);
    assert_eq!(
        tree.take_updates(),
        [crate::layout::Update {
            widget: id,
            damage: crate::layout::Damage::TEXT
        }]
    );
}
