//! 按原画幅求解位移。预览只改世界副本，松键时一次提交发生变化的反射字段。
use super::{element, Source};
use crate::EditorState;
use xgc_base::EntityId;
use xgc_reflect::Component;
use xgc_world::{Command, UiElement, UiLayoutTree, World};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Handle {
    Move,
    Edge([i8; 2]),
    AnchorMin,
    AnchorMax,
    AnchorPair,
}

#[derive(Clone, Copy, PartialEq)]
pub(crate) struct View {
    pub image: [f32; 4],
    pub size: [u32; 2],
}

pub(crate) struct Drag {
    id: EntityId,
    source: Source,
    origin: [f32; 2],
    view: View,
    handle: Handle,
    parent: [f32; 2],
    initial: UiElement,
    initial_size: [f32; 2],
    preview: World,
}

impl Drag {
    pub(crate) fn begin(
        state: &EditorState,
        tree: &UiLayoutTree,
        handle: Handle,
        origin: [f32; 2],
        view: View,
    ) -> Result<Self, String> {
        let id = state.selected().ok_or("Select a HUD element first")?;
        let world = state.world();
        if state.is_playing()
            || view.size.contains(&0)
            || !view.image.into_iter().chain(origin).all(f32::is_finite)
            || view.image[2] <= 0.
            || view.image[3] <= 0.
        {
            return Err("Cannot edit this HUD preview".into());
        }
        let initial = element(world, id)
            .ok_or("The HUD element is missing")?
            .clone();
        let [_, _, w, h] = tree.get(id).ok_or("The HUD layout is missing")?.rect;
        let [_, _, pw, ph] = tree.parent_rect(id).ok_or("The parent layout is missing")?;
        let (source, preview) = Source::preview(state)?;
        Ok(Self {
            id,
            source,
            origin,
            view,
            handle,
            parent: [pw, ph],
            initial,
            initial_size: [w, h],
            preview,
        })
    }

    pub(crate) fn world(&self) -> &World {
        &self.preview
    }

    pub(crate) fn current(&self, state: &EditorState) -> bool {
        self.source.current(state) && state.selected() == Some(self.id)
    }

    pub(crate) fn same_view(&self, view: View) -> bool {
        self.view == view
    }

    pub(crate) fn update(&mut self, pos: [f32; 2]) -> bool {
        let delta: [f32; 2] = std::array::from_fn(|i| {
            ((pos[i] - self.origin[i]) * self.view.size[i] as f32 / self.view.image[2 + i]).round()
        });
        if !delta.into_iter().all(f32::is_finite) {
            return false;
        }
        let Some(k) = self.preview.key(self.id) else {
            return false;
        };
        let Some(e) = self.preview.get_mut::<UiElement>(k) else {
            return false;
        };
        let base = &self.initial;
        for i in 0..2 {
            let (mut min, mut max) = (base.offset_min[i], base.offset_max[i]);
            let (mut a, mut b) = (base.anchor_min[i], base.anchor_max[i]);
            let span = self.parent[i];
            match self.handle {
                Handle::Move => {
                    min += delta[i];
                    max += delta[i];
                }
                Handle::Edge(edge) => match edge[i] {
                    -1 => min += delta[i].min(self.initial_size[i] - 1.),
                    1 => max += delta[i].max(1. - self.initial_size[i]),
                    _ => {}
                },
                kind if span > 0. && delta[i] != 0. => {
                    // 抵消锚点在父框上的位移，当前画幅不跳动，其他画幅按新锚点求解。
                    let snap = |v: f32| {
                        [0., 0.5, 1.]
                            .into_iter()
                            .find(|n| (v - n).abs() * span <= 3.)
                            .unwrap_or(v)
                            .clamp(0., 1.)
                    };
                    let step = delta[i] / span;
                    match kind {
                        Handle::AnchorMin => a = snap(a + step).min(b),
                        Handle::AnchorMax => b = snap(b + step).max(a),
                        _ => {
                            a = snap(a + step);
                            b = a;
                        }
                    }
                    min += (base.anchor_min[i] - a) * span;
                    max += (base.anchor_max[i] - b) * span;
                }
                _ => {}
            }
            e.offset_min[i] = min;
            e.offset_max[i] = max;
            e.anchor_min[i] = a;
            e.anchor_max[i] = b;
        }
        true
    }

    pub(crate) fn finish(mut self, state: &mut EditorState, point: [f32; 2]) -> Result<(), String> {
        if !self.current(state) || !self.update(point) {
            return Ok(());
        }
        let Some(next) = element(&self.preview, self.id) else {
            return Ok(());
        };
        let mut commands = Vec::new();
        for name in ["anchor_min", "anchor_max", "offset_min", "offset_max"] {
            let Some(value) = next.get_field(name) else {
                continue;
            };
            if self.initial.get_field(name).as_ref() != Some(&value) {
                commands.push(Command::SetField {
                    entity: self.id,
                    component: UiElement::ID,
                    field: name.into(),
                    value,
                });
            }
        }
        if !commands.is_empty() {
            let plan = state.world().plan(commands);
            state.apply_edit_plan(&plan)?;
        }
        Ok(())
    }
}
