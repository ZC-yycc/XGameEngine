//! 原生消息经 winit、egui 和生产控件处理。下一帧核对上次 present 回执和世界状态。

use super::{surface, EditorApp, EntityId, Name, Receipt, HASH};
use eframe::{egui, App as _};

const STEPS: [&str; 6] = ["select", "focus", "edit", "undo", "redo", "restore"];
const ROUNDS: usize = 10;

#[derive(Default)]
pub(super) struct Session {
    index: usize,
    pending: Option<Receipt>,
    wait: usize,
    edited: u64,
    position: Option<egui::Pos2>,
    arrived: Option<std::time::Instant>,
    click: Option<(isize, egui::Pos2)>,
    after_release_moves: usize,
}

impl Session {
    pub(super) fn input(&mut self, input: &egui::RawInput) {
        let Some(click) = surface::take_click() else {
            return;
        };
        assert_eq!(self.position, Some(click.1));
        assert!(self.click.replace(click).is_none());
        // 只读检查原始帧。松开后若已出现桌面移动，整次采集作废，不能改写事件队列。
        let mut edges = 0;
        for event in &input.events {
            match event {
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pos,
                    pressed,
                    ..
                } => {
                    assert_eq!(*pos, click.1);
                    assert_eq!(*pressed, edges == 0);
                    edges += 1;
                }
                egui::Event::PointerMoved(_) if edges == 2 => self.after_release_moves += 1,
                _ => {}
            }
        }
        assert_eq!(edges, 2, "按下和松开必须在同一帧到达");
        assert_eq!(self.after_release_moves, 0, "松开后同帧出现额外移动");
    }

    pub(super) fn update(
        &mut self,
        app: &mut EditorApp<'_>,
        ctx: &egui::Context,
        frame: &mut eframe::Frame,
    ) -> bool {
        if let Some(receipt) = self.pending.take() {
            let completed = receipt
                .lock()
                .unwrap()
                .take()
                .expect("操作帧未完成 present");
            self.verify(app, completed);
            self.index += 1;
            self.wait = 0;
            self.position = None;
            self.arrived = None;
            if self.index == STEPS.len() * ROUNDS {
                super::check_city(&app.state);
                println!("s6 after_release_moves={}", self.after_release_moves);
                println!("s6 actions_completed={}", self.index);
                return true;
            }
        }
        let id = self.index / STEPS.len() % 2 + 1;
        let step = self.index % STEPS.len();
        let received = ctx.input(|i| {
            if step == 2 {
                i.events
                    .iter()
                    .any(|e| matches!(e, egui::Event::Text(t) if t.eq_ignore_ascii_case("x")))
            } else {
                i.pointer.primary_released()
            }
        });
        app.update(ctx, frame);
        if self.wait == 0 {
            let label = match step {
                0 => {
                    assert_ne!(app.state.selected(), Some(EntityId::from_raw(id as u64)));
                    format!("{id}  building-000-{id:03}  (parent 0)")
                }
                1 => format!("building-000-{id:03}"),
                2 => "type".into(),
                3 | 5 => "Undo".into(),
                4 => "Redo".into(),
                _ => unreachable!(),
            };
            surface::arm(ctx, label);
        } else if step != 2 && self.position.is_none() {
            // Win32 合并移动消息时下一帧仍可能停在上个按钮，等目标稳定后再点击。
            let expected = surface::target(ctx);
            let actual = ctx.input(|i| i.pointer.latest_pos());
            if actual == Some(expected) {
                if self
                    .arrived
                    .get_or_insert_with(std::time::Instant::now)
                    .elapsed()
                    .as_millis()
                    >= 60
                {
                    self.position = actual;
                    surface::arm(ctx, "click".into());
                }
            } else {
                self.arrived = None;
                // 捕获结束后系统可能补送一次桌面坐标。只重发悬停，绝不重试点击。
                surface::arm(ctx, "hover".into());
                assert!(
                    self.wait < 120,
                    "悬停目标 {expected:?}，当前位置 {actual:?}"
                );
            }
        } else if received {
            if step != 2 {
                let buttons = ctx.input(|i| {
                    i.events
                        .iter()
                        .filter_map(|e| match e {
                            egui::Event::PointerButton {
                                pos,
                                pressed,
                                button: egui::PointerButton::Primary,
                                ..
                            } => Some((*pos, *pressed)),
                            _ => None,
                        })
                        .collect::<Vec<_>>()
                });
                let target = self.position.unwrap();
                assert_eq!(
                    buttons,
                    [(target, true), (target, false)],
                    "点击事件和控件位置不符"
                );
                assert_eq!(
                    self.position,
                    ctx.input(|i| i.pointer.latest_pos()),
                    "点击位置漂移"
                );
                assert!(
                    ctx.input(|i| i.pointer.primary_clicked()),
                    "操作 {} 未触发点击 {:?}",
                    STEPS[step],
                    self.position
                );
            }
            if step == 1 {
                assert!(
                    ctx.wants_keyboard_input(),
                    "名称框未获得焦点，指针位置 {:?}",
                    ctx.input(|i| i.pointer.latest_pos())
                );
            }
            if step == 2 {
                surface::arm(ctx, "release".into());
            }
            let viewport = app.viewport.as_ref().expect("原生视口");
            assert_eq!(viewport.size, [800, 450]);
            let stats = app.native_s6_stats.expect("操作帧视口渲染失败");
            assert_eq!(stats.draws, 2_000);
            assert_eq!(stats.directional_shadow_passes, 4);
            self.pending = Some(surface::request(ctx, 0, None, viewport.id));
        }
        self.wait += 1;
        assert!(self.wait <= 120, "等待原生输入超时：{} / {id}", STEPS[step]);
        false
    }

    fn verify(&mut self, app: &EditorApp<'_>, frame: surface::WindowFrame) {
        let round = self.index / STEPS.len();
        let id = (round % 2 + 1) as u64;
        let step = self.index % STEPS.len();
        let state = &app.state;
        let entity = EntityId::from_raw(id);
        assert_eq!(
            state.selected(),
            Some(entity),
            "选择实体 {id} 失败，指针位置 {:?}",
            self.position
        );
        let world = state.world();
        let name = &world.get::<Name>(world.key(entity).unwrap()).unwrap().value;
        let hash = world.state_hash();
        let changed = matches!(step, 2 | 4);
        assert_eq!(
            state.can_undo(),
            changed,
            "操作 {} 后名称 {name}，状态 {:?}",
            STEPS[step],
            app.status
        );
        assert_eq!(state.can_redo(), !changed);
        assert!(state.is_dirty() && !state.is_playing());
        assert_eq!(world.len(), 50_000);
        if changed {
            assert!(name.eq_ignore_ascii_case(&format!("building-000-{id:03}x")));
            assert_ne!(hash, HASH);
            if step == 2 {
                self.edited = hash;
            } else {
                assert_eq!(hash, self.edited);
                assert_eq!(app.status.as_deref(), Some("已重做"));
            }
        } else {
            assert_eq!(name, &format!("building-000-{id:03}"));
            assert_eq!(hash, HASH);
            if matches!(step, 3 | 5) {
                assert_eq!(app.status.as_deref(), Some("已撤销"));
            }
        }
        let sw = frame.surface;
        if step != 2 {
            let (hwnd, pos) = self.click.take().expect("缺少根窗口点击回执");
            assert_eq!(hwnd, frame.hwnd);
            assert_eq!(Some(pos), self.position);
            println!(
                "s6 paint_click={} hwnd=0x{hwnd:x} x={} y={}",
                self.index, pos.x as i32, pos.y as i32
            );
        }
        println!(
            "s6 action={} round={round} kind={} selected={id} name={name} hash={hash:016x} undo={} redo={} hwnd=0x{:x} x={} y={} update_ns={} tessellation_ns={} painter_ns={} acquire_ns={} submit_ns={} present_ns={}",
            self.index, STEPS[step], state.can_undo(), state.can_redo(), frame.hwnd, self.position.map_or(0, |p| p.x as i32), self.position.map_or(0, |p| p.y as i32),
            frame.update_wall.as_nanos(), frame.tessellate_wall.as_nanos(),
            frame.painter_wall.as_nanos(), sw.acquire_wall.as_nanos(), sw.submit_wall.as_nanos(),
            sw.present_wall.as_nanos()
        );
    }
}
