//! 层级树只创建游戏内控件。布局、脚本和输入由已有的画布、检查器和游戏系统处理。
use super::*;
use xgc_world::{
    Command, ComponentData, EntityData, GlobalTransform, Name, Parent, PrefabInstance, Transform,
    UiInteraction,
};

#[derive(Clone, Copy, PartialEq)]
enum Control {
    Panel,
    Text,
    Button,
    Image,
}

impl Control {
    fn label(self) -> &'static str {
        match self {
            Self::Panel => "UI Panel",
            Self::Text => "UI Text",
            Self::Button => "UI Button",
            Self::Image => "UI Image",
        }
    }

    fn element(self, name: &str) -> UiElement {
        let mut e = UiElement {
            interactable: self == Self::Button,
            text_align: "center".into(),
            ..Default::default()
        };
        match self {
            Self::Panel => {
                e.background = [0.012, 0.015, 0.022, 0.95];
                e.corner_radius = 10.;
            }
            Self::Text => {
                e.kind = "text".into();
                e.text = name.into();
                e.text_size = 26.;
            }
            Self::Button => {
                e.kind = "button".into();
                e.text = name.into();
                e.background = [0.018, 0.098, 0.32, 1.];
                e.border_color = [0.11, 0.29, 0.66, 1.];
                e.border_width = 1.;
                e.corner_radius = 6.;
                e.padding = 6.;
            }
            Self::Image => {
                e.kind = "image".into();
                e.image_mode = "preserve".into();
                e.border_width = 1.;
            }
        }
        e
    }

    fn size(self) -> egui::Vec2 {
        match self {
            Self::Panel => vec2(400., 360.),
            Self::Text | Self::Button => vec2(240., 48.),
            Self::Image => vec2(96., 96.),
        }
    }
}

// 连续创建时，选中面板或它的直接子控件都指向同一容器。普通三维对象不能充当画布父级。
fn panel(world: &World, id: EntityId) -> Option<EntityId> {
    let key = world.key(id)?;
    if world.get::<UiElement>(key)?.kind == "panel" {
        return Some(id);
    }
    let parent = world.get::<Parent>(key)?.entity;
    (world.get::<UiElement>(world.key(parent)?)?.kind == "panel").then_some(parent)
}

fn check_parent(world: &World, mut parent: Option<EntityId>) -> Result<(), String> {
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = parent {
        if !seen.insert(id) {
            return Err("Fix the parent cycle before adding a control.".into());
        }
        let k = world.key(id).ok_or("Repair the missing parent first.")?;
        if world.get::<PrefabInstance>(k).is_some_and(|p| !p.root) {
            return Err("Select the prefab root or a panel outside the prefab.".into());
        }
        parent = world.get::<Parent>(k).map(|p| p.entity);
    }
    Ok(())
}

fn name_for(world: &World, control: Control) -> String {
    let base = control.label().trim_start_matches("UI ");
    let mut names = std::collections::HashSet::new();
    world.for_each::<Name>(|_, n| {
        names.insert(n.value.clone());
    });
    if !names.contains(base) {
        return base.into();
    }
    (2..)
        .map(|i| format!("{base} {i}"))
        .find(|name| !names.contains(name))
        .unwrap()
}

// 只在当前画幅的可见区域找空位。面板从上往下排，根控件优先居中。
fn place(
    world: &World,
    parent: Option<EntityId>,
    viewport: [u32; 2],
    control: Control,
    e: &mut UiElement,
) -> Result<(), String> {
    check_parent(world, parent)?;
    let mut tree = UiLayoutTree::default();
    let size = viewport.map(|v| v as f32);
    tree.resolve(world, size);
    let canvas = Rect::from_min_size(Pos2::ZERO, size.into());
    let (bounds, visible) = if let Some(id) = parent {
        let l = tree
            .get(id)
            .filter(|l| l.visible)
            .ok_or("Show the panel before adding a control.")?;
        (
            rect(l.rect),
            rect(l.rect).intersect(rect(l.clip)).intersect(canvas),
        )
    } else {
        (canvas, canvas)
    };
    let available = visible.shrink(12.);
    let mut extent = control.size();
    if control != Control::Panel {
        extent.x = extent.x.min(available.width().max(96.));
    }
    let occupied: Vec<_> = tree
        .resolved()
        .filter_map(|(k, l)| {
            if !l.visible
                || !world.has::<UiLayout>(k)
                || world.get::<Parent>(k).map(|p| p.entity) != parent
            {
                return None;
            }
            let r = rect(l.rect).intersect(rect(l.clip));
            r.is_positive().then_some(r)
        })
        .collect();
    let center = available.center();
    let step = extent + vec2(12., 12.);
    let fits = |r: &Rect| {
        available.contains_rect(*r) && !occupied.iter().any(|other| r.expand(6.).intersects(*other))
    };
    let mut candidates = Vec::new();
    if parent.is_none() {
        candidates.push(Rect::from_center_size(center, extent));
    }
    // 画幅来自编辑器的固定分辨率列表。每一列先试中线，再向两侧放置。
    for col in 0..=(canvas.width() / step.x) as i32 {
        for side in [1., -1.] {
            if col == 0 && side < 0. {
                continue;
            }
            let x = center.x + side * col as f32 * step.x;
            for row in 0..=(canvas.height() / step.y) as i32 {
                let y = available.top() + extent.y * 0.5 + row as f32 * step.y;
                candidates.push(Rect::from_center_size(pos2(x, y), extent));
            }
        }
    }
    let target = candidates
        .into_iter()
        .find(fits)
        .ok_or("Not enough free space. Resize the panel or move existing controls.")?;
    let anchor = if parent.is_some() {
        [0.5, 0.]
    } else {
        [0.5, 0.5]
    };
    let origin = bounds.min + bounds.size() * egui::Vec2::from(anchor);
    e.anchor_min = anchor;
    e.anchor_max = anchor;
    e.offset_min = (target.min - origin).into();
    e.offset_max = (target.max - origin).into();
    Ok(())
}

impl EditorApp<'_> {
    pub(in crate::app) fn hud_create_menu(&mut self, ui: &mut Ui) {
        let parent = self
            .state
            .selected()
            .and_then(|id| panel(self.state.world(), id));
        let enabled = self.state.group().is_empty()
            && !self.state.is_playing()
            && self.prompt.is_none()
            && !self.windows.exporting()
            && !self.hud.as_ref().is_some_and(Canvas::dragging);
        ui.separator();
        ui.colored_label(MUTED, "Scene root");
        for kind in [
            Control::Panel,
            Control::Text,
            Control::Button,
            Control::Image,
        ] {
            if kind == Control::Text {
                if let Some(id) = parent {
                    ui.colored_label(MUTED, format!("Inside panel #{id}"));
                }
            }
            if ui
                .add_enabled(enabled, egui::Button::new(kind.label()))
                .on_disabled_hover_text(
                    "Finish the current operation and select at most one object.",
                )
                .clicked()
            {
                ui.close_menu();
                if self.name_ready() {
                    let target = if kind == Control::Panel { None } else { parent };
                    if let Err(e) = self.create_control(kind, target) {
                        self.status = Some(e);
                    }
                }
                return;
            }
        }
    }

    fn create_control(&mut self, kind: Control, parent: Option<EntityId>) -> Result<(), String> {
        let viewport = self.hud.as_ref().map_or(DEFAULT_UI_VIEWPORT, |c| c.size);
        let world = self.state.world();
        let name = name_for(world, kind);
        let mut element = kind.element(&name);
        place(world, parent, viewport, kind, &mut element)?;
        // 加载词条失败也必须发生在领取工程 ID 之前。
        let canvas = self
            .hud
            .is_none()
            .then(|| Canvas::new(&self.state))
            .transpose()
            .map_err(|_| "Cannot open HUD Canvas. Check the project translations and input map.")?;
        let id = self
            .state
            .spawn_batch(|world, id| {
                let mut data = EntityData::new(id);
                data.components.extend([
                    ComponentData::from_component(&Name {
                        value: name.clone(),
                    }),
                    ComponentData::from_component(&Transform::default()),
                    ComponentData::from_component(&GlobalTransform::default()),
                    ComponentData::from_component(&element),
                    ComponentData::from_component(&UiLayout::default()),
                ]);
                if let Some(entity) = parent {
                    data.components
                        .push(ComponentData::from_component(&Parent { entity }));
                }
                if kind == Control::Button {
                    data.components
                        .push(ComponentData::from_component(&UiInteraction::default()));
                }
                Ok((world.plan(vec![Command::Spawn { data }]), id))
            })
            .map_err(|_| {
                "Control not created. Check the scene, project manifest and write access."
            })?;
        self.reveal_object(id);
        if let Some(c) = canvas {
            self.hud = Some(c);
        } else if let Some(c) = &mut self.hud {
            c.end_test();
            c.center = None;
        }
        let hint = if self.state.inspector_pin().is_some() {
            "Unlock the Inspector to edit this control."
        } else {
            self.show_inspector();
            if kind == Control::Image {
                "Choose a texture in the Image field."
            } else {
                "Drag the handles to resize."
            }
        };
        self.status = Some(format!("Created {name} #{id}. {hint}"));
        Ok(())
    }
}
