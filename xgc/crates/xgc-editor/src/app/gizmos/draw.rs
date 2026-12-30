//! 所有图标和线条都用 Scene 投影。音源用混音器读取的局部位置，灯光用帧参数实际选用的表。
use super::{
    super::{project, wire, EditorApp, EntityId},
    *,
};
use egui::{Color32, Rect, Stroke};
use xgc_render::{transform_point, Mat4};
use xgc_world::{GlobalTransform, LightKind, Transform, World};

struct Marker {
    id: Option<EntityId>,
    rect: Rect,
    symbol: Icon,
    color: Color32,
    fade: f32,
    distance: f32,
}

struct View<'a, 's> {
    world: &'a World,
    app: &'a EditorApp<'s>,
    matrix: Mat4,
    eye: [f32; 3],
    rect: Rect,
}

impl View<'_, '_> {
    fn at(&self, position: [f32; 3]) -> Option<egui::Pos2> {
        let point = self.rect.min
            + project(
                self.matrix,
                position,
                [self.rect.width(), self.rect.height()],
            )?
            .to_vec2();
        self.rect.contains(point).then_some(point)
    }

    fn lights(&self, mut draw: impl FnMut(&xgc_world::SceneLight, [f32; 3])) {
        for light in xgc_render::view_lights(self.world.environment()) {
            match light.kind {
                LightKind::Directional => draw(light, [0.; 3]),
                LightKind::Point if light.range.is_finite() && light.range > 0. => {
                    draw(light, light.position)
                }
                _ => {}
            }
        }
    }

    fn markers(&self) -> Vec<Marker> {
        let config = &self.app.gizmos;
        if !config.icons {
            return Vec::new();
        }
        let world = self.world;
        let mut result = vec![];
        let mut offsets = std::collections::HashMap::<EntityId, usize>::new();
        let mut push = |position: [f32; 3], id: Option<EntityId>, symbol, color| {
            if id.is_some_and(|id| self.app.tree.hidden().contains(&id)) {
                return;
            }
            let Some(center) = self.at(position) else {
                return;
            };
            let distance = egui::Vec2::new(position[0] - self.eye[0], position[1] - self.eye[1])
                .length()
                .hypot(position[2] - self.eye[2]);
            let fade = if config.fade {
                (2. - 2. * distance / config.distance).clamp(0., 1.)
            } else {
                1.
            };
            if fade <= 0.01 {
                return;
            }
            let mut rect = Rect::from_center_size(center, egui::Vec2::splat(config.size + 6.));
            // 多组件对象的每种已启用图标均可单独查看，不让第一个图标盖住其余组件。
            if let Some(entity) = id {
                let index = offsets.entry(entity).or_default();
                let direction = if center.x > self.rect.center().x {
                    -1.
                } else {
                    1.
                };
                rect = rect.translate(egui::vec2(
                    direction * (*index as f32) * (config.size + 8.),
                    0.,
                ));
                *index += 1;
            }
            result.push(Marker {
                id,
                rect,
                symbol,
                color,
                fade,
                distance,
            });
        };
        if config.lights.icon {
            self.lights(|_, position| push(position, None, Icon::Light, GOLD));
        }
        let mut mark = |key, position, symbol, color| {
            if let Some(id) = world.entity(key) {
                push(position, Some(id), symbol, color);
            }
        };
        if config.camera.icon {
            world.for_each2::<Camera, GlobalTransform>(|key, _, t| {
                mark(key, t.position, Icon::Camera, BLUE)
            });
        }
        if config.listener.icon {
            world.for_each2::<AudioListener, Transform>(|key, listener, t| {
                if listener.active {
                    mark(key, t.position, Icon::Sound, GREEN);
                }
            });
        }
        if config.audio.icon {
            world.for_each2::<AudioSource, Transform>(|key, _, t| {
                mark(key, t.position, Icon::Sound, BLUE)
            });
        }
        if config.particles.icon {
            world.for_each2::<ParticleEmitter, GlobalTransform>(|key, _, t| {
                mark(key, t.position, Icon::Play, GOLD)
            });
        }
        if config.body.icon {
            world.for_each2::<PhysicsBody, GlobalTransform>(|key, body, t| {
                mark(
                    key,
                    t.position,
                    Icon::Cube,
                    if body.is_sensor { GOLD } else { GREEN },
                )
            });
        }
        if config.character.icon {
            world.for_each2::<CharacterController, Transform>(|key, _, t| {
                if !world.has::<PhysicsBody>(key) {
                    mark(key, t.position, Icon::Move, GREEN);
                }
            });
        }
        if config.slope.icon {
            world.for_each::<Slope>(|key, s| {
                if !world.has::<PhysicsBody>(key) {
                    mark(key, s.origin, Icon::Layers, GREEN);
                }
            });
        }
        if config.lod.icon {
            world.for_each2::<LodGroup, GlobalTransform>(|key, _, t| {
                mark(key, t.position, Icon::Layers, INK)
            });
        }
        if config.mesh.icon {
            world.for_each2::<MeshRenderer, GlobalTransform>(|key, _, t| {
                mark(key, t.position, Icon::Cube, INK)
            });
        }
        // 远处先绘制，命中时逆序查找，重合的图标只能选到最上层。
        result.sort_by(|a, b| b.distance.total_cmp(&a.distance).then(a.id.cmp(&b.id)));
        result
    }

    fn guides(&self, p: &egui::Painter) {
        let world = self.world;
        let gizmos = &self.app.gizmos;
        let visible = |key| {
            world
                .entity(key)
                .is_some_and(|id| !self.app.tree.hidden().contains(&id))
        };
        let draw = |a, b, color| {
            let to_clip = |[x, y, z]: [f32; 3]| transform_point(self.matrix, [x, y, z, 1.]);
            if let Some(pair) = wire::line(to_clip(a), to_clip(b), self.rect) {
                p.line_segment(pair, Stroke::new(1.1, color));
            }
        };
        let sphere = |center: [f32; 3], radius: f32, color| {
            for i in 0..3 {
                let point = |k: usize| {
                    let angle = k as f32 * std::f32::consts::TAU / 48.;
                    let mut q = center;
                    q[i] += radius * angle.cos();
                    q[(i + 1) % 3] += radius * angle.sin();
                    q
                };
                for k in 0..48 {
                    draw(point(k), point(k + 1), color);
                }
            }
        };
        if gizmos.lights.guide {
            self.lights(|light, pos| match light.kind {
                LightKind::Point => sphere(pos, light.range, GOLD),
                LightKind::Directional => {
                    let d = light.normalized_direction();
                    let origin = d.map(|x| -x * 1.5);
                    draw(origin, pos, GOLD);
                    for axis in 0..3 {
                        let mut a = origin;
                        let mut b = pos;
                        a[axis] += 0.18;
                        b[axis] += 0.18;
                        draw(a, b, GOLD);
                        draw(pos, std::array::from_fn(|i| b[i] - d[i] * 0.32), GOLD);
                    }
                }
            });
        }
        if gizmos.audio.guide {
            if let Some(listener) = world.audio_listener_position() {
                world.for_each2::<AudioSource, Transform>(|key, source, t| {
                    if source.spatial && visible(key) {
                        draw(t.position, listener, BLUE);
                        for r in [1., 3.] {
                            sphere(t.position, r, BLUE);
                        }
                    }
                });
            }
        }
        if gizmos.lod.guide {
            if let Some(v) = &self.app.viewport {
                world.for_each2::<LodGroup, GlobalTransform>(|key, _, t| {
                    if !visible(key) {
                        return;
                    }
                    let Some(center) = self.at(t.position) else {
                        return;
                    };
                    let Some(i) = v.renderer.view_lod(world, key, self.eye) else {
                        return;
                    };
                    let pos = center - egui::vec2(0., gizmos.size * 0.5 + 16.);
                    p.rect_filled(Rect::from_center_size(pos, egui::vec2(58., 20.)), 2., BASE);
                    p.text(
                        pos,
                        egui::Align2::CENTER_CENTER,
                        format!("LOD {i}"),
                        egui::FontId::monospace(13.),
                        INK,
                    );
                });
            }
        }
        if self.app.state.is_playing()
            || !(gizmos.body.guide || gizmos.character.guide || gizmos.slope.guide)
        {
            return;
        }
        // 选中的线框单独带描边。全场辅助线按实体排除，避免重叠，也避免对每个物体扫描整个选区。
        let outlined = if self.app.show_collision {
            self.app
                .collider_selection()
                .collect::<std::collections::HashSet<_>>()
        } else {
            Default::default()
        };
        let shape = |key| {
            if !visible(key) || world.entity(key).is_some_and(|id| outlined.contains(&id)) {
                return;
            }
            if let Ok(c) = xgc_sim::ColliderSnapshot::read(world, key) {
                let color = if c.sensor { GOLD } else { GREEN };
                for [a, b] in c.edges() {
                    draw(a, b, color);
                }
            }
        };
        if gizmos.body.guide {
            world.for_each::<PhysicsBody>(|key, _| shape(key));
        }
        if gizmos.character.guide {
            world.for_each::<CharacterController>(|key, _| {
                if !world.has::<PhysicsBody>(key) {
                    shape(key);
                }
            });
        }
        if gizmos.slope.guide {
            world.for_each::<Slope>(|key, _| {
                if !world.has::<PhysicsBody>(key) && !world.has::<CharacterController>(key) {
                    shape(key);
                }
            });
        }
    }
}

impl EditorApp<'_> {
    fn overlay_view(&self, rect: Rect, size: [u32; 2]) -> View<'_, '_> {
        let (matrix, eye) = self.orbit.view(size);
        View {
            app: self,
            world: self
                .gizmo
                .as_ref()
                .map_or_else(|| self.state.world(), |d| &d.world),
            matrix,
            eye,
            rect,
        }
    }

    pub(in crate::app) fn pick_marker(
        &mut self,
        response: &egui::Response,
        size: [u32; 2],
    ) -> bool {
        if !self.gizmos.icons || !response.clicked() || self.placement.is_some() {
            return false;
        }
        let Some(pos) = response.ctx.input(crate::app::clicks::primary_release) else {
            return false;
        };
        let Some(marker) = self
            .overlay_view(response.rect, size)
            .markers()
            .into_iter()
            .rev()
            .find(|m| m.rect.contains(pos))
        else {
            return false;
        };
        if let Some(id) = marker.id.filter(|&id| self.tree.pickable(id)) {
            self.reveal_object(id);
            if super::super::clicks::twice(response, Some(id)) {
                self.focus_selection();
            }
        }
        true
    }

    pub(in crate::app) fn paint_overlays(
        &mut self,
        p: &egui::Painter,
        response: &egui::Response,
        size: [u32; 2],
    ) {
        let rect = response.rect;
        self.selection_edges(p, rect, self.orbit.view(size));
        let view = self.overlay_view(rect, size);
        view.guides(p);
        let markers = view.markers();
        if let Some(pos) = response.hover_pos() {
            if let Some(marker) = markers.iter().rev().find(|m| m.rect.contains(pos)) {
                let hint = match marker.id {
                    Some(id) => {
                        let name = self
                            .state
                            .world()
                            .key(id)
                            .map(|key| self.state.entity_row(id, key).name)
                            .unwrap_or_default();
                        let lock = if self.tree.pickable(id) {
                            ""
                        } else {
                            "   Picking disabled"
                        };
                        format!("{name}   #{id}{lock}")
                    }
                    None => "Scene light   Environment".to_owned(),
                };
                response.clone().on_hover_text(hint);
            }
        }
        for m in markers {
            p.rect_filled(m.rect, 4., BASE.gamma_multiply(m.fade * 0.9));
            glyph(
                p,
                m.rect.shrink(3.),
                m.symbol,
                m.color.gamma_multiply(m.fade),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gizmos_markers_use_size_distance_and_enabled_types() {
        let mut world = World::new();
        let pose = Transform {
            position: [0., 0., 0.5],
            ..Default::default()
        };
        let key = world.spawn((pose, AudioSource::default()));
        let id = world.entity(key);
        let mut app = EditorApp::new(crate::EditorState::new(world), Default::default());
        let markers = |app: &EditorApp<'_>| {
            let view = View {
                world: app.state.world(),
                app,
                rect: Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(240.)),
                matrix: xgc_render::IDENTITY,
                eye: [0., 0., 2.],
            };
            view.markers()
        };
        let before = app.state.world().state_hash();
        assert!(markers(&app).is_empty());
        app.gizmos.icons = true;
        app.gizmos.lights.icon = false;
        app.gizmos.size = 29.;
        app.gizmos.fade = true;
        app.gizmos.distance = 2.;
        let visible = markers(&app);
        assert_eq!(visible.len(), 1);
        assert_eq!(visible[0].id, id);
        assert_eq!(visible[0].rect.width(), 35.);
        assert_eq!(visible[0].fade, 0.5);
        app.gizmos.distance = 1.;
        assert!(markers(&app).is_empty());
        app.gizmos.fade = false;
        app.gizmos.audio.icon = false;
        assert!(markers(&app).is_empty());
        assert_eq!(before, app.state.world().state_hash());
    }

    #[test]
    fn gizmos_guides_do_not_duplicate_selected_colliders() {
        let mut world = World::new();
        let ids = [-0.6, 0., 0.6].map(|x| {
            let pose = Transform {
                position: [x, 0., 0.5],
                scale: [0.2; 3],
                ..Default::default()
            };
            let key = world.spawn((
                pose,
                GlobalTransform::from_local(&pose),
                PhysicsBody::default(),
            ));
            world.entity(key).unwrap()
        });
        let mut app = EditorApp::new(crate::EditorState::new(world), Default::default());
        app.state.select_many(ids[..2].to_vec());
        app.gizmos.body.guide = true;
        let ctx = egui::Context::default();
        let counts = |app: &EditorApp<'_>| {
            let view = View {
                app,
                world: app.state.world(),
                matrix: xgc_render::IDENTITY,
                eye: [0., 0., 2.],
                rect: Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(400.)),
            };
            let output = ctx.run(Default::default(), |ctx| {
                let p = ctx.debug_painter();
                view.guides(&p);
                app.draw_collider(&p, view.rect, view.matrix);
            });
            [1.1, 1.25].map(|width| {
                output.shapes.iter().filter(|s| {
                    matches!(&s.shape, egui::Shape::LineSegment { stroke, .. } if stroke.width == width)
                }).count()
            })
        };
        assert_eq!(counts(&app), [36, 0]);
        app.show_collision = true;
        assert_eq!(counts(&app), [12, 24]);
        app.gizmos.body.guide = false;
        assert_eq!(counts(&app), [0, 24]);
    }

    #[test]
    fn gizmos_guides_use_active_lights_spatial_source_and_active_listener() {
        use xgc_world::{SceneEnvironment, SceneLight};
        let mut world = World::new();
        let light = SceneLight {
            kind: LightKind::Point,
            position: [0., 0., 0.5],
            range: 0.25,
            ..Default::default()
        };
        let off = SceneLight {
            intensity: 0.,
            ..light.clone()
        };
        world.set_environment(SceneEnvironment {
            lights: vec![light, off],
            ambient: [0.; 3],
        });
        world.spawn((
            Transform {
                position: [0., 0., 0.5],
                ..Default::default()
            },
            AudioSource::default(),
        ));
        world.spawn((
            Transform {
                position: [-0.5, 0., 0.5],
                ..Default::default()
            },
            AudioListener::default(),
        ));
        let mut app = EditorApp::new(crate::EditorState::new(world), Default::default());
        let before = app.state.world().state_hash();
        let ctx = egui::Context::default();
        let count = |app: &EditorApp<'_>| {
            let mut m = xgc_render::IDENTITY;
            m[0] = 0.2;
            m[5] = 0.2;
            m[10] = 0.1;
            m[14] = 0.45;
            let view = View {
                app,
                world: app.state.world(),
                matrix: m,
                eye: [0., 0., 5.],
                rect: Rect::from_min_size(egui::Pos2::ZERO, egui::Vec2::splat(400.)),
            };
            ctx.run(Default::default(), |ctx| view.guides(&ctx.debug_painter()))
                .shapes
                .iter()
                .filter(
                    |s| matches!(&s.shape,egui::Shape::LineSegment{stroke,..} if stroke.width==1.1),
                )
                .count()
        };
        assert_eq!(count(&app), 0);
        app.gizmos.lights.guide = true;
        assert_eq!(count(&app), 3 * 48);
        app.gizmos.audio.guide = true;
        assert_eq!(count(&app), 9 * 48 + 1);
        app.gizmos.lights.guide = false;
        assert_eq!(count(&app), 6 * 48 + 1);
        assert_eq!(before, app.state.world().state_hash());
    }
}
