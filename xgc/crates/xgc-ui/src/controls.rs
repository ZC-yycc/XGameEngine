use std::sync::OnceLock;
mod common;
pub use common::{Choice, Label, TableRow, TextBox, Toggle, TreeRow};

use crate::{
    layout::{Damage, Measure},
    Change, ControlType,
};
use xgc_reflect::{reflect_methods, ReflectValue};

/// 控件类型描述属性、测量和交互能力。实例行为由树单独挂载。
pub trait Control: ReflectValue + Default + 'static {
    const ACCEPTS_CHILDREN: bool = false;
    const ROLE: crate::input::Role = crate::input::Role::Group;
    fn accessible_name(&self) -> &str {
        ""
    }
    /// 新控件默认保守失效，可按字段和方法缩小更新范围。
    fn damage(&self, _: Change<'_>) -> Damage {
        Damage::TEXT
    }
    fn interactive(&self) -> bool {
        true
    }
    fn measure(&self, input: &mut Measure<'_>) -> [f64; 2] {
        [input.theme.control_height; 2]
    }
    fn control_type() -> &'static ControlType<Self>;
}

#[derive(Debug, PartialEq, ReflectValue)]
pub struct Button {
    pub label: String,
    pub enabled: bool,
}

impl Button {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            enabled: true,
        }
    }
}

impl Default for Button {
    fn default() -> Self {
        Self::new("")
    }
}

#[reflect_methods]
impl Button {
    #[xgc_function(editor)]
    pub fn set_enabled(&mut self, enabled: bool) {
        self.enabled = enabled;
    }
}

impl Control for Button {
    const ROLE: crate::input::Role = crate::input::Role::Button;
    fn accessible_name(&self) -> &str {
        &self.label
    }
    fn damage(&self, change: Change<'_>) -> Damage {
        match change {
            Change::Method("set_enabled") => Damage::HIT,
            Change::Property(path)
                if path
                    .schema(Self::control_type().schema())
                    .is_ok_and(|f| f.name == "enabled") =>
            {
                Damage::HIT
            }
            _ => Damage::TEXT,
        }
    }
    fn interactive(&self) -> bool {
        self.enabled
    }
    fn measure(&self, input: &mut Measure<'_>) -> [f64; 2] {
        let [width, height] = input.text(&self.label);
        [
            width + 2. * input.theme.text_padding,
            height.max(input.theme.control_height),
        ]
    }

    fn control_type() -> &'static ControlType<Self> {
        static TYPE: OnceLock<ControlType<Button>> = OnceLock::new();
        TYPE.get_or_init(|| {
            ControlType::register("button", Self::reflected_methods()).expect("按钮属性声明无效")
        })
    }
}

#[derive(Debug, PartialEq, ReflectValue)]
pub struct NumberBox {
    pub value: f64,
    pub min: f64,
    pub max: f64,
    pub step: f64,
}

impl Default for NumberBox {
    fn default() -> Self {
        Self {
            value: 0.,
            min: 0.,
            max: 100.,
            step: 1.,
        }
    }
}

#[reflect_methods]
impl NumberBox {
    #[xgc_function(editor)]
    fn increment(&mut self) -> f64 {
        self.value += self.step;
        self.value
    }

    #[xgc_function(editor)]
    fn decrement(&mut self) -> f64 {
        self.value -= self.step;
        self.value
    }
}

impl Control for NumberBox {
    const ROLE: crate::input::Role = crate::input::Role::Text;
    fn accessible_name(&self) -> &str {
        "Value"
    }
    fn measure(&self, input: &mut Measure<'_>) -> [f64; 2] {
        [input.theme.number_width, input.theme.control_height]
    }
    fn damage(&self, _: Change<'_>) -> Damage {
        Damage {
            text: true,
            ..Damage::PAINT
        }
    }

    fn control_type() -> &'static ControlType<Self> {
        static TYPE: OnceLock<ControlType<NumberBox>> = OnceLock::new();
        TYPE.get_or_init(|| {
            ControlType::<Self>::register("number", Self::reflected_methods())
                .and_then(|registration| {
                    registration.with_validator(|p| {
                        if p.step <= 0. {
                            return Err("Step must be positive".into());
                        }
                        if !(p.min..=p.max).contains(&p.value) {
                            return Err("Value must be between the minimum and maximum".into());
                        }
                        Ok(())
                    })
                })
                .expect("数值框属性声明无效")
        })
    }
}

#[derive(Debug, Default, PartialEq, ReflectValue)]
pub struct Container {
    #[field(range = (0.0, f32::MAX as f64))]
    pub gap: f32,
    #[field(range = (0.0, f32::MAX as f64))]
    pub padding: f32,
}

impl Control for Container {
    fn damage(&self, _: Change<'_>) -> Damage {
        Damage::LAYOUT
    }

    const ACCEPTS_CHILDREN: bool = true;

    fn control_type() -> &'static ControlType<Self> {
        static TYPE: OnceLock<ControlType<Container>> = OnceLock::new();
        TYPE.get_or_init(|| ControlType::register("container", &[]).expect("容器属性声明无效"))
    }
}
