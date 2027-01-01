//! UI09 实窗验收。仅本进程的两个空白测试窗，验证原生按键、焦点与跨窗释放。
use std::{cell::RefCell, rc::Rc, time::Duration};
use xgc_editor::native::{
    self,
    fonts::{install, Sources},
};
use xgc_ui::{
    draw::{Color, DrawList, Painter},
    input::{Action, Binding, Phase, Reply, Role},
    layout::{Pixels, Theme},
    native::{
        Application, Event, Frame, PhysicalPosition, PhysicalSize, Window, WindowEvent, WindowKey,
        Windows,
    },
    text::{Fonts, GlyphCache, Style},
    Button, WidgetId,
};

type Queue = Rc<RefCell<Vec<(WidgetId, Action)>>>;
struct Probe {
    scene: Option<xgc_render::GpuContext>,
    captured: [bool; 2],
    fonts: Fonts,
    atlas: GlyphCache,
    painter: Option<Painter>,
    queue: Queue,
    windows: Vec<WindowKey>,
    controls: Vec<WidgetId>,
    ready: [bool; 2],
    value: String,
    begun: usize,
    submitted: usize,
    cancelled: usize,
    drops: usize,
    ended: usize,
    composing: bool,
}

impl Probe {
    fn open(&mut self, w: &mut Windows<'_, ()>) -> Result<(), String> {
        for i in 0..2 {
            let k = w.open(
                Window::default_attributes()
                    .with_title(["XGC Input Source", "XGC Input Destination"][i])
                    .with_active(i == 0)
                    .with_position(PhysicalPosition::new(40 + 415 * i as i32, 74))
                    .with_inner_size(PhysicalSize::new(336, 162)),
            )?;
            self.windows.push(k);
        }
        for (i, name) in ["Rename", "Name", "Drag selection", "Drop selection here"]
            .into_iter()
            .enumerate()
        {
            let t = w.tree(self.windows[usize::from(i == 3)]).unwrap();
            let id = t.mount(t.root(), Button::new(name))?;
            self.controls.push(id);
            t.bind(
                id,
                Binding {
                    role: if i == 1 { Role::Text } else { Role::Button },
                    name: name.into(),
                    draggable: i == 2,
                    accepts_drop: i == 3,
                },
            )?;
            let queue = self.queue.clone();
            t.on_input(id, move |e| {
                if e.phase == Phase::Target {
                    match e.action {
                        Action::Activate { .. }
                        | Action::Submit(_)
                        | Action::Cancel
                        | Action::DragStart
                        | Action::DragEnd { .. }
                        | Action::Drop { .. }
                        | Action::Focus(_)
                        | Action::Edited => {
                            queue.borrow_mut().push((id, e.action.clone()));
                        }
                        _ => {}
                    }
                    if matches!(e.action, Action::Drop { .. }) {
                        return Reply::Handled;
                    }
                }
                Reply::Pass
            })?;
        }
        self.scene = Some(native::scene_gpu(w.graphics().unwrap()));
        self.painter = Some(Painter::new(w.graphics().unwrap().device()));
        let sender = w.sender();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_secs(65));
            let _ = sender.send(());
        });
        Ok(())
    }

    fn consume(&mut self, w: &mut Windows<'_, ()>) -> Result<(), String> {
        let [button, field, drag, target] = self.controls[..] else {
            unreachable!()
        };
        let t = w.tree(self.windows[0]).unwrap();
        let active = t.draft().is_some_and(|d| d.composing());
        if active != self.composing {
            println!("preedit={active}");
            self.composing = active;
        }
        for (id, action) in self.queue.take() {
            match action {
                Action::Focus(true) if id == button => println!("focus=rename"),
                Action::Activate { .. } if id == button => {
                    t.begin_edit(field, self.value.clone())?;
                    self.begun += 1;
                    println!("begin={}", self.begun);
                }
                Action::Edited if id == field => {
                    let d = t.draft().unwrap();
                    println!("draft_bytes={}", d.text().len());
                }
                Action::Submit(s) if id == field => {
                    assert_eq!(s, "12");
                    assert_eq!(t.focused(), Some(button));
                    self.value = s;
                    self.submitted += 1;
                    println!("submit={} focus_restored=true", self.submitted);
                }
                Action::Cancel if id == field => {
                    assert_eq!(t.focused(), Some(button));
                    assert_eq!(self.value, "12");
                    self.cancelled += 1;
                    println!("cancel={} unchanged=true", self.cancelled);
                }
                Action::DragStart if id == drag => println!("drag=start"),
                Action::Drop { source, point } if id == target => {
                    assert_eq!(source, drag);
                    assert_eq!(point, [32., 12.]);
                    self.drops += 1;
                    println!("drop={} local={point:?}", self.drops);
                }
                Action::DragEnd { accepted } if id == drag => {
                    assert!(accepted);
                    assert!(t.captured().is_none() && !t.keyboard().pointer_busy);
                    self.ended += 1;
                    println!("drag=end released=true");
                }
                _ => {}
            }
        }
        if self.ended > 0 {
            assert_eq!(
                (
                    self.begun,
                    self.submitted,
                    self.cancelled,
                    self.drops,
                    self.ended
                ),
                (2, 1, 1, 1, 1)
            );
            for &key in &self.windows {
                let tree = w.tree(key).unwrap();
                assert!(tree.draft().is_none() && tree.captured().is_none());
                assert!(w.close(key));
            }
        }
        Ok(())
    }
}

impl Application for Probe {
    type Message = ();
    fn event(&mut self, w: &mut Windows<'_, ()>, event: Event<()>) -> Result<(), String> {
        match event {
            Event::Started => self.open(w)?,
            Event::Message(()) => return Err("The input test timed out.".into()),
            Event::Window(_, WindowEvent::CloseRequested | WindowEvent::Destroyed) => {
                return Err("The input test was interrupted.".into())
            }
            Event::Presented(k) => {
                let i = usize::from(k == self.windows[1]);
                if !self.ready[i] {
                    self.ready[i] = true;
                    if self.ready == [true, true] {
                        let t = w.tree(self.windows[0]).unwrap();
                        let y = t.geometry(self.controls[2]).unwrap().visible.min[1] + 8;
                        println!("ready drag_y={y}");
                    }
                }
            }
            _ => {}
        }
        self.consume(w)
    }

    fn draw(&mut self, mut frame: Frame<'_>) -> Result<(), String> {
        let main = frame.key == self.windows[0];
        let controls = if main {
            &self.controls[..3]
        } else {
            &self.controls[3..]
        };
        let scale = frame.info.scale_factor as f32;
        let theme = Theme {
            control_height: 36.,
            ..Theme::default()
        };
        frame.layout(theme, &mut |s, p| self.fonts.measure(s, p))?;
        let mut labels = Vec::new();
        let t = &mut frame.tree;
        for &id in controls {
            let rect = t.geometry(id).unwrap().visible;
            let text = if id == self.controls[1] {
                t.draft().map_or(self.value.as_str(), |d| d.text())
            } else {
                &t.get::<Button>(id).unwrap().label
            };
            let layout = self.fonts.layout(text, 14. * scale, Style::Ui)?;
            labels.push((id, rect, layout));
        }
        let painter = self.painter.as_mut().unwrap();
        self.atlas.prepare(
            &self.fonts,
            painter,
            frame.gpu.device(),
            frame.gpu.queue(),
            &labels.iter().map(|(_, _, l)| l).collect::<Vec<_>>(),
        )?;
        let panel = t.geometry(t.root()).unwrap().visible;
        let mut list = DrawList::new(panel.size());
        list.rect(panel, Color::rgb(26, 29, 35));
        let accent = Color::rgb(123, 192, 255);
        for (id, rect, line) in labels {
            let focused = t.focused() == Some(id);
            let fill = if focused {
                Color::rgb(44, 68, 94)
            } else if t.hovered().is_some_and(|hit| hit.widget == id) {
                Color::rgb(55, 61, 73)
            } else {
                Color::rgb(34, 38, 46)
            };
            list.rect(rect, fill);
            let [left, top] = rect.min.map(|v| v as f32);
            let y = top + (rect.size()[1] as f32 - line.size()[1]) * 0.5;
            let origin = [left + 12. * scale, y];
            if focused {
                let base = rect.max[1] as f32 - 1.;
                list.line([left, base], [rect.max[0] as f32, base], 2., accent);
            }
            if id == self.controls[1] {
                if let Some(draft) = t.draft() {
                    let range = draft.selection();
                    let x = |byte| origin[0] + line.caret(byte).unwrap().position[0];
                    let caret = x(draft.cursor());
                    let area = Pixels {
                        min: [caret as u32, y as u32],
                        max: [caret as u32 + 2, (y + line.size()[1]) as u32],
                    };
                    if !range.is_empty() {
                        list.rect(
                            Pixels {
                                min: [x(range.start) as u32, area.min[1]],
                                max: [x(range.end) as u32, area.max[1]],
                            },
                            Color::rgb(54, 103, 151),
                        );
                    }
                    list.rect(area, accent);
                    t.set_ime_area(area);
                }
            }
            self.atlas.draw(&mut list, &line, origin, Color::WHITE)?;
        }
        if main {
            if let Some(dir) = std::env::var_os("XGC_WINDOWS_OUTPUT") {
                let index = usize::from(t.draft().is_some());
                if !self.captured[index] {
                    let (bytes, _) = native::capture(self.scene.as_ref().unwrap(), painter, &list)?;
                    let name = ["before", "selection"][index];
                    let path = std::path::PathBuf::from(dir).join(format!("input-{name}.rgba"));
                    std::fs::write(path, &bytes).map_err(|e| e.to_string())?;
                    println!("paint={name} size={:?}", panel.size());
                    self.captured[index] = true;
                }
            }
        }
        frame.paint(painter, &list)?;
        Ok(())
    }
}

fn main() -> Result<(), String> {
    let fonts = install(Sources::Bundled)?;
    let mut probe = Probe {
        scene: None,
        captured: [false; 2],
        atlas: GlyphCache::new(&fonts),
        fonts,
        painter: None,
        queue: Queue::default(),
        windows: Vec::new(),
        controls: Vec::new(),
        ready: [false; 2],
        value: "Dawnline".into(),
        begun: 0,
        submitted: 0,
        cancelled: 0,
        drops: 0,
        ended: 0,
        composing: false,
    };
    native::run(&mut probe)?;
    assert_eq!(probe.ended, 1);
    println!("verified source=1 destination=1 duplicate=0");
    Ok(())
}
