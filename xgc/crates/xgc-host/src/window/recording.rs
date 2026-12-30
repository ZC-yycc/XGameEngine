//! 录制解析、固定步分发和截取共用同一套键位及指针校验，导出的内容不携带注释。
#[cfg(test)]
mod pad_tests;
mod touch;
use super::WindowInput;
use xgc_sim::{KeyCode, PadAxis, PadButton, PadState};

fn named(key: &str) -> Option<KeyCode> {
    serde::Deserialize::deserialize(
        serde::de::value::StrDeserializer::<serde::de::value::Error>::new(key),
    )
    .ok()
}

fn recording(key: &str) -> Option<KeyCode> {
    match key {
        "Down" | "⏷" => Some(KeyCode::ArrowDown),
        "Left" | "⏴" => Some(KeyCode::ArrowLeft),
        "Right" | "⏵" => Some(KeyCode::ArrowRight),
        "Up" | "⏶" => Some(KeyCode::ArrowUp),
        "Esc" => Some(KeyCode::Escape),
        "Return" => Some(KeyCode::Enter),
        _ if key.len() == 1 && key.as_bytes()[0].is_ascii_alphabetic() => {
            named(&format!("Key{}", key.to_ascii_uppercase()))
        }
        _ => {
            let digit = key.strip_prefix("Numpad").unwrap_or(key);
            if digit.len() == 1 && digit.as_bytes()[0].is_ascii_digit() {
                named(&format!("Digit{digit}"))
            } else {
                named(key)
            }
        }
    }
}
#[derive(Debug, PartialEq, Eq)]
struct Edge {
    step: u64,
    action: Action,
}

#[derive(Debug, PartialEq, Eq)]
enum Action {
    Key(KeyCode, bool),
    Pointer([u32; 2], Option<bool>),
    Pad(Option<PadState>),
    Touch(u64, crate::window::TouchPhase, [u32; 2], u16),
}

impl Action {
    fn feed(&self, input: &mut WindowInput) {
        match *self {
            Self::Key(key, pressed) => input.key(key, pressed),
            Self::Pad(ref pad) => input.set_pad(pad.clone()),
            Self::Touch(id, phase, point, force) => input.touch(
                id,
                phase,
                Some(point.map(|x| x as f32)),
                f32::from(force) / 1000.,
            ),
            Self::Pointer(point, pressed) => {
                input.move_to(Some(point.map(|px| px as f32)));
                if let Some(pressed) = pressed {
                    input.button(xgc_sim::MouseButton::Left, pressed);
                }
            }
        }
    }
}

pub struct Recording {
    rows: Vec<(u64, String)>,
    frames: u64,
    edges: Vec<Edge>,
    viewport: [u32; 2],
    language: Option<crate::Language>,
}

impl Recording {
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut rows = text.lines().enumerate().filter_map(|(index, row)| {
            let row = row.split_once('#').map_or(row, |(before, _)| before).trim();
            (!row.is_empty()).then_some((index + 1, row))
        });
        let frames = rows
            .next()
            .and_then(
                |(_, row)| match row.split_whitespace().collect::<Vec<_>>().as_slice() {
                    ["frames", count] => count.parse::<u64>().ok(),
                    _ => None,
                },
            )
            .filter(|&count| count > 0)
            .ok_or("回放首行须为 frames <正整数>")?;
        let mut edges = Vec::new();
        let mut clean = Vec::new();
        let mut viewport = None;
        let mut language = None;
        let mut pad: Option<PadState> = None;
        let mut contacts = touch::Contacts::default();
        let mut previous = 1;
        for (line, row) in rows {
            let fields = row.split_whitespace().collect::<Vec<_>>();
            let line_step = fields[0].parse::<u64>().unwrap_or(0);
            clean.push((line_step, fields.join(" ")));
            match fields.as_slice() {
                ["viewport", w, h] if edges.is_empty() && viewport.is_none() => {
                    let dimension = |s: &str| {
                        s.parse::<u32>()
                            .ok()
                            .filter(|n| (1..=4096).contains(n))
                            .ok_or_else(|| format!("回放第 {line} 行画幅每边须为 1 到 4096 像素"))
                    };
                    viewport = Some([dimension(w)?, dimension(h)?]);
                    continue;
                }
                ["language", code] if edges.is_empty() && language.is_none() => {
                    language = Some(
                        crate::Language::try_from((*code).to_owned())
                            .map_err(|_| format!("回放第 {line} 行未知语言代码：{code}"))?,
                    );
                    continue;
                }
                ["viewport" | "language", ..] => {
                    return Err(format!(
                        "回放第 {line} 行画幅和语言须在输入前各指定一次以内"
                    ))
                }
                _ => {}
            }
            let step = fields[0]
                .parse::<u64>()
                .ok()
                .filter(|step| (previous..=frames).contains(step))
                .ok_or_else(|| format!("回放第 {line} 行步号越界或倒序"))?;
            let pressed = |s: &str| match s {
                "down" => Ok(true),
                "up" => Ok(false),
                _ => Err(format!("回放第 {line} 行边沿须为 down 或 up")),
            };
            let action = match fields.as_slice() {
                [_, "pad", "connect"] if pad.is_none() => {
                    pad = Some(PadState::default());
                    Action::Pad(pad.clone())
                }
                [_, "pad", "disconnect"] if pad.is_some() => {
                    pad = None;
                    Action::Pad(None)
                }
                [_, "pad", name, direction] if pad.is_some() => {
                    let button = PadButton::parse(name)
                        .ok_or_else(|| format!("回放第 {line} 行未知手柄键：{name}"))?;
                    let state = pad.as_mut().unwrap();
                    state.set_button(button, pressed(direction)?);
                    Action::Pad(pad.clone())
                }
                [_, "axis", name, value] if pad.is_some() => {
                    let axis = PadAxis::parse(name)
                        .ok_or_else(|| format!("回放第 {line} 行未知手柄轴：{name}"))?;
                    let raw = value
                        .parse::<i16>()
                        .map_err(|_| format!("回放第 {line} 行轴值应为带符号 16 位整数"))?;
                    pad.as_mut()
                        .unwrap()
                        .set_axis(axis, raw)
                        .map_err(|err| format!("回放第 {line} 行：{err}"))?;
                    Action::Pad(pad.clone())
                }
                [_, "pad" | "axis", ..] => {
                    return Err(format!("回放第 {line} 行手柄未连接、重复连接或格式错误"))
                }
                [_, key, direction] => Action::Key(
                    recording(key).ok_or_else(|| format!("回放第 {line} 行不支持键名：{key}"))?,
                    pressed(direction)?,
                ),
                [_, "pointer" | "touch", ..] => contacts.edge(
                    &fields,
                    viewport.unwrap_or(xgc_sim::DEFAULT_UI_VIEWPORT),
                    line,
                )?,
                _ => return Err(format!("回放第 {line} 行须为键盘、手柄、指针或触摸事件")),
            };
            edges.push(Edge { step, action });
            previous = step;
        }
        Ok(Self {
            rows: clean,
            frames,
            edges,
            viewport: viewport.unwrap_or(xgc_sim::DEFAULT_UI_VIEWPORT),
            language,
        })
    }

    pub fn frames(&self) -> u64 {
        self.frames
    }
    pub fn viewport(&self) -> [u32; 2] {
        self.viewport
    }
    pub fn language(&self) -> Option<crate::Language> {
        self.language
    }
    pub fn feed(&self, step: u64, next: &mut usize, input: &mut WindowInput) {
        while let Some(edge) = self.edges.get(*next).filter(|edge| edge.step == step) {
            edge.action.feed(input);
            *next += 1;
        }
    }
    /// 只裁掉截止步之后的输入，同步按下与松开保持文件顺序。
    pub fn through(&self, end: u64) -> Option<String> {
        if !(1..=self.frames).contains(&end) {
            return None;
        }
        let mut out = format!("frames {end}\n");
        for (_, row) in self.rows.iter().take_while(|(step, _)| *step <= end) {
            out.push_str(row);
            out.push('\n');
        }
        Some(out)
    }
}
#[test]
fn replay_report_prefix_keeps_viewport_and_order_not_annotations() {
    let input=Recording::parse("frames 8\nviewport 400 300\n1 D down # who\n1 D up\n2 touch 7 down 30 50 700\n5 touch 7 up 30 50 0").unwrap();
    let prefix = input.through(2).unwrap();
    assert_eq!(
        prefix,
        "frames 2\nviewport 400 300\n1 D down\n1 D up\n2 touch 7 down 30 50 700\n"
    );
    assert_eq!(Recording::parse(&prefix).unwrap().edges.len(), 3);
    assert!(input.through(0).is_none() && input.through(9).is_none());
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn step_recording_keeps_same_step_tap_and_held_keys() {
        let parsed = Recording::parse(
            "# test\r\nframes 4\r\n1 W down\n2 Space down\n2 Space up # tap\n4 W up\n",
        )
        .unwrap();
        assert_eq!(parsed.frames, 4);
        let mut input = WindowInput::default();
        for edge in &parsed.edges[..3] {
            edge.action.feed(&mut input);
        }
        assert!(input.gameplay().keys.contains(&KeyCode::KeyW));
        assert!(!input.gameplay().keys.contains(&KeyCode::Space));
        assert!(input.take_ui_input().confirm);
        assert!(!input.take_ui_input().confirm);
        assert_eq!(
            parsed.edges[3],
            Edge {
                step: 4,
                action: Action::Key(KeyCode::KeyW, false)
            }
        );
    }

    #[test]
    fn recording_accepts_ui_viewport_language_and_pointer_edges() {
        let text="frames 4\nviewport 720 1280\nlanguage ja\n1 P down\n1 P up\n2 pointer down 360 640\n3 pointer up 360 640";
        let recording = Recording::parse(text).unwrap();
        assert_eq!(recording.viewport, [720, 1280]);
        assert_eq!(recording.language, Some(crate::Language::Japanese));
        let mut input = WindowInput::default();
        input.resize(recording.viewport);
        for event in recording.edges {
            event.action.feed(&mut input);
        }
        let ui = input.take_ui_input();
        assert_eq!(ui.viewport, Some([720, 1280]));
        assert_eq!(ui.position, Some([360., 640.]));
        assert!(!ui.primary_down);
        // 改画幅先取消原捕获，随后才处理文件中的按下和松开。
        use xgc_world::UiPointerEdge::{Press, Release};
        assert_eq!(
            ui.pointer_edges,
            [Release(None), Press(ui.position), Release(ui.position)]
        );
        assert!(input.take_ui_input().pointer_edges.is_empty());
    }

    #[test]
    fn recording_rejects_invalid_steps_keys_and_extra_fields() {
        for text in [
            "frames 0",
            "frames 2 extra",
            "frames 2\n0 W down",
            "frames 2\n3 W down",
            "frames 2\n2 W down\n1 W up",
            "frames 2\n1 Copy down",
            "frames 2\n1 W repeat",
            "frames 2\n1 W down extra",
            "frames 2\n1 P down\nviewport 720 1280",
            "frames 2\nviewport 0 1280",
            "frames 2\nviewport 40000 36000",
            "frames 2\nlanguage xx",
            "frames 2\nlanguage ja\nlanguage en",
            "frames 2\nviewport 1 2\nviewport 1 3",
            "frames 2\n1 pointer down 1280 450",
            "frames 2\n1 pointer move NaN 0",
            "frames 2\n1 pointer up 0 0 extra",
        ] {
            assert!(Recording::parse(text).is_err(), "{text}");
        }
    }
}
