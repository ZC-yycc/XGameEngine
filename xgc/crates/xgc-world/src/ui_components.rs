//! UI 内建组件：屏幕空间矩形 + 文本 / 图片引用。

use xgc_reflect::{AssetKind, Component, ComponentId, FieldDescriptor, FieldType, Value};

use crate::{EntityKey, World};

#[derive(Clone, Debug, PartialEq)]
pub struct UiElement {
    pub kind: String,
    pub anchor_min: [f32; 2],
    pub anchor_max: [f32; 2],
    pub offset_min: [f32; 2],
    pub offset_max: [f32; 2],
    pub visible: bool,
    pub interactable: bool,
    /// 正数按升序参与 Tab 导航，0 跟随显式顺序，重号时按持久 ID 排列。
    pub tab_index: u32,
    /// 背景色使用**线性** RGB。脚本 `ui_set_bg_color` 接收 sRGB，
    /// 在入口转成线性；通用字段写入（`xgc` 表的组件字段 set）按线性原值落库；场景文件也存线性值。
    /// 渲染端把它写进 sRGB 目标，由硬件做最后一次编码（别在这里再手写 sRGB）。
    pub background: [f32; 4],
    /// 边框色，线性 RGB，口径同 `background`。
    ///
    /// 缺省边框色直接使用 70/74/84 的 sRGB 编码值，没有转成线性值。
    /// 缺省 `border_width` 为 0，边框不可见，但修改其颜色仍会改变世界哈希。
    pub border_color: [f32; 4],
    pub border_width: f32,
    pub corner_radius: f32,
    pub padding: f32,
    pub text: String,
    pub text_size: f32,
    /// 文字色，线性 RGB，口径同 `background`。
    pub text_color: [f32; 4],
    pub bold: bool,
    pub wrap: bool,
    /// 水平对齐可选 left / center / right。
    pub text_align: String,
    /// 垂直对齐可选 top / middle / bottom，缺省为 middle。
    pub text_valign: String,
    pub image_path: String,
    pub image_mode: String,
    pub image_slice: f32,
    /// 图片着色乘子（**线性** RGBA，白 = 原图）。脚本 `ui_set_image_tint`
    /// 收 sRGB、入口转线性；通用字段写入按线性原值落库。
    pub image_tint: [f32; 4],
    /// 图片填充比例 `0..=1`：从左往右裁剪，做血条 / 进度条用。
    /// 与九宫格边距互斥。`image_fill < 1` 时退回普通拉伸再裁剪。
    pub image_fill: f32,
    pub clip_children: bool,
}

impl Default for UiElement {
    fn default() -> Self {
        Self {
            kind: "panel".to_string(),
            anchor_min: [0.0; 2],
            anchor_max: [0.0; 2],
            offset_min: [0.0; 2],
            offset_max: [100.0, 40.0],
            visible: true,
            interactable: true,
            tab_index: 0,
            background: [0.0; 4],
            border_color: [0.2745, 0.2902, 0.3294, 1.0],
            border_width: 0.0,
            corner_radius: 4.0,
            padding: 0.0,
            text: String::new(),
            text_size: 20.0,
            text_color: [1.0; 4],
            bold: false,
            wrap: true,
            text_align: "left".to_string(),
            text_valign: "middle".to_string(),
            image_path: String::new(),
            image_mode: "stretch".to_string(),
            image_slice: 0.0,
            image_tint: [1.0; 4],
            image_fill: 1.0,
            clip_children: true,
        }
    }
}

impl Component for UiElement {
    const ID: ComponentId = ComponentId(0x0601);
    const NAME: &'static str = "ui.element";

    fn default_value() -> Self {
        Self::default()
    }

    fn doc() -> &'static str {
        "屏幕空间 UI：矩形锚点 / 偏移、背景 / 边框、文本、图片"
    }

    fn fields() -> Vec<FieldDescriptor> {
        vec![
            FieldDescriptor::new("kind", FieldType::String, Value::String("panel".into()))
                .doc("panel / text / image / button"),
            FieldDescriptor::new("anchor_min", FieldType::Vec2, Value::Vec2([0.0; 2])),
            FieldDescriptor::new("anchor_max", FieldType::Vec2, Value::Vec2([0.0; 2])),
            FieldDescriptor::new("offset_min", FieldType::Vec2, Value::Vec2([0.0; 2])),
            FieldDescriptor::new("offset_max", FieldType::Vec2, Value::Vec2([100.0, 40.0])),
            FieldDescriptor::new("visible", FieldType::Bool, Value::Bool(true)),
            FieldDescriptor::new("interactable", FieldType::Bool, Value::Bool(true)),
            FieldDescriptor::new("tab_index", FieldType::U32, Value::I64(0))
                .doc("Tab 导航顺序。正数优先，0 自动，重号按持久编号排列。"),
            FieldDescriptor::new("background", FieldType::Vec4, Value::Vec4([0.0; 4])),
            FieldDescriptor::new(
                "border_color",
                FieldType::Vec4,
                Value::Vec4([0.2745, 0.2902, 0.3294, 1.0]),
            ),
            FieldDescriptor::new("border_width", FieldType::F32, Value::F64(0.0)),
            FieldDescriptor::new("corner_radius", FieldType::F32, Value::F64(4.0)),
            FieldDescriptor::new("padding", FieldType::F32, Value::F64(0.0)),
            FieldDescriptor::new("text", FieldType::String, Value::String(String::new())),
            FieldDescriptor::new("text_size", FieldType::F32, Value::F64(20.0)),
            FieldDescriptor::new("text_color", FieldType::Vec4, Value::Vec4([1.0; 4])),
            FieldDescriptor::new("bold", FieldType::Bool, Value::Bool(false)),
            FieldDescriptor::new("wrap", FieldType::Bool, Value::Bool(true)),
            FieldDescriptor::new(
                "text_align",
                FieldType::String,
                Value::String("left".into()),
            )
            .doc("left / center / right"),
            FieldDescriptor::new(
                "text_valign",
                FieldType::String,
                Value::String("middle".into()),
            )
            .doc("top / middle / bottom"),
            FieldDescriptor::new(
                "image_path",
                FieldType::String,
                Value::String(String::new()),
            )
            .asset(AssetKind::Image),
            FieldDescriptor::new("clip_children", FieldType::Bool, Value::Bool(true))
                .doc("是否把后代裁剪到本元素矩形"),
            FieldDescriptor::new(
                "image_mode",
                FieldType::String,
                Value::String("stretch".into()),
            )
            .doc("stretch / preserve（保持宽高比）/ cover（裁剪填满）/ nine_slice"),
            FieldDescriptor::new("image_slice", FieldType::F32, Value::F64(0.0))
                .doc("九宫格边宽（源图像素）；0 = 关闭"),
            FieldDescriptor::new("image_tint", FieldType::Vec4, Value::Vec4([1.0; 4]))
                .doc("图片着色乘子（线性 RGBA）；白 = 原图"),
            FieldDescriptor::new("image_fill", FieldType::F32, Value::F64(1.0))
                .doc("填充比例 0..=1：从左往右裁剪（与九宫格互斥）"),
        ]
    }

    // 键盘顺序是作者配置。实际焦点与按下状态仍由交互组件记录。
    fn state_fields() -> Vec<FieldDescriptor> {
        Self::fields()
            .into_iter()
            .filter(|f| f.name != "tab_index")
            .collect()
    }

    fn get_field(&self, field: &str) -> Option<Value> {
        match field {
            "kind" => Some(Value::String(self.kind.clone())),
            "anchor_min" => Some(Value::Vec2(vec2_f64(self.anchor_min))),
            "anchor_max" => Some(Value::Vec2(vec2_f64(self.anchor_max))),
            "offset_min" => Some(Value::Vec2(vec2_f64(self.offset_min))),
            "offset_max" => Some(Value::Vec2(vec2_f64(self.offset_max))),
            "visible" => Some(Value::Bool(self.visible)),
            "interactable" => Some(Value::Bool(self.interactable)),
            "tab_index" => Some(Value::I64(i64::from(self.tab_index))),
            "background" => Some(Value::Vec4(vec4_f64(self.background))),
            "border_color" => Some(Value::Vec4(vec4_f64(self.border_color))),
            "border_width" => Some(Value::F64(f64::from(self.border_width))),
            "corner_radius" => Some(Value::F64(f64::from(self.corner_radius))),
            "padding" => Some(Value::F64(f64::from(self.padding))),
            "text" => Some(Value::String(self.text.clone())),
            "text_size" => Some(Value::F64(f64::from(self.text_size))),
            "text_color" => Some(Value::Vec4(vec4_f64(self.text_color))),
            "bold" => Some(Value::Bool(self.bold)),
            "wrap" => Some(Value::Bool(self.wrap)),
            "text_align" => Some(Value::String(self.text_align.clone())),
            "text_valign" => Some(Value::String(self.text_valign.clone())),
            "image_path" => Some(Value::String(self.image_path.clone())),
            "image_mode" => Some(Value::String(self.image_mode.clone())),
            "image_slice" => Some(Value::F64(f64::from(self.image_slice))),
            "image_tint" => Some(Value::Vec4(vec4_f64(self.image_tint))),
            "image_fill" => Some(Value::F64(f64::from(self.image_fill))),
            "clip_children" => Some(Value::Bool(self.clip_children)),
            _ => None,
        }
    }

    fn set_field(&mut self, field: &str, value: &Value) -> Result<(), String> {
        match field {
            "kind" => self.kind = String::from(string(value, field)?),
            "anchor_min" => self.anchor_min = vec2(value, field)?,
            "anchor_max" => self.anchor_max = vec2(value, field)?,
            "offset_min" => self.offset_min = vec2(value, field)?,
            "offset_max" => self.offset_max = vec2(value, field)?,
            "visible" => self.visible = boolean(value, field)?,
            "interactable" => self.interactable = boolean(value, field)?,
            "tab_index" => {
                let Value::I64(index) = value else {
                    return Err("ui.element.tab_index 需要非负整数".into());
                };
                self.tab_index =
                    u32::try_from(*index).map_err(|_| "ui.element.tab_index 超出 u32 范围")?;
            }
            "background" => self.background = vec4(value, field)?,
            "border_color" => self.border_color = vec4(value, field)?,
            "border_width" => self.border_width = number(value, field)?,
            "corner_radius" => self.corner_radius = number(value, field)?,
            "padding" => self.padding = number(value, field)?,
            "text" => self.text = String::from(string(value, field)?),
            "text_size" => self.text_size = number(value, field)?,
            "text_color" => self.text_color = vec4(value, field)?,
            "bold" => self.bold = boolean(value, field)?,
            "wrap" => self.wrap = boolean(value, field)?,
            "text_align" => self.text_align = String::from(string(value, field)?),
            "text_valign" => self.text_valign = String::from(string(value, field)?),
            "image_path" => self.image_path = String::from(string(value, field)?),
            "clip_children" => self.clip_children = boolean(value, field)?,
            "image_mode" => {
                let mode = string(value, field)?;
                if !matches!(mode, "stretch" | "preserve" | "cover" | "nine_slice") {
                    return Err(format!("ui.element.image_mode 未知模式：{mode}"));
                }
                self.image_mode = mode.to_string();
            }
            "image_slice" => {
                self.image_slice = value.as_f32().ok_or_else(|| {
                    format!(
                        "ui.element.image_slice 期望 f32，得到 {}",
                        value.type_name()
                    )
                })?;
            }
            "image_tint" => self.image_tint = vec4(value, field)?,
            "image_fill" => self.image_fill = number(value, field)?.clamp(0.0, 1.0),
            _ => return Err(format!("ui.element 没有字段 {field}")),
        }
        Ok(())
    }
}

fn string<'a>(value: &'a Value, field: &str) -> Result<&'a str, String> {
    value
        .as_string()
        .ok_or_else(|| format!("ui.element.{field} 期望 string，得到 {}", value.type_name()))
}

fn boolean(value: &Value, field: &str) -> Result<bool, String> {
    value
        .as_bool()
        .ok_or_else(|| format!("ui.element.{field} 期望 bool，得到 {}", value.type_name()))
}

fn number(value: &Value, field: &str) -> Result<f32, String> {
    value
        .as_f32()
        .ok_or_else(|| format!("ui.element.{field} 期望 f32，得到 {}", value.type_name()))
}

fn vec2(value: &Value, field: &str) -> Result<[f32; 2], String> {
    let values = value
        .as_vec2()
        .ok_or_else(|| format!("ui.element.{field} 期望 vec2，得到 {}", value.type_name()))?;
    Ok([values[0], values[1]])
}

fn vec4(value: &Value, field: &str) -> Result<[f32; 4], String> {
    let values = value
        .as_vec4()
        .ok_or_else(|| format!("ui.element.{field} 期望 vec4，得到 {}", value.type_name()))?;
    Ok([values[0], values[1], values[2], values[3]])
}

fn vec2_f64(value: [f32; 2]) -> [f64; 2] {
    [f64::from(value[0]), f64::from(value[1])]
}

fn vec4_f64(value: [f32; 4]) -> [f64; 4] {
    [
        f64::from(value[0]),
        f64::from(value[1]),
        f64::from(value[2]),
        f64::from(value[3]),
    ]
}

/// 运行时布局结果：屏幕空间矩形（x / y / width / height）与可见性。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiLayout {
    pub rect: [f32; 4],
    pub clip: [f32; 4],
    pub visible: bool,
}

impl Default for UiLayout {
    fn default() -> Self {
        Self {
            rect: [0.0, 0.0, 100.0, 40.0],
            clip: [0.0, 0.0, 10_000.0, 10_000.0],
            visible: true,
        }
    }
}

impl Component for UiLayout {
    const ID: ComponentId = ComponentId(0x0602);
    const NAME: &'static str = "ui.layout";

    fn default_value() -> Self {
        Self::default()
    }

    fn doc() -> &'static str {
        "UI 布局结果：屏幕矩形 + 可见性，由 UiLayoutSystem 写入"
    }

    fn fields() -> Vec<FieldDescriptor> {
        vec![
            FieldDescriptor::new(
                "rect",
                FieldType::Vec4,
                Value::Vec4([0.0, 0.0, 100.0, 40.0]),
            )
            .doc("x / y / width / height（像素）"),
            FieldDescriptor::new(
                "clip",
                FieldType::Vec4,
                Value::Vec4([0.0, 0.0, 10_000.0, 10_000.0]),
            )
            .doc("生效裁剪矩形"),
            FieldDescriptor::new("visible", FieldType::Bool, Value::Bool(true)),
        ]
    }

    fn get_field(&self, field: &str) -> Option<Value> {
        match field {
            "rect" => Some(Value::Vec4(vec4_f64(self.rect))),
            "clip" => Some(Value::Vec4(vec4_f64(self.clip))),
            "visible" => Some(Value::Bool(self.visible)),
            _ => None,
        }
    }

    fn set_field(&mut self, field: &str, value: &Value) -> Result<(), String> {
        match field {
            "rect" => self.rect = vec4(value, field)?,
            "clip" => self.clip = vec4(value, field)?,
            "visible" => self.visible = boolean(value, field)?,
            _ => return Err(format!("ui.layout 没有字段 {field}")),
        }
        Ok(())
    }
}

/// 运行时交互状态：由 UiInteractionSystem 每帧写入。
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct UiInteraction {
    pub hovered: bool,
    pub pressed: bool,
    pub clicked: bool,
    pub focused: bool,
}

impl Component for UiInteraction {
    const ID: ComponentId = ComponentId(0x0603);
    const NAME: &'static str = "ui.interaction";

    fn default_value() -> Self {
        Self::default()
    }

    fn doc() -> &'static str {
        "UI 交互状态：hover / press / click，由 UiInteractionSystem 写入"
    }

    fn fields() -> Vec<FieldDescriptor> {
        vec![
            FieldDescriptor::new("hovered", FieldType::Bool, Value::Bool(false)),
            FieldDescriptor::new("pressed", FieldType::Bool, Value::Bool(false)),
            FieldDescriptor::new("clicked", FieldType::Bool, Value::Bool(false)),
            FieldDescriptor::new("focused", FieldType::Bool, Value::Bool(false)),
        ]
    }

    fn get_field(&self, field: &str) -> Option<Value> {
        match field {
            "hovered" => Some(Value::Bool(self.hovered)),
            "pressed" => Some(Value::Bool(self.pressed)),
            "clicked" => Some(Value::Bool(self.clicked)),
            "focused" => Some(Value::Bool(self.focused)),
            _ => None,
        }
    }

    fn set_field(&mut self, field: &str, value: &Value) -> Result<(), String> {
        match field {
            "hovered" => self.hovered = boolean(value, field)?,
            "pressed" => self.pressed = boolean(value, field)?,
            "clicked" => self.clicked = boolean(value, field)?,
            "focused" => self.focused = boolean(value, field)?,
            _ => return Err(format!("ui.interaction 没有字段 {field}")),
        }
        Ok(())
    }
}

/// 输入快照：由宿主 / Agent 写入，UI 系统消费。
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct UiInput {
    pub cursor: [f32; 2],
    pub click: bool,
    pub nav: &'static str,
    pub confirm: bool,
}

impl Default for UiInput {
    fn default() -> Self {
        Self {
            cursor: [-1.0, -1.0],
            click: false,
            nav: "none",
            confirm: false,
        }
    }
}

/// 原生指针边沿。越过视口后坐标为 `None`，边沿仍然参与结算。
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum UiPointerEdge {
    Press(Option<[f32; 2]>),
    Release(Option<[f32; 2]>),
}

/// 宿主每个固定步送入的设备状态，独立于可序列化的 `UiInput`。
#[derive(Debug, Default, PartialEq)]
pub struct HostUiInput {
    /// 宿主选择的逻辑画幅。只影响当前固定步的布局和命中，不进入世界数据。
    pub viewport: Option<[u32; 2]>,
    pub position: Option<[f32; 2]>,
    pub primary_down: bool,
    pub pointer_edges: Vec<UiPointerEdge>,
    pub navigation: Option<&'static str>,
    pub confirm: bool,
}

#[derive(Default)]
pub(crate) struct HostUiState {
    input: HostUiInput,
    capture: Option<EntityKey>,
}

impl World {
    /// 写入设备输入不会改动实体表，捕获由 UI 阶段随边沿更新。
    pub fn set_host_ui_input(&mut self, input: HostUiInput) {
        self.host_ui_input
            .get_or_insert_with(HostUiState::default)
            .input = input;
    }

    pub fn host_ui_input(&self) -> Option<&HostUiInput> {
        self.host_ui_input.as_ref().map(|state| &state.input)
    }

    pub fn take_ui_pointer_edges(&mut self) -> Vec<UiPointerEdge> {
        self.host_ui_input.as_mut().map_or_else(Vec::new, |state| {
            std::mem::take(&mut state.input.pointer_edges)
        })
    }

    /// 捕获跟随句柄世代，删除或替换实体后旧输入不能激活同 ID 的新按钮。
    pub fn ui_pointer_capture(&self) -> Option<EntityKey> {
        self.host_ui_input
            .as_ref()?
            .capture
            .filter(|&key| self.entity(key).is_some())
    }

    pub fn set_ui_pointer_capture(&mut self, capture: Option<EntityKey>) {
        if let Some(state) = &mut self.host_ui_input {
            state.capture = capture;
        }
    }

    pub fn authored_ui_input(&self) -> Option<UiInput> {
        self.ui_input_key().and_then(|key| self.get(key).copied())
    }

    /// 导航只读取当前输入源，窗口运行时保留场景的作者输入。
    pub fn take_ui_navigation(&mut self) -> Option<(&'static str, bool)> {
        if let Some(state) = &mut self.host_ui_input {
            Some((
                state.input.navigation.take().unwrap_or("none"),
                std::mem::take(&mut state.input.confirm),
            ))
        } else {
            self.authored_ui_input()
                .map(|input| (input.nav, input.confirm))
        }
    }

    pub fn consume_authored_ui_navigation(&mut self) {
        if self.host_ui_input.is_none() {
            if let Some(input) = self
                .ui_input_key()
                .and_then(|key| self.get_mut::<UiInput>(key))
            {
                input.nav = "none";
                input.confirm = false;
            }
        }
    }

    fn ui_input_key(&self) -> Option<EntityKey> {
        self.entity_ids(Some(UiInput::ID))
            .next()
            .and_then(|id| self.key(id))
    }
}

impl Component for UiInput {
    const ID: ComponentId = ComponentId(0x0604);
    const NAME: &'static str = "ui.input";

    fn default_value() -> Self {
        Self::default()
    }

    fn doc() -> &'static str {
        "UI 输入快照：cursor / click / nav / confirm；cursor = (-1,-1) 表示无指针"
    }

    fn fields() -> Vec<FieldDescriptor> {
        vec![
            FieldDescriptor::new("cursor", FieldType::Vec2, Value::Vec2([-1.0, -1.0])),
            FieldDescriptor::new("click", FieldType::Bool, Value::Bool(false)),
            FieldDescriptor::new("nav", FieldType::String, Value::String("none".into()))
                .doc("none / tab / up / down / left / right"),
            FieldDescriptor::new("confirm", FieldType::Bool, Value::Bool(false)),
        ]
    }

    fn get_field(&self, field: &str) -> Option<Value> {
        match field {
            "cursor" => Some(Value::Vec2(vec2_f64(self.cursor))),
            "click" => Some(Value::Bool(self.click)),
            "nav" => Some(Value::String(self.nav.to_string())),
            "confirm" => Some(Value::Bool(self.confirm)),
            _ => None,
        }
    }

    fn set_field(&mut self, field: &str, value: &Value) -> Result<(), String> {
        match field {
            "cursor" => self.cursor = vec2(value, field)?,
            "click" => self.click = boolean(value, field)?,
            "nav" => {
                self.nav = match string(value, field)? {
                    "none" => "none",
                    "tab" => "tab",
                    "up" => "up",
                    "down" => "down",
                    "left" => "left",
                    "right" => "right",
                    other => return Err(format!("ui.input.nav 未知方向：{other}")),
                };
            }
            "confirm" => self.confirm = boolean(value, field)?,
            _ => return Err(format!("ui.input 没有字段 {field}")),
        }
        Ok(())
    }
}
