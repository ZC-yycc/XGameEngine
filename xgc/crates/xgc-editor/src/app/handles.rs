//! 手柄只在松手时写回编辑世界。拖动预览不占历史，取消也不会截掉重做分支。
mod shape;
use super::{
    egui, personal::Tools, project, snap, theme, EditorApp, EditorState, EntityId, GizmoMode,
};
use shape::{Handle, Shape};
use xgc_world::{plan_transform, GlobalTransform, Transform, TransformIntent, World};

type Triple = [f32; 3];
const BASIS: [Triple; 3] = [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]];

#[derive(Default, Clone, Copy)]
pub(super) struct Coordinates {
    local: bool,
    center: bool,
}

impl Coordinates {
    fn local(self, mode: GizmoMode) -> bool {
        self.local || mode == GizmoMode::Scale
    }

    pub fn controls(&mut self, ui: &mut egui::Ui, mode: GizmoMode) {
        let origin = if self.center { "Center" } else { "Pivot" };
        if ui
            .selectable_label(self.center, origin)
            .on_hover_text("Use branch bounds or the object pivot. Without a mesh, use the pivot.")
            .clicked()
        {
            self.center = !self.center;
        }
        let locked = mode == GizmoMode::Scale;
        if ui
            .add_enabled(
                !locked,
                egui::SelectableLabel::new(
                    self.local(mode),
                    if self.local(mode) { "Local" } else { "World" },
                ),
            )
            .on_hover_text("Switch between world axes and the object's rotated axes")
            .on_disabled_hover_text(
                "Scale uses local axes. Drag the center diamond to scale uniformly.",
            )
            .clicked()
        {
            self.local = !self.local;
        }
    }
}

pub(super) struct Drag {
    pub world: World,
    revision: u64,
    entity: EntityId,
    start: GlobalTransform,
    original: Transform,
    shape: Shape,
    handle: Handle,
    local: bool,
    last: egui::Pos2,
    amount: f32,
    applied: f32,
}

impl Drag {
    fn target(&self, amount: f32, tools: &Tools) -> f32 {
        let quantize = |value, step| if tools.snap { snap(value, step) } else { value };
        match self.shape.mode {
            GizmoMode::Translate if !self.local => {
                let base = self.shape.center[self.handle.axis.unwrap()];
                if amount.abs() < 1e-6 {
                    0.
                } else {
                    quantize(base + amount, tools.grid) - base
                }
            }
            GizmoMode::Translate => quantize(amount, tools.grid),
            GizmoMode::Rotate => quantize(amount, tools.angle_step),
            GizmoMode::Scale => (1. + quantize(amount, tools.scale_step)).max(0.01) - 1.,
        }
    }

    fn intent(&self, value: f32) -> TransformIntent {
        let intent = TransformIntent::new(self.entity);
        if value == 0. {
            return intent
                .local_position(self.original.position)
                .rotation(self.original.rotation)
                .scale(self.original.scale);
        }
        let offset: Triple = std::array::from_fn(|i| self.start.position[i] - self.shape.center[i]);
        let axis = self.handle.axis.map(|a| self.shape.axes[a]);
        let shifted = |intent: TransformIntent, d: Triple| {
            if self.shape.center == self.start.position {
                intent
            } else {
                intent.position(std::array::from_fn(|i| self.shape.center[i] + d[i]))
            }
        };
        match self.shape.mode {
            GizmoMode::Translate => {
                let axis = axis.unwrap();
                intent.position(std::array::from_fn(|i| {
                    self.start.position[i] + axis[i] * value
                }))
            }
            GizmoMode::Scale => {
                let mut scale = self.original.scale;
                let delta = if let Some(k) = self.handle.axis {
                    scale[k] *= 1. + value;
                    let dir = self.shape.axes[k];
                    let along = (0..3).map(|j| dir[j] * offset[j]).sum::<f32>();
                    std::array::from_fn(|j| offset[j] + dir[j] * along * value)
                } else {
                    scale = scale.map(|s| s * (1. + value));
                    offset.map(|d| d * (1. + value))
                };
                shifted(intent.scale(scale), delta)
            }
            GizmoMode::Rotate => {
                let axis = axis.unwrap();
                let (s, c) = (value.to_radians() * 0.5).sin_cos();
                let rotation = [axis[0] * s, axis[1] * s, axis[2] * s, c];
                let rotated = GlobalTransform::compose_position(
                    &GlobalTransform {
                        rotation,
                        ..Default::default()
                    },
                    offset,
                );
                shifted(intent.rotate(axis, value - self.applied), rotated)
            }
        }
    }

    fn update(&mut self, cursor: egui::Pos2, tools: &Tools) -> Result<(), String> {
        self.amount += self.handle.delta(self.last, cursor);
        self.last = cursor;
        let value = self.target(self.amount, tools);
        if value == self.applied {
            return Ok(());
        }
        let commands = plan_transform(&self.world, &self.intent(value))
            .map_err(|_| "Cannot transform this object. Check its parent and scale.")?;
        if !commands.is_empty() {
            let plan = self.world.plan(commands);
            self.world
                .apply(&plan)
                .map_err(|_| "Transform preview failed")?;
        }
        self.applied = value;
        Ok(())
    }

    fn commit(self, state: &mut EditorState) -> Result<(), String> {
        if self.applied == 0. {
            return Ok(());
        }
        let local = self
            .world
            .key(self.entity)
            .and_then(|k| self.world.get::<Transform>(k))
            .ok_or("The object has no transform")?;
        // 固化预览里的局部姿态，父链和后代仍由唯一的变换计划计算。多帧也只写一条历史。
        let intent = TransformIntent::new(self.entity)
            .local_position(local.position)
            .rotation(local.rotation)
            .scale(local.scale);
        let changes =
            plan_transform(state.world(), &intent).map_err(|_| "Cannot apply the transform")?;
        if !changes.is_empty() {
            let plan = state.world().plan(changes);
            state
                .apply_edit_plan(&plan)
                .map_err(|_| "Cannot apply the transform")?;
        }
        Ok(())
    }

    fn feedback(&self, tools: &Tools) -> String {
        let space = if self.local { "Local" } else { "World" };
        let axis = self.handle.axis.map_or("XYZ", |i| ["X", "Y", "Z"][i]);
        let (value, step) = match self.shape.mode {
            GizmoMode::Translate => (
                format!("{:+.3} m", self.applied),
                format!("{} m", tools.grid),
            ),
            GizmoMode::Rotate => (
                format!("{:+.2}°", self.applied),
                format!("{}°", tools.angle_step),
            ),
            GizmoMode::Scale => (
                format!("{:.2}×", self.applied + 1.),
                format!("{}×", tools.scale_step),
            ),
        };
        format!(
            "{space} {axis}    {value}    Snap {}    Esc to cancel",
            if tools.snap { &step } else { "off" }
        )
    }
}

impl EditorApp<'_> {
    pub(super) fn update_drag(&mut self, ctx: &egui::Context) {
        let Some(drag) = self.gizmo.as_mut() else {
            return;
        };
        let (cancel, released, pos) = ctx.input(|i| {
            let canceled = !i.focused
                || i.viewport().close_requested()
                || i.raw.events.iter().any(|e| {
                    matches!(
                        e,
                        egui::Event::Key {
                            key: egui::Key::Escape,
                            pressed: true,
                            ..
                        } | egui::Event::WindowFocused(false)
                    )
                });
            (
                canceled || !i.pointer.primary_down() && !i.pointer.primary_released(),
                i.pointer.primary_released(),
                i.pointer.interact_pos(),
            )
        });
        if cancel
            || self.state.selected() != Some(drag.entity)
            || self.state.is_playing()
            || self.state.world().revision() != drag.revision
            || self.prompt.is_some()
            || self.hud.is_some()
            || self.placement.is_some()
            || self.windows.maximized()
        {
            // 工具栏在本帧稍后才处理快捷键，不能让同一次 Esc 又清掉选择或关闭窗口。
            ctx.input_mut(|i| i.consume_key(i.modifiers, egui::Key::Escape));
            self.status = Some("Transform canceled".into());
            self.gizmo = None;
            ctx.request_repaint();
            return;
        }
        if let Some(cursor) = pos {
            if let Err(error) = drag.update(cursor, &self.tools) {
                self.status = Some(error);
                self.gizmo = None;
                ctx.request_repaint();
                return;
            }
        }
        if released {
            if let Err(error) = self.gizmo.take().unwrap().commit(&mut self.state) {
                self.status = Some(error);
            }
            ctx.request_repaint();
        }
    }

    fn handle_shape(
        &mut self,
        entity: EntityId,
        start: GlobalTransform,
        rect: egui::Rect,
        view: xgc_render::Mat4,
    ) -> Option<Shape> {
        let center = if self.coordinates.center {
            let ids = self.tree.branch(&self.state, entity);
            let bounds = self
                .viewport
                .as_mut()?
                .renderer
                .selection_bounds(self.state.world(), &ids);
            match bounds {
                Ok(Some(b)) => b.center(),
                Ok(None) => start.position,
                Err(_) => {
                    self.status =
                        Some("Cannot measure selection bounds. Switch to Pivot to edit.".into());
                    return None;
                }
            }
        } else {
            start.position
        };
        let mode = self.gizmo_mode;
        let axes = if self.coordinates.local(mode) {
            let rotation = GlobalTransform {
                rotation: start.rotation,
                ..Default::default()
            };
            BASIS.map(|axis| GlobalTransform::compose_position(&rotation, axis))
        } else {
            BASIS
        };
        let length = self.orbit.handle_length(view, center, rect.height());
        Some(Shape {
            center,
            axes,
            length,
            mode,
        })
    }

    pub(super) fn paint_gizmo(
        &mut self,
        painter: &egui::Painter,
        rect: egui::Rect,
        response: &egui::Response,
        size: [u32; 2],
    ) {
        let ctx = &response.ctx;
        self.update_drag(ctx);
        let Some(entity) = self.state.selected() else {
            return;
        };
        let view = self.orbit.view(size).0;
        let mut hint = None;
        if self.gizmo.is_none() {
            let world = self.state.world();
            let Some(key) = world.key(entity) else { return };
            let Some(&original) = world.get::<Transform>(key) else {
                return;
            };
            let start = world
                .get::<GlobalTransform>(key)
                .copied()
                .unwrap_or_else(|| GlobalTransform::from_local(&original));
            let Some(shape) = self.handle_shape(entity, start, rect, view) else {
                return;
            };
            let pressed = response.drag_started_by(egui::PointerButton::Primary);
            let pointer = if pressed {
                ctx.input(|i| i.pointer.press_origin())
            } else {
                response.hover_pos()
            };
            let picked = shape.paint(painter, rect, view, pointer, None);
            if let (Some(handle), Some(last)) = (picked, pointer) {
                if pressed {
                    let source = self.state.world();
                    let mut world = source.empty_with_same_components();
                    if world.restore_world_data(&source.world_data()).is_err() {
                        self.status = Some("Cannot prepare a transform preview".into());
                        return;
                    }
                    self.status = None;
                    self.gizmo = Some(Drag {
                        world,
                        revision: source.revision(),
                        entity,
                        start,
                        original,
                        shape,
                        handle,
                        local: self.coordinates.local(self.gizmo_mode),
                        last,
                        amount: 0.,
                        applied: 0.,
                    });
                    self.update_drag(ctx);
                    ctx.request_repaint();
                } else {
                    let name = handle.axis.map_or("XYZ", |i| ["X", "Y", "Z"][i]);
                    let action = match self.gizmo_mode {
                        GizmoMode::Translate => "Move",
                        GizmoMode::Rotate => "Rotate",
                        GizmoMode::Scale if handle.axis.is_none() => "Scale uniformly",
                        GizmoMode::Scale => "Scale",
                    };
                    hint = Some(format!("{action}   {name}"));
                    ctx.set_cursor_icon(egui::CursorIcon::Grab);
                }
            }
        } else if let Some(drag) = &self.gizmo {
            let mut shape = drag.shape;
            if shape.mode == GizmoMode::Translate {
                let axis = shape.axes[drag.handle.axis.unwrap()];
                for (c, d) in shape.center.iter_mut().zip(axis) {
                    *c += d * drag.applied;
                }
            }
            shape.paint(painter, rect, view, None, Some(drag.handle));
        }
        if let Some(drag) = &self.gizmo {
            hint = Some(drag.feedback(&self.tools));
            ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        if let Some(hint) = hint {
            let galley = painter.layout(
                hint,
                egui::FontId::proportional(14.),
                theme::INK,
                (rect.width() - 32.).max(24.),
            );
            let pos = rect.center_top() + egui::vec2(-galley.size().x * 0.5, 14.);
            painter.rect_filled(
                egui::Rect::from_min_size(pos, galley.size()).expand2(egui::vec2(9., 5.)),
                4.,
                theme::BASE,
            );
            painter.galley(pos, galley, theme::INK);
        }
    }
}
