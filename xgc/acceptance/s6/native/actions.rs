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
    after_release: Vec<egui::Event>,
    deferred_moves: usize,
}

impl Session {
    pub(super) fn input(&mut self, input: &mut egui::RawInput) {
        if !self.after_release.is_empty() {
            input.events.splice(0..0, self.after_release.drain(..));
        }
        if self.position.is_none() {
            return;
        }
        // 释放捕获后 Windows 有时立即补送桌面光标的位置。egui 按整帧末位置
        // 命中控件。把松开之后单独到达的移动放在下一帧开头，事件和值均原样保留。
        if let Some(up) = input.events.iter().position(|e| {
            matches!(
                e,
                egui::Event::PointerButton {
                    button: egui::PointerButton::Primary,
                    pressed: false,
                    ..
                }
            )
        }) {
            let rest = &input.events[up + 1..];
            if !rest.is_empty()
                && rest
                    .iter()
                    .all(|e| matches!(e, egui::Event::PointerMoved(_)))
            {
                self.deferred_moves += rest.len();
                self.after_release = input.events.split_off(up + 1);
            }
        }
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
                assert!(self.after_release.is_empty());
                println!("s6 after_release_moves={}", self.deferred_moves);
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
        println!(
            "s6 action={} round={round} kind={} selected={id} name={name} hash={hash:016x} undo={} redo={} hwnd=0x{:x} x={} y={} update_ns={} tessellation_ns={} painter_ns={} acquire_ns={} submit_ns={} present_ns={}",
            self.index, STEPS[step], state.can_undo(), state.can_redo(), frame.hwnd, self.position.map_or(0, |p| p.x as i32), self.position.map_or(0, |p| p.y as i32),
            frame.update_wall.as_nanos(), frame.tessellate_wall.as_nanos(),
            frame.painter_wall.as_nanos(), sw.acquire_wall.as_nanos(), sw.submit_wall.as_nanos(),
            sw.present_wall.as_nanos()
        );
    }
}
