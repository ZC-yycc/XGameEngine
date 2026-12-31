//! 预览的实例仅存在于临时世界。场景、层级、游戏和工程 ID 分配器直到确认才接收一次事务。
use super::{egui, project, snap, theme::*, AssetEntry, EditorApp};
use crate::prefab_ops::PrefabSource;
use egui::{vec2, Color32, FontId, Painter, Rect, Response, Stroke};
use std::path::Path;
use xgc_render::{view_segment, Bounds, Mat4, Renderer};

type Point = [f32; 3];

pub(super) struct Placement {
    item: Prepared,
    drag: bool,
}

pub(super) struct Prepared {
    path: String,
    prefab: PrefabSource,
    geometry: Geometry,
}

#[derive(Default)]
struct Geometry {
    faces: Vec<[Point; 3]>,
    bounds: Option<Bounds>,
    dense: bool,
}

impl Geometry {
    fn read(
        renderer: &mut Renderer,
        prefab: &PrefabSource,
        state: &crate::EditorState,
    ) -> Result<Self, String> {
        let (scratch, ids) = prefab.preview(state)?;
        let mut geometry = Self::default();
        let mut bounds = Bounds::EMPTY;
        renderer
            .visit_selection_triangles(&scratch, &ids, None, |face| {
                for point in face {
                    bounds.union_point(point);
                }
                // 高密模型仅画真实外框，底面仍由完整几何确定。
                if geometry.faces.len() >= 2048 {
                    geometry.dense = true;
                    geometry.faces.clear();
                } else if !geometry.dense {
                    geometry.faces.push(face);
                }
            })
            .map_err(|_| "Cannot read prefab geometry. Check model references.")?;
        geometry.bounds = (!bounds.is_empty()).then_some(bounds);
        Ok(geometry)
    }

    fn paint(&self, p: &Painter, rect: Rect, view: Mat4, target: Point, origin: Point) -> Rect {
        let pixel =
            |pos| project(view, pos, rect.size().into()).map(|v| rect.min + egui::Vec2::from(v));
        let translated = |v: Point| pixel(std::array::from_fn(|i| v[i] + origin[i]));
        let edge = Stroke::new(1.25, Color32::from_rgb(15, 88, 164));
        let mut area = Rect::NOTHING;
        if let Some(bounds) = self.bounds {
            for corner in bounds.corners().into_iter().filter_map(translated) {
                area.extend_with(corner);
            }
        }
        if let Some(bounds) = self.bounds.filter(|_| self.dense) {
            let ends = bounds.corners().map(translated);
            for (i, point) in ends.iter().enumerate() {
                for bit in [1, 2, 4] {
                    if i & bit == 0 {
                        if let (Some(a), Some(b)) = (*point, ends[i | bit]) {
                            p.line_segment([a, b], edge);
                        }
                    }
                }
            }
        }
        // 用三角形索引填色，避开近乎侧视的细长面的描边尖角。
        let mut mesh = egui::Mesh::default();
        for face in &self.faces {
            if let [Some(a), Some(b), Some(c)] = face.map(translated) {
                let index = mesh.vertices.len() as u32;
                for v in [a, b, c] {
                    mesh.colored_vertex(v, Color32::from_rgba_unmultiplied(9, 121, 240, 44));
                }
                mesh.add_triangle(index, index + 1, index + 2);
            }
        }
        if !mesh.is_empty() {
            for face in mesh.vertices.chunks_exact(3) {
                let [a, b, c] = [0, 1, 2].map(|i| face[i].pos);
                for line in [[a, b], [b, c], [c, a]] {
                    p.line_segment(line, edge);
                }
            }
            p.add(egui::Shape::mesh(mesh));
        }
        if let Some(pos) = pixel(target) {
            area.extend_with(pos);
            p.circle_filled(pos, 6., FIELD);
            p.circle_stroke(pos, 5., Stroke::new(2., GOLD));
            for delta in [vec2(11., 0.), vec2(0., 11.)] {
                p.line_segment([pos - delta, pos + delta], Stroke::new(1.5, GOLD));
            }
        }
        area
    }
}

fn ground(matrix: Mat4, ndc: [f32; 2]) -> Option<Point> {
    let [a, b] = view_segment(matrix, ndc)?;
    let t = -a[1] / (b[1] - a[1]);
    (0.0..=1.)
        .contains(&t)
        .then(|| [a[0] + t * (b[0] - a[0]), 0., a[2] + t * (b[2] - a[2])])
}

fn message(p: &Painter, rect: Rect, avoid: Rect, title: &str, detail: &str) {
    let width = (rect.width() - 16.).min(390.);
    if width < 40. {
        return;
    }
    let size = vec2(width, 47.);
    let top = Rect::from_min_size(rect.min + vec2(8., 8.), size);
    let bottom = Rect::from_min_size(rect.max - vec2(8., 8.) - size, size);
    let overlap = |r: Rect| {
        let a = r.intersect(avoid);
        if a.is_positive() {
            a.area()
        } else {
            0.
        }
    };
    let banner = if overlap(top) > overlap(bottom) {
        bottom
    } else {
        top
    };
    p.rect_filled(banner, 4., BASE);
    p.rect_filled(
        Rect::from_min_size(banner.min, vec2(3., banner.height())),
        2.,
        BLUE,
    );
    let p = p.with_clip_rect(banner.shrink(2.));
    for (offset, label, color) in [(14., title, INK), (33., detail, GOLD)] {
        let mut job = egui::text::LayoutJob::simple_singleline(
            label.into(),
            FontId::proportional(13.),
            color,
        );
        job.wrap = egui::text::TextWrapping::truncate_at_width(width - 18.);
        let text = p.layout_job(job);
        p.galley(
            banner.min + vec2(10., offset - text.size().y * 0.5),
            text,
            color,
        );
    }
}

impl Prepared {
    pub(super) fn dimensions(&self) -> String {
        match self.geometry.bounds {
            Some(bounds) => {
                let [x, y, z] = std::array::from_fn(|axis| bounds.max[axis] - bounds.min[axis]);
                format!("Preview bounds    {x:.2} × {y:.2} × {z:.2} m")
            }
            None => "Preview at root pivot".into(),
        }
    }

    pub(super) fn paint_root(&self, p: &Painter, rect: Rect, view: Mat4, root: Point) {
        self.geometry.paint(p, rect, view, root, root);
    }
}

impl EditorApp<'_> {
    pub(super) fn prepare_placement(&mut self, path: String) -> Result<Prepared, &'static str> {
        let prefab = self
            .state
            .read_prefab(Path::new(&path))
            .map_err(|_| "Cannot read prefab. Check its source and dependencies.")?;
        let geometry = if let Some(viewport) = &mut self.viewport {
            Geometry::read(&mut viewport.renderer, &prefab, &self.state)
                .map_err(|_| "Cannot preview this prefab. Check its hierarchy and models.")?
        } else {
            // 无视口时仍在隔离世界核对成员，不能绕过根变换和层级检查。
            prefab
                .preview(&self.state)
                .map_err(|_| "Invalid prefab hierarchy or root transform.")?;
            Geometry::default()
        };
        Ok(Prepared {
            path,
            prefab,
            geometry,
        })
    }

    pub(super) fn place_prepared(
        &mut self,
        item: &Prepared,
        root: Point,
    ) -> Result<String, String> {
        let id = self
            .state
            .place_prefab(Path::new(&item.path), Some(root), Some(&item.prefab))?;
        self.reveal_object(id);
        Ok(format!("Placed prefab #{}    {}", id.raw(), item.path))
    }

    pub(super) fn begin_placement(&mut self, path: String, drag: bool) {
        self.placement = None;
        if self.state.is_playing()
            || self.windows.exporting()
            || self.prompt.is_some()
            || !self.name_ready()
        {
            return;
        }
        if self.hud.is_some() {
            self.status = Some("Close HUD editing before placing a prefab".into());
            return;
        }
        match self.prepare_placement(path) {
            Ok(item) => {
                // 开始拖放不改变停靠区尺寸，否则鼠标下方的场景落点会变。
                self.precise.floating = false;
                self.precise.clear_preview();
                self.cancel_removal();
                if !drag {
                    self.windows.restore();
                    self.game.active = false;
                }
                self.placement = Some(Placement { item, drag });
                self.status = None;
            }
            Err(reason) => self.status = Some(reason.into()),
        }
    }

    pub(super) fn placement_overlay(
        &mut self,
        p: &Painter,
        response: &Response,
        size: [u32; 2],
        blocked: bool,
    ) {
        let Some(item) = &self.placement else {
            return;
        };
        let ctx = &response.ctx;
        let drag = item.drag;
        let item = &item.item;
        // egui 的拖放处理先于工作区吞掉 Esc。载荷消失时同帧清掉场景状态，不等松手。
        if drag && !egui::DragAndDrop::has_payload_of_type::<AssetEntry>(ctx) {
            self.placement = None;
            return;
        }
        let rect = response.rect;
        let pointer = ctx.input(|i| super::clicks::release(i).or_else(|| i.pointer.interact_pos()));
        let above = if drag {
            response
                .dnd_hover_payload::<AssetEntry>()
                .is_some_and(|asset| asset.path == item.path)
        } else {
            response.hovered()
        };
        let commit = if drag {
            ctx.input(|i| i.pointer.primary_released())
                && response
                    .dnd_release_payload::<AssetEntry>()
                    .is_some_and(|asset| asset.path == item.path)
        } else {
            response.clicked()
        };
        let Some(cursor) =
            pointer.filter(|pos| !blocked && (above || commit) && rect.contains(*pos))
        else {
            if drag && !ctx.input(|i| i.pointer.primary_down()) {
                self.placement = None;
            } else {
                message(
                    p,
                    rect,
                    Rect::NOTHING,
                    "Place prefab in Scene    Esc to cancel",
                    &item.path,
                );
            }
            return;
        };
        let Some(ray) = crate::scene_view::picking::SceneRay::new(
            &self.orbit,
            size,
            rect.min.into(),
            rect.size().into(),
            cursor.into(),
        ) else {
            if drag && commit {
                self.placement = None;
            }
            return;
        };
        let result = ray.hit(
            &self.state,
            &mut self.viewport.as_mut().unwrap().renderer,
            &self.tree.flags,
        );
        let hit = match result {
            Ok(Some(hit)) => Some((hit.position, format!("#{}", hit.entity))),
            Ok(None) => ground(ray.view.0, ray.ndc).map(|pos| (pos, "Y = 0".into())),
            Err(_) => None,
        };
        let Some((mut target, surface)) = hit else {
            message(
                p,
                rect,
                Rect::NOTHING,
                "No surface here    Esc to cancel",
                "Point at a visible object or the ground plane",
            );
            ctx.set_cursor_icon(egui::CursorIcon::NotAllowed);
            if drag && commit {
                self.placement = None;
            }
            return;
        };
        let grid = if self.tools.snap {
            for axis in [0, 2] {
                target[axis] = snap(target[axis], self.tools.grid);
            }
            format!("XZ {:.2} m", self.tools.grid)
        } else {
            "Free".to_owned()
        };
        let mut root = target;
        if let Some(bounds) = item.geometry.bounds {
            root[1] -= bounds.min[1];
        }
        let avoid = item.geometry.paint(p, rect, ray.view.0, target, root);
        let action = if drag { "Release" } else { "Click" };
        let name = item.path.rsplit('/').next().unwrap_or(&item.path);
        let mode = if item.geometry.dense {
            "Bounds"
        } else if item.geometry.bounds.is_none() {
            "Pivot"
        } else {
            "Base"
        };
        message(
            p,
            rect,
            avoid,
            &format!("{action} to place    Esc to cancel    {name}"),
            &format!(
                "{mode} on {surface}    {grid}    Root  {:.2}, {:.2}, {:.2}",
                root[0], root[1], root[2]
            ),
        );
        ctx.set_cursor_icon(egui::CursorIcon::Crosshair);
        if commit {
            let placement = self.placement.take().unwrap();
            self.status = Some(
                self.place_prepared(&placement.item, root)
                    .unwrap_or_else(|err| err),
            );
            ctx.request_repaint();
        }
    }
}
