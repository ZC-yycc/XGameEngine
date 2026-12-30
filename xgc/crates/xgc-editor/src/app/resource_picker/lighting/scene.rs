//! 场景对照只在作者请求时截取。共用一次捕获的机位、环境、显隐和画质，不把候选写进编辑世界。
use super::{
    egui, egui_wgpu, EditorApp, EditorState, EntityId, GpuContext, Image, Material, Picker,
    Preview, Renderer, Ui, World, FIELD, GOLD, MUTED, SIZE,
};
use std::collections::HashSet;
use xgc_render::{Mat4, SceneView};
use xgc_world::SceneEnvironment;

pub(super) struct Capture {
    textures: [egui::TextureId; 2],
    revision: u64,
    environment: SceneEnvironment,
}

struct Plan {
    world: World,
    id: EntityId,
    reference: String,
    expected: xgc_render::MaterialAsset,
    camera: (Mat4, [f32; 3]),
}

impl Plan {
    fn read(app: &EditorApp<'_>, picker: &Picker, id: EntityId) -> Result<Self, &'static str> {
        let state = &app.state;
        if state.is_playing() {
            return Err("Stop Play to capture the edit scene.");
        }
        if !picker
            .binding
            .as_ref()
            .is_some_and(|b| b.current(state, picker.slot, id))
        {
            return Err("Target changed. Reopen the material field.");
        }
        if app.tree.hidden().contains(&id) {
            return Err("Target is hidden. Show it and capture again.");
        }
        let path = picker.path.as_deref().ok_or("No material selected.")?;
        let Some(Ok(preview @ Preview::Material(candidate))) = &picker.preview else {
            return Err("Refresh the material list.");
        };
        let expected = app
            .resources
            .as_ref()
            .and_then(|lib| lib.reference(path).ok())
            .ok_or("Refresh the material list.")?;
        let reference = state
            .validated_reference(picker.slot, path, expected, Some(preview))
            .map_err(|_| "Material changed. Refresh the list.")?;
        let source = state.world();
        let key = source.key(id).ok_or("Target removed.")?;
        if source.primary_model(key).is_none_or(str::is_empty) {
            return Err("No primary mesh.");
        }
        let mut world = source.empty_with_same_components();
        world
            .restore_world_data(&source.world_data())
            .map_err(|_| "Could not copy the scene.")?;
        Ok(Self {
            world,
            id,
            reference,
            expected: candidate.clone(),
            camera: app.orbit.view(SIZE),
        })
    }

    fn render(
        mut self,
        ctx: &GpuContext,
        renderer: &mut Renderer,
        hidden: &HashSet<EntityId>,
        targets: &[Image; 2],
    ) -> Result<Capture, &'static str> {
        let key = self.world.key(self.id).ok_or("Target removed.")?;
        for (index, (texture, _)) in targets.iter().enumerate() {
            if index == 1 {
                self.world
                    .get_mut::<Material>(key)
                    .ok_or("Material removed.")?
                    .asset = self.reference.clone();
            }
            renderer.reset_taa_history();
            let scene = SceneView {
                hidden: Some(hidden),
                ..SceneView::new(texture, self.camera)
            };
            let stats = renderer
                .render_view(ctx, &self.world, scene)
                .map_err(|_| "Could not render the scene.")?;
            if stats.draws == 0
                || renderer
                    .resident_view_model(&self.world, self.id, Some(self.camera.1))
                    .is_none()
            {
                return Err("Mesh unavailable. Frame the target and capture again.");
            }
        }
        if renderer.meshes().cached_material(&self.reference) != Some(&self.expected) {
            return Err("Material unavailable. Refresh the list.");
        }
        Ok(Capture {
            textures: [targets[0].1, targets[1].1],
            revision: self.world.revision(),
            environment: self.world.environment().clone(),
        })
    }
}

impl EditorApp<'_> {
    pub(super) fn capture_material_scene(&mut self, painter: &mut egui_wgpu::Renderer) {
        let Some(picker) = self.windows.picker.as_deref() else {
            return;
        };
        if !picker.compare_scene || picker.lit.as_ref().is_none_or(|lit| lit.scene.is_some()) {
            return;
        }
        let Some(id) = picker.target.entity() else {
            return;
        };
        let plan = Plan::read(self, picker, id);
        let (Some(outputs), Some(view)) = (&mut self.material_targets, &self.viewport) else {
            return;
        };
        let Some(session) = outputs.session.as_mut() else {
            return;
        };
        let result = plan.and_then(|plan| {
            let gpu = &view.context;
            let targets = outputs.scene.get_or_insert_with(|| {
                std::array::from_fn(|_| Self::viewport_texture(gpu, painter, SIZE))
            });
            plan.render(gpu, &mut session.renderer, self.tree.hidden(), targets)
        });
        if let Some(lit) = self
            .windows
            .picker
            .as_mut()
            .and_then(|picker| picker.lit.as_mut())
        {
            lit.scene = Some(result);
        }
    }
}

impl Picker {
    pub(super) fn material_mode(&mut self, ui: &mut Ui, state: &EditorState) -> bool {
        let Some(id) = self.target.entity() else {
            return false;
        };
        ui.horizontal_wrapped(|ui| {
            let studio = ui.selectable_value(&mut self.compare_scene, false, "Studio");
            studio.on_hover_text("Shared sphere and target mesh in default lighting");
            let scene = ui.selectable_value(&mut self.compare_scene, true, "Scene A/B");
            let refresh =
                (self.compare_scene && ui.button("Capture Again").clicked()) || scene.changed();
            if refresh {
                if let Some(lit) = &mut self.lit {
                    lit.scene = None;
                }
                ui.ctx().request_repaint();
            }
            if self.compare_scene {
                ui.colored_label(MUTED, "Lit snapshot");
            }
        });
        if !self.compare_scene {
            return false;
        }
        let capture = match self.lit.as_ref().and_then(|lit| lit.scene.as_ref()) {
            None => {
                ui.ctx().request_repaint();
                None
            }
            Some(Err(e)) => {
                ui.colored_label(GOLD, *e);
                return true;
            }
            Some(Ok(c)) => {
                if state.is_playing()
                    || c.revision != state.world().revision()
                    || &c.environment != state.world().environment()
                {
                    ui.colored_label(GOLD, "Scene changed. Capture again.");
                    return true;
                }
                Some(c)
            }
        };
        ui.columns(2, |cols| {
            for (index, title) in ["Current", "Preview"].iter().enumerate() {
                let ui = &mut cols[index];
                ui.strong(format!("{title} #{id}"));
                let width = super::image_width(ui, SIZE[0] as f32, 5);
                let size = egui::vec2(width, width * SIZE[1] as f32 / SIZE[0] as f32);
                if let Some(c) = capture {
                    ui.image((c.textures[index], size)).on_hover_text(
                        "Scene camera and lighting at capture. No selection tint or game UI.",
                    );
                } else {
                    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
                    ui.painter().rect_filled(rect, 2., FIELD);
                }
            }
        });
        if let (Some(m), Some(Ok(Preview::Material(candidate)))) =
            (state.material(id), &self.preview)
        {
            ui.horizontal_wrapped(|ui| {
                for (name, flag, local, shared) in [
                    (
                        "Metallic",
                        m.metallic_override,
                        m.metallic,
                        candidate.metallic,
                    ),
                    (
                        "Roughness",
                        m.roughness_override,
                        m.roughness,
                        candidate.roughness,
                    ),
                ] {
                    if flag {
                        ui.colored_label(GOLD, format!("{name} {local:.2}   Entity override"));
                    } else {
                        ui.colored_label(MUTED, format!("{name} {shared:.2}   Shared"));
                    }
                }
            });
        }
        true
    }
}
