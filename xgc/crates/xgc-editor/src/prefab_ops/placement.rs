//! 预览固定场景与来源，只在确认时领取实例编号。精确输入和场景落点走同一提交路径。
use super::PrefabSource;
use crate::{authoring::SceneToken, snap, EditorState};
use std::path::Path;
use xgc_base::EntityId;
use xgc_render::{view_segment, Bounds, Mat4, Renderer};
type Point = [f32; 3];

pub(crate) struct Prepared {
    scene: SceneToken,
    pub(crate) path: String,
    prefab: PrefabSource,
    pub(crate) geometry: Geometry,
}

#[derive(Default)]
pub(crate) struct Geometry {
    pub(crate) faces: Vec<[Point; 3]>,
    pub(crate) bounds: Option<Bounds>,
    pub(crate) dense: bool,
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
}
pub(crate) fn ground(matrix: Mat4, ndc: [f32; 2]) -> Option<Point> {
    let [a, b] = view_segment(matrix, ndc)?;
    let t = -a[1] / (b[1] - a[1]);
    (0.0..=1.)
        .contains(&t)
        .then(|| [a[0] + t * (b[0] - a[0]), 0., a[2] + t * (b[2] - a[2])])
}

pub(crate) fn position(xyz: &[String; 3]) -> Option<Point> {
    let [x, y, z] = xyz
        .each_ref()
        .map(|s| s.trim().parse::<f32>().ok().filter(|v| v.is_finite()));
    Some([x?, y?, z?])
}

impl Prepared {
    pub(crate) fn new(
        state: &EditorState,
        path: String,
        renderer: Option<&mut Renderer>,
    ) -> Result<Self, &'static str> {
        let prefab = state
            .read_prefab(Path::new(&path))
            .map_err(|_| "Cannot read prefab. Check its source and dependencies.")?;
        let geometry = if let Some(renderer) = renderer {
            Geometry::read(renderer, &prefab, state)
                .map_err(|_| "Cannot preview this prefab. Check its hierarchy and models.")?
        } else {
            // 无视口时仍在隔离世界核对成员，不能绕过根变换和层级检查。
            prefab
                .preview(state)
                .map_err(|_| "Invalid prefab hierarchy or root transform.")?;
            Geometry::default()
        };
        Ok(Self {
            scene: state.scene_context.clone(),
            path,
            prefab,
            geometry,
        })
    }

    pub(crate) fn surface(&self, mut point: Point, grid: Option<f32>) -> (Point, Point) {
        if let Some(step) = grid {
            for axis in [0, 2] {
                point[axis] = snap(point[axis], step);
            }
        }
        let mut root = point;
        if let Some(bounds) = self.geometry.bounds {
            root[1] -= bounds.min[1];
        }
        (point, root)
    }

    pub(crate) fn place(&self, state: &mut EditorState, root: Point) -> Result<EntityId, String> {
        self.scene.check(state)?;
        if !root.iter().all(|v| v.is_finite()) {
            return Err("Enter a finite number for each coordinate.".into());
        }
        state.place_prefab(Path::new(&self.path), Some(root), Some(&self.prefab))
    }

    pub(crate) fn dimensions(&self) -> String {
        match self.geometry.bounds {
            Some(bounds) => {
                let [x, y, z] = std::array::from_fn(|axis| bounds.max[axis] - bounds.min[axis]);
                format!("Preview bounds    {x:.2} × {y:.2} × {z:.2} m")
            }
            None => "Preview at root pivot".into(),
        }
    }
}
