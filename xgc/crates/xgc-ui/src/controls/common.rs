//! 通用控件只保存作者可检查的属性。草稿、悬停和菜单光标属于控件树。
use super::{Control, ControlType, Damage, Measure, OnceLock, ReflectValue};
use crate::{input::Role, Change};

macro_rules! schema {
    ($ty:ident,$name:literal $(,$check:expr)?) => {
        fn control_type() -> &'static ControlType<Self> {
            static TYPE:OnceLock<ControlType<$ty>>=OnceLock::new();
            TYPE.get_or_init(|| ControlType::<$ty>::register($name,&[])
                $(.and_then(|registration|registration.with_validator($check)))?
                .expect("控件属性声明无效"))
        }
    };
}

fn line(input: &mut Measure<'_>, s: &str, extra: f64) -> [f64; 2] {
    let [w, h] = input.text(s);
    [
        w + input.theme.text_padding * 2. + extra,
        h.max(input.theme.control_height),
    ]
}

#[derive(Debug, Default, ReflectValue)]
pub struct Label {
    pub text: String,
}
impl Label {
    pub fn new(text: impl Into<String>) -> Self {
        Self { text: text.into() }
    }
}
impl Control for Label {
    schema!(Label, "label");
    fn interactive(&self) -> bool {
        false
    }
    fn accessible_name(&self) -> &str {
        &self.text
    }
    fn measure(&self, input: &mut Measure<'_>) -> [f64; 2] {
        line(input, &self.text, 0.)
    }
}

#[derive(Debug, ReflectValue)]
pub struct TextBox {
    pub label: String,
    pub value: String,
    pub enabled: bool,
}
impl TextBox {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            enabled: true,
        }
    }
}
impl Default for TextBox {
    fn default() -> Self {
        Self::new("Text", "")
    }
}
impl Control for TextBox {
    schema!(TextBox, "text", |v| {
        if v.value.chars().any(char::is_control) {
            return Err("Enter a single line of text.".into());
        }
        Ok(())
    });
    const ROLE: Role = Role::Text;
    fn accessible_name(&self) -> &str {
        &self.label
    }
    fn interactive(&self) -> bool {
        self.enabled
    }
    fn measure(&self, input: &mut Measure<'_>) -> [f64; 2] {
        [input.theme.number_width * 2., input.theme.control_height]
    }
    fn damage(&self, _: Change<'_>) -> Damage {
        Damage {
            text: true,
            ..Damage::HIT
        }
    }
}

#[derive(Debug, ReflectValue)]
pub struct Toggle {
    pub label: String,
    pub checked: bool,
    pub enabled: bool,
}
impl Toggle {
    pub fn new(label: impl Into<String>, checked: bool) -> Self {
        Self {
            label: label.into(),
            checked,
            enabled: true,
        }
    }
}
impl Default for Toggle {
    fn default() -> Self {
        Self::new("Toggle", false)
    }
}
impl Control for Toggle {
    schema!(Toggle, "toggle");
    const ROLE: Role = Role::Button;
    fn accessible_name(&self) -> &str {
        &self.label
    }
    fn interactive(&self) -> bool {
        self.enabled
    }
    fn measure(&self, input: &mut Measure<'_>) -> [f64; 2] {
        line(input, &self.label, input.theme.control_height * 1.5)
    }
    fn damage(&self, change: Change<'_>) -> Damage {
        // 勾选不改变文字、尺寸或命中区，宿主在本次输入批末仍须读取面板边界。
        if matches!(change,Change::Property(p) if p.schema(Self::control_type().schema()).is_ok_and(|f|f.name=="checked"))
        {
            Damage::PAINT
        } else {
            Damage::TEXT
        }
    }
}

/// 命令菜单只发出选择意图。下拉框在同一入口写入选中项并显示该项的文字。
#[derive(Debug, ReflectValue)]
pub struct Choice {
    pub label: String,
    pub items: Vec<String>,
    pub index: u32,
    pub commands: bool,
    pub enabled: bool,
}
impl Choice {
    pub fn new(label: impl Into<String>, items: Vec<String>) -> Self {
        Self {
            label: label.into(),
            items,
            index: 0,
            commands: false,
            enabled: true,
        }
    }
    pub fn menu(label: impl Into<String>, items: Vec<String>) -> Self {
        Self {
            commands: true,
            ..Self::new(label, items)
        }
    }
    pub fn caption(&self) -> &str {
        if self.commands {
            &self.label
        } else {
            self.items.get(self.index as usize).unwrap_or(&self.label)
        }
    }
}
impl Default for Choice {
    fn default() -> Self {
        Self::new("Choose", Vec::new())
    }
}
impl Control for Choice {
    schema!(Choice, "choice", |v| {
        if v.index as usize >= v.items.len().max(1)
            || v.items
                .iter()
                .any(|s| s.trim().is_empty() || s.chars().any(char::is_control))
        {
            return Err("Check the menu items and selection.".into());
        }
        Ok(())
    });
    const ROLE: Role = Role::Button;
    fn accessible_name(&self) -> &str {
        &self.label
    }
    fn interactive(&self) -> bool {
        self.enabled && !self.items.is_empty()
    }
    fn measure(&self, input: &mut Measure<'_>) -> [f64; 2] {
        let mut size = line(input, self.caption(), input.theme.control_height);
        if !self.commands {
            for item in &self.items {
                size[0] = size[0].max(line(input, item, input.theme.control_height)[0]);
            }
        }
        size
    }
    fn damage(&self, change: Change<'_>) -> Damage {
        if matches!(change,Change::Property(p) if p.schema(Self::control_type().schema()).is_ok_and(|f|f.name=="index"))
        {
            Damage {
                text: true,
                ..Damage::PAINT
            }
        } else {
            Damage::TEXT
        }
    }
}

#[derive(Debug, Default, ReflectValue)]
pub struct TreeRow {
    pub label: String,
    pub depth: u32,
    pub branch: bool,
    pub expanded: bool,
}
impl TreeRow {
    pub fn group(label: impl Into<String>, expanded: bool) -> Self {
        Self {
            label: label.into(),
            branch: true,
            expanded,
            depth: 0,
        }
    }
}
impl Control for TreeRow {
    schema!(TreeRow, "row");
    const ROLE: Role = Role::Button;
    fn accessible_name(&self) -> &str {
        &self.label
    }
    fn measure(&self, input: &mut Measure<'_>) -> [f64; 2] {
        line(
            input,
            &self.label,
            (1. + self.depth as f64) * input.theme.indent,
        )
    }
}

#[derive(Debug, Default, ReflectValue)]
pub struct TableRow {
    pub cells: Vec<String>,
}
impl Control for TableRow {
    schema!(TableRow, "record");
    const ROLE: Role = Role::Button;
    fn accessible_name(&self) -> &str {
        self.cells.first().map_or("", String::as_str)
    }
    fn measure(&self, input: &mut Measure<'_>) -> [f64; 2] {
        [
            self.cells.iter().map(|s| line(input, s, 0.)[0]).sum(),
            input.theme.control_height,
        ]
    }
}
