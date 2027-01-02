//! 文档持有实际场景，工作区持有面板实例，原生窗口只负责显示所在的正文。
#[cfg(test)]
mod first_frame;

use super::camera::{self, InspectorTools, Overlay};
use super::game_display::{Display, Tools};
use super::*;
use crate::{hud_ops, native::Viewport, properties::inspector::Inspector};
use std::collections::HashMap;
use xgc_asset::localization::GameText;
use xgc_base::EntityId;
use xgc_reflect::Component;
use xgc_render::{Renderer, ViewTargets};
use xgc_ui::{draw::DrawList, layout::Length, Button, Label, Outline, VirtualList};
use xgc_world::{MeshRenderer, Transform};

#[derive(Default)]
pub(super) struct Panel {
    generation: u64,
    outline: Option<Outline<EntityId>>,
    files: Option<VirtualList<usize, Button>>,
    inspector: Option<Box<Details>>,
    message: Option<Id>,
    pub game: Option<Tools>,
    pub overlay: Option<Overlay>,
}

struct Details {
    entity: Option<EntityId>,
    version: u64,
    title: Id,
    form: Option<Inspector>,
    camera: Option<InspectorTools>,
    component: Option<u32>,
    pose: Option<Transform>,
}

pub(super) struct Document<'a> {
    pub state: EditorState,
    pub gpu: GpuContext,
    pub playback: Playback<'a>,
    hierarchy: (Option<u64>, u64),
    generation: u64,
    names: HashMap<EntityId, String>,
    nodes: Vec<(EntityId, u32)>,
    assets: Vec<String>,
    scan_error: Option<String>,
    version: u64,
    render_source: crate::WorldSource,
    renderer: Renderer,
    targets: ViewTargets,
    text: GameText,
    pub scene: camera::Scene,
    pub preview: camera::Preview,
    pub game: Display,
}

fn region(tree: &Tree, id: Id) -> Option<[u32; 2]> {
    let size = tree.geometry(id)?.visible.size();
    (!size.contains(&0)).then_some(size)
}
fn height(t: &mut Tree, view: Id, h: f64) -> Result<(), String> {
    let mut spec = t.layout_spec(view)?;
    spec.height = Length::Fixed(h);
    t.set_layout(view, spec)?;
    Ok(())
}

impl<'launch> Document<'launch> {
    pub fn new(
        mut state: EditorState,
        gpu: GpuContext,
        trust: NativePluginTrust<'launch>,
    ) -> Result<Self, String> {
        let selected = state.world().entity_ids(Some(MeshRenderer::ID)).next();
        state.select(selected);
        let names = state
            .entities()
            .into_iter()
            .map(|e| (e.id, e.name))
            .collect();
        let nodes = state
            .scene_view()
            .ok_or("Stop Play to inspect the scene.")?
            .outline()
            .rows
            .iter()
            .map(|&(key, depth, _)| (key, depth as u32))
            .collect();
        let scan = state.browser_assets();
        let assets = scan.files.into_iter().map(|a| a.path).collect();
        let text = hud_ops::load_text(&state, xgc_host::Language::English)?;
        let renderer = native::viewport_renderer(&state, &gpu);
        Ok(Self {
            playback: Playback::new(trust),
            hierarchy: (None, state.world().hierarchy_epoch()),
            render_source: crate::WorldSource::capture(&state),
            generation: 0,
            state,
            gpu,
            names,
            nodes,
            assets,
            scan_error: scan.failed,
            version: 0,
            renderer,
            targets: Default::default(),
            text,
            scene: Default::default(),
            preview: Default::default(),
            game: Display::default(),
        })
    }

    pub fn changed(&mut self) {
        self.version += 1;
    }

    pub fn game_size(&self) -> [u32; 2] {
        self.game.resolution()
    }

    pub fn control(&mut self, control: Control) -> Result<(), String> {
        let size = self.game_size();
        self.playback.command(&mut self.state, control, size)?;
        if control == Control::PlayStop {
            self.changed();
        }
        if matches!(control, Control::Step | Control::PlayStop) {
            self.frame_changed();
        }
        Ok(())
    }

    pub fn update(
        &mut self,
        now: Instant,
        feedback: &mut Option<Result<String, String>>,
    ) -> (Option<Instant>, bool) {
        let size = self.game_size();
        let before = self.state.play_log.step;
        let previous = feedback.take();
        let deadline = self.playback.update(&mut self.state, size, now, feedback);
        let message = feedback.is_some();
        if !message {
            *feedback = previous;
        }
        let stepped = before != self.state.play_log.step;
        if stepped {
            self.frame_changed();
        }
        (deadline, stepped || message)
    }

    fn frame_changed(&mut self) {
        self.renderer
            .set_particles(self.state.particle_quads().to_vec());
        let identity = (
            self.state.play_scene_generation(),
            self.state.world().hierarchy_epoch(),
        );
        if self.hierarchy == identity {
            return;
        }
        self.hierarchy = identity;
        let mut outline = crate::hierarchy::outline::Outline::default();
        outline.rebuild(self.state.world());
        self.nodes = outline
            .rows
            .into_iter()
            .map(|(key, depth, _)| (key, depth as u32))
            .collect();
        self.names = self
            .state
            .entities()
            .into_iter()
            .map(|e| (e.id, e.name))
            .collect();
        self.generation += 1;
        self.changed();
    }

    fn details(&mut self, t: &mut Tree, body: Id, p: &mut Panel) -> Result<(), String> {
        let entity = self.state.inspected();
        let world = self.state.world();
        let pose = entity
            .and_then(|id| world.key(id))
            .and_then(|key| world.get::<Transform>(key))
            .copied();
        let camera =
            entity.filter(|&id| !self.state.is_playing() && camera::camera(world, id).is_some());
        if p.inspector.as_ref().is_some_and(|d| {
            d.camera.is_some() != camera.is_some()
                || d.entity != entity
                || d.version != self.version
                || d.pose.is_some() != pose.is_some()
        }) {
            let old = p.inspector.take().unwrap();
            if let Some(form) = old.form {
                form.remove(t)?;
            }
            if let Some(camera) = old.camera {
                t.destroy(camera.root)?;
            }
            t.destroy(old.title)?;
        }
        if p.inspector.is_none() {
            let title = entity
                .and_then(|id| self.names.get(&id))
                .map_or("Select an entity to inspect it.", String::as_str);
            let title = t.mount(body, Label::new(title))?;
            let camera = camera
                .map(|id| InspectorTools::mount(t, body, &self.state, id, pose.is_some()))
                .transpose()?;
            if let Some(tools) = &camera {
                // 窄栏里的向量会换行，滚动表单不能挤掉用于切回镜头的控件。
                let line = t.view_metrics().unwrap().2.control_height;
                let rows = t.children(tools.root)?.len() as f64;
                height(t, title, line)?;
                height(t, tools.root, rows * (line + 4.) + 4.)?;
            }
            p.inspector = Some(Box::new(Details {
                entity,
                version: self.version,
                title,
                form: None,
                component: None,
                camera,
                pose,
            }));
        }
        if let Some(details) = &mut p.inspector {
            let component = if let Some(c) = &details.camera {
                c.sync(t, &self.state, entity.unwrap())?;
                Some(c.component(t))
            } else {
                pose.map(|_| Transform::ID.0)
            };
            if details.component != component {
                if let Some(old) = details.form.take() {
                    old.remove(t)?;
                }
                details.form = component
                    .map(|value| Inspector::component(t, body, &self.state, value))
                    .transpose()?;
                details.component = component;
            }
            if self.state.is_playing() && pose != details.pose {
                if let Some(form) = &mut details.form {
                    form.refresh_play_transform(t, &self.state)?;
                }
                details.pose = pose;
            }
        }
        Ok(())
    }

    /// 输入由原生树分派一次。这里只取控件已排队的动作，其他窗口下次绘制时同步新版本。
    pub fn input(
        &mut self,
        t: &mut Tree,
        dock: &Dock,
        w: &mut Workspace<Panel>,
        fonts: &Fonts,
    ) -> Result<bool, String> {
        let mut changed = false;
        for id in w.registered().collect::<Vec<_>>() {
            let Some(body) = dock.body(id) else { continue };
            if region(t, body).is_none() {
                continue;
            }
            let p = w.state_mut(id);
            if p.generation != self.generation && id.kind() == Kind::Hierarchy {
                continue;
            }
            if let Some(o) = &p.overlay {
                changed |= o.input(t, &mut self.state, &mut self.preview);
            }
            if let Some(tools) = &p.game {
                if self.game.read(t, tools) {
                    self.playback.input.release();
                    t.set_game_focus(false);
                    changed = true;
                }
            }
            if let Some(outline) = &mut p.outline {
                let last = outline.list().selected();
                outline.sync(t, &mut |s, h| fonts.measure(s, h), |k| {
                    self.names[&k].clone()
                })?;
                if last != outline.list().selected() {
                    self.state.select(outline.list().selected());
                    changed = true;
                }
            }
            if let Some(d) = &mut p.inspector {
                if d.entity == self.state.inspected() && d.version == self.version {
                    if let Some(c) = &d.camera {
                        changed |= c.input(&mut self.state, d.entity.unwrap(), &mut self.preview);
                        if d.component != Some(c.component(t)) {
                            changed = true;
                            continue;
                        }
                    }
                    if let Some(form) = &mut d.form {
                        let previewing =
                            !std::ptr::eq(form.view_world(&self.state), self.state.world());
                        if form.sync(t, Some(&mut self.state))? {
                            self.changed();
                            d.version = self.version;
                            changed = true;
                        }
                        changed |= previewing
                            || !std::ptr::eq(form.view_world(&self.state), self.state.world());
                    }
                }
            }
        }
        Ok(changed)
    }

    fn sync(
        &mut self,
        t: &mut Tree,
        kind: Kind,
        body: Id,
        p: &mut Panel,
        h: f64,
        fonts: &Fonts,
    ) -> Result<(), String> {
        let mut measure = |s: &str, px| fonts.measure(s, px);
        let (size, scale, theme) = t.view_metrics().ok_or("Arrange the workspace first.")?;
        if kind == Kind::Hierarchy && p.generation != self.generation {
            if let Some(old) = p.outline.take() {
                t.destroy(old.list().view())?;
            }
            if let Some(label) = p.message.take() {
                t.destroy(label)?;
            }
            p.generation = self.generation;
        }
        let message = match kind {
            Kind::Scene | Kind::Game => return Ok(()),
            Kind::Hierarchy if !self.nodes.is_empty() => {
                if p.outline.is_none() {
                    p.outline = Some(Outline::mount(t, body, h, self.nodes.clone())?);
                }
                let list = p.outline.as_mut().unwrap();
                height(t, list.list().view(), h)?;
                if self
                    .state
                    .selected()
                    .is_none_or(|e| list.list().keys().contains(&e))
                {
                    list.select(t, self.state.selected())?;
                }
                list.sync(t, &mut measure, |k| self.names[&k].clone())?;
                return Ok(());
            }
            Kind::Hierarchy => "No entities in this scene.".into(),
            Kind::Inspector => {
                self.details(t, body, p)?;
                t.layout(size, scale, theme, &mut measure)?;
                if let Some(form) = &mut p.inspector.as_mut().unwrap().form {
                    form.layout(t)?;
                }
                return Ok(());
            }
            Kind::Assets if !self.assets.is_empty() => {
                if p.files.is_none() {
                    let mut list = VirtualList::mount(t, body, h)?;
                    list.set_keys((0..self.assets.len()).collect())?;
                    p.files = Some(list);
                }
                let list = p.files.as_mut().unwrap();
                height(t, list.view(), h)?;
                list.sync(t, &mut measure, |i| Button::new(&self.assets[i]))?;
                return Ok(());
            }
            Kind::Assets => self.scan_error.clone().unwrap_or_else(|| {
                if self.state.project_root().is_some() {
                    "No assets in this project."
                } else {
                    "Open a project to browse its assets."
                }
                .into()
            }),
            Kind::Log => {
                let log = &self.state.play_log;
                if let Some((step, issue)) = log.entries.back() {
                    format!("Step {step}    {}", issue.message)
                } else if let Some((step, event)) = &log.recent {
                    format!("{event}    Step {step}")
                } else if self.state.is_playing() {
                    "No events yet".into()
                } else {
                    "No Play messages.".into()
                }
            }
            _ => format!("{} is unavailable in this build.", kind.title()),
        };
        if let Some(id) = p.message {
            if t.get::<Label>(id).unwrap().text != message {
                t.write(
                    id,
                    &xgc_reflect::FieldPath::parse("label.text").unwrap(),
                    xgc_reflect::Value::String(message),
                )?;
            }
        } else {
            p.message = Some(t.mount(body, Label::new(message))?);
        }
        Ok(())
    }

    pub fn prepare(
        &mut self,
        t: &mut Tree,
        dock: &Dock,
        w: &mut Workspace<Panel>,
        fonts: &Fonts,
        bar: Option<&mut Bar>,
        painter: &Painter,
    ) -> Result<(), String> {
        if let Some(bar) = bar {
            bar.sync(
                t,
                &self.state,
                self.playback.muted,
                self.playback.input.owner.is_some(),
            )?;
        }
        let (size, scale, theme) = t.view_metrics().ok_or("Arrange the workspace first.")?;
        let mut measure = |s: &str, h| fonts.measure(s, h);
        t.layout(size, scale, theme, &mut measure)?;
        let mut scene = None;
        let mut game = None;
        for id in w.registered().collect::<Vec<_>>() {
            let Some(body) = dock.body(id) else { continue };
            let Some(area) = region(t, body) else {
                continue;
            };
            match id.kind() {
                Kind::Scene => {
                    scene = Some(area);
                    let target = self.preview.sync(&self.state);
                    let title = target
                        .and_then(|id| self.names.get(&id))
                        .map_or("Camera", String::as_str);
                    Overlay::arrange(
                        &mut w.state_mut(id).overlay,
                        t,
                        body,
                        area,
                        target,
                        title,
                        &self.preview,
                    )?;
                    t.layout(size, scale, theme, &mut measure)?;
                }
                Kind::Game => {
                    let panel = w.state_mut(id);
                    if panel.game.is_none() {
                        panel.game = Some(Tools::mount(t, body, &self.game)?);
                    }
                    let tools = panel.game.as_ref().unwrap();
                    tools.arrange(t, area[0] as f64 / scale, theme)?;
                    t.layout(size, scale, theme, &mut measure)?;
                    if self.game.prepare(t, tools, self.state.world())? {
                        game = Some(self.game.resolution());
                    }
                    t.layout(size, scale, theme, &mut measure)?;
                }
                kind => {
                    self.sync(
                        t,
                        kind,
                        body,
                        w.state_mut(id),
                        f64::from(area[1]) / scale,
                        fonts,
                    )?;
                    t.layout(size, scale, theme, &mut measure)?;
                }
            }
        }
        if scene.is_none() && game.is_none() {
            return Ok(());
        }
        // 先到的窗口为新世界清除两份历史。另一视口即使暂时不可见，也不能沿用旧世界。
        if !self.render_source.current(&self.state) {
            self.renderer.reset_taa_history();
            self.targets.reset_taa_history();
            self.render_source = crate::WorldSource::capture(&self.state);
        }
        let resize = |view: &mut Option<Viewport>, size| -> Result<(), String> {
            if let Some(v) = view {
                v.resize(&self.gpu, painter, size)?;
            } else {
                *view = Some(Viewport::new(&self.gpu, painter, size)?);
            }
            Ok(())
        };
        if let Some(size) = scene {
            resize(&mut self.scene.texture, size)?;
            self.scene.edges.clear();
        }
        if let Some(size) = game {
            resize(&mut self.game.texture, size)?;
        }
        let forms = w
            .registered()
            .filter_map(|id| w.state(id).inspector.as_ref()?.form.as_ref());
        let mut observer = None;
        let render = |state: &EditorState,
                      renderer: &mut Renderer,
                      camera: Option<xgc_render::SceneView<'_>>| {
            let world = forms
                .map(|form| form.view_world(state))
                .find(|world| !std::ptr::eq(*world, state.world()))
                .unwrap_or(state.world());
            if game.is_some() {
                let text = state
                    .play
                    .as_ref()
                    .map_or(&self.text, |p| p.runner.game_text());
                renderer
                    .render_preview(
                        &self.gpu,
                        self.game.texture.as_ref().unwrap().texture(),
                        world,
                        text,
                        &mut self.targets,
                        camera,
                    )
                    .map(|_| ())
            } else {
                renderer
                    .render_view(&self.gpu, world, camera.unwrap())
                    .map(|_| ())
            }
        };
        let result = if self.state.is_playing() {
            // 试玩只读观察机位。创作世界的显隐、待处理聚焦和层级不能投射到运行时实体。
            let camera = if let Some(size) = scene {
                let orbit = self
                    .state
                    .play_observer()
                    .ok_or("The Scene camera is unavailable.")?;
                let mut camera = xgc_render::SceneView::new(
                    self.scene.texture.as_ref().unwrap().texture(),
                    orbit.view(size),
                );
                camera.shading = orbit.shading;
                camera.selected = self.state.selected();
                Some(camera)
            } else {
                None
            };
            render(&self.state, &mut self.renderer, camera)
        } else {
            self.state
                .with_scene_view(|state, view| {
                    let camera = scene
                        .map(|_| {
                            view.scene_frame(
                                state,
                                &mut self.renderer,
                                self.scene.texture.as_ref().unwrap().target(),
                            )
                        })
                        .transpose()?;
                    observer = camera.as_ref().map(|v| v.camera.0);
                    render(state, &mut self.renderer, camera)
                })
                .ok_or("Cannot open the scene view.")?
        };
        result.map_err(|e| e.to_string())?;
        if let Some(view) = observer {
            let s = w.primary(Kind::Scene);
            if let Some(overlay) = &w.state(s).overlay {
                let world = w
                    .registered()
                    .filter_map(|id| w.state(id).inspector.as_ref()?.form.as_ref())
                    .map(|form| form.view_world(&self.state))
                    .find(|world| !std::ptr::eq(*world, self.state.world()))
                    .unwrap_or(self.state.world());
                self.preview.prepare(
                    &self.state,
                    world,
                    &self.gpu,
                    painter,
                    &mut self.scene,
                    view,
                );
                overlay.finish(t, &self.preview)?;
                t.layout(size, scale, theme, &mut measure)?;
            }
        }
        Ok(())
    }

    pub fn draw<'a>(
        &'a self,
        controls: &'a mut ControlPainter<'_>,
        tree: &mut Tree,
        dock: &Dock,
        w: &Workspace<Panel>,
        bar: Option<&Bar>,
        painter: &Painter,
    ) -> Result<DrawList<'a>, String> {
        let bodies: Vec<_> = w
            .registered()
            .filter_map(|id| Some((id, dock.body(id)?)))
            .filter(|(_, b)| region(tree, *b).is_some())
            .collect();
        let mut list =
            controls.draw(tree, painter, self.gpu.device(), self.gpu.queue(), |item| {
                if let Some(style) = bar.and_then(|b| b.look(item)) {
                    return style;
                }
                let style = dock.look(item);
                if style.face != Face::Normal || style.icon.is_some() {
                    return style;
                }
                for &(id, body) in &bodies {
                    let p = w.state(id);
                    if item == body && id.kind() == Kind::Scene {
                        return Look {
                            viewport: Some(&self.scene),
                            ..Default::default()
                        };
                    }
                    if let Some(style) =
                        p.overlay.as_ref().and_then(|v| v.look(item, &self.preview))
                    {
                        return style;
                    }
                    if let Some(tools) = &p.game {
                        if item == tools.canvas {
                            return Look {
                                viewport: Some(&self.game),
                                ..Default::default()
                            };
                        }
                        if let Some(look) = tools.look(item, &self.game) {
                            return look;
                        }
                    }
                    if let Some(look) = p.look(item, &self.preview, &self.state) {
                        return look;
                    }
                }
                Look::default()
            })?;
        dock.paint_hint(tree, &mut list);
        Ok(list)
    }
}

impl Panel {
    fn look(
        &self,
        item: Id,
        preview: &camera::Preview,
        state: &EditorState,
    ) -> Option<Look<'static>> {
        if Some(item) == self.message {
            return Some(Look {
                face: Face::Muted,
                ..Default::default()
            });
        }
        if let Some(outline) = &self.outline {
            if let Some(&(key, _)) = outline.list().rows().iter().find(|p| p.1 == item) {
                return Some(Look {
                    icon: Some(Icon::Cube),
                    selected: outline.list().selected() == Some(key),
                    ..Default::default()
                });
            }
        }
        if let Some(list) = &self.files {
            if let Some(&(key, _)) = list.rows().iter().find(|p| p.1 == item) {
                return Some(Look {
                    face: Face::Column,
                    icon: Some(Icon::File),
                    selected: list.selected() == Some(key),
                    ..Default::default()
                });
            }
        }
        if let Some(d) = &self.inspector {
            if let Some(style) = d
                .camera
                .as_ref()
                .and_then(|c| c.look(item, d.entity == preview.target(state)))
            {
                return Some(style);
            }
            if d.title == item {
                return Some(Look {
                    face: Face::Heading,
                    ..Default::default()
                });
            }
            if let Some(form) = &d.form {
                let look = form.look(item);
                if look.face != Face::Normal || look.icon.is_some() {
                    return Some(look);
                }
            }
        }
        None
    }
}
