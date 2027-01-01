//! 以控件实际物理矩形发事件。测试不直接设置选择、变换和历史。
use super::screen::Screen;
use std::{fs, path::Path};
use xgc_base::EntityId;
use xgc_ui::{
    input::{DesktopClipboard, Key, MouseButton::Left, NamedKey, Stroke},
    NumberBox, WidgetId as Id, WidgetTree as Tree,
};
use xgc_world::{GlobalTransform, Transform, WorldData};

pub const PHASES: [&str; 13] = [
    "select", "drag1", "drag2", "cancel", "drag3", "drag4", "release", "undo", "branch", "discard",
    "redo", "save", "reopen",
];

fn middle(t: &Tree, id: Id) -> [f32; 2] {
    let v = t.geometry(id).unwrap().visible;
    assert!(!v.size().contains(&0));
    let p = std::array::from_fn(|i| ((v.min[i] + v.max[i]) / 2) as f32);
    assert_eq!(t.hit_test(p.map(|x| x as u32)).unwrap().widget, id);
    p
}
fn up(t: &mut Tree, p: [f32; 2]) {
    assert!(t.release(Left, p, 1., None));
    assert!(t.finish_input_batch(None));
}
fn click(t: &mut Tree, id: Id) {
    let p = middle(t, id);
    assert!(t.press(Left, p));
    up(t, p);
}
fn escape(t: &mut Tree) {
    assert!(t.key(
        Stroke {
            key: Key::Named(NamedKey::Escape),
            text: None,
            pressed: true,
            repeat: false,
            modifiers: Default::default()
        },
        &mut DesktopClipboard::default()
    ));
    t.finish_input_batch(None);
}
pub fn input(t: &mut Tree, s: &Screen, phase: &str) {
    match phase {
        "select" => click(t, s.platform()),
        "cancel" | "discard" => escape(t),
        "undo" => click(t, s.actions[0]),
        "redo" => click(t, s.actions[1]),
        "save" => click(t, s.actions[2]),
        "reopen" => click(t, s.actions[3]),
        _ => {
            let origin = middle(t, s.x());
            if matches!(phase, "drag1" | "drag3" | "branch") {
                assert!(t.press(Left, origin));
            }
            let dx = match phase {
                "drag1" => 45.,
                "drag2" => 110.,
                "drag3" => 60.,
                "drag4" => 150.,
                "release" => 150.,
                "branch" => -75.,
                _ => unreachable!(),
            };
            let point = [origin[0] + dx * s.scale as f32, origin[1]];
            if phase == "release" {
                up(t, point)
            } else {
                assert!(t.pointer_moved(point));
            }
        }
    }
}
pub struct Trace {
    original: WorldData,
    disk: Vec<u8>,
    committed: Option<WorldData>,
    saved: Option<Vec<u8>>,
    baseline: Vec<u8>,
    last: Vec<u8>,
    edited: Vec<u8>,
}
fn changes(a: &[u8], b: &[u8]) -> usize {
    assert_eq!(a.len(), b.len());
    a.chunks_exact(4)
        .zip(b.chunks_exact(4))
        .filter(|(x, y)| x != y)
        .count()
}
fn bytes(case: &Path) -> Vec<u8> {
    fs::read(case.join("XGame/scenes/showcase.json")).unwrap()
}
impl Trace {
    pub fn new(s: &Screen, case: &Path) -> Self {
        Self {
            original: s.state.world().world_data(),
            disk: bytes(case),
            committed: None,
            saved: None,
            baseline: Vec::new(),
            last: Vec::new(),
            edited: Vec::new(),
        }
    }
    pub fn check(&mut self, s: &Screen, t: &Tree, case: &Path, phase: &str, scene: Vec<u8>) {
        let expected = match phase {
            "drag1" => -4.55,
            "drag2" => -3.9,
            "drag3" => -4.4,
            "drag4" => -3.5,
            "branch" => -5.75,
            "release" | "redo" | "save" | "reopen" => -3.5,
            _ => -5.,
        };
        let preview = matches!(phase, "drag1" | "drag2" | "drag3" | "drag4" | "branch");
        assert_eq!(s.state.selected(), Some(EntityId::from_raw(13)));
        assert_eq!(t.get::<NumberBox>(s.x()).unwrap().value, expected);
        assert_eq!(preview, !std::ptr::eq(s.view(), s.state.world()));
        let w = s.view();
        assert_eq!(
            w.environment(),
            s.state.world().environment(),
            "{phase} changed scene lighting"
        );
        // 中层缩放为 0.8，顶层的局部 Y 为 1。
        for (n, y) in [(13, 0.5), (14, 1.55), (15, 1.55 + 0.8)] {
            let key = w.key(EntityId::from_raw(n)).unwrap();
            let local = w.get::<Transform>(key).unwrap();
            let world = w.get::<GlobalTransform>(key).unwrap();
            assert_eq!(
                local.position[0],
                if n == 13 { expected as f32 } else { 0. }
            );
            assert_eq!(world.position[0], expected as f32);
            assert!(
                (world.position[1] - y).abs() < 0.00001 && world.position[2] == 0.,
                "{phase} #{n} expected y={y}, got {:?}",
                world.position
            );
        }
        let dirty = s.state.is_dirty();
        assert_eq!(dirty, matches!(phase, "release" | "redo"));
        assert_eq!(s.state.can_undo(), dirty || phase == "save");
        assert_eq!(
            s.state.can_redo(),
            matches!(phase, "undo" | "branch" | "discard")
        );
        let actual = s.state.world().world_data();
        if phase == "release" {
            assert_eq!(actual.revision, self.original.revision + 1);
            self.committed = Some(actual.clone());
            self.edited = scene.clone();
        }
        if matches!(phase, "release" | "redo" | "save" | "reopen") {
            assert!(
                Some(&actual) == self.committed.as_ref(),
                "{phase} changed the committed world"
            );
            assert_eq!(
                changes(&self.edited, &scene),
                0,
                "{phase} changed the edited scene"
            );
        } else {
            assert!(
                actual == self.original,
                "{phase} changed the original world"
            );
        }
        let disk = bytes(case);
        match phase {
            "save" => {
                assert!(disk != self.disk, "No scene write");
                self.saved = Some(disk);
            }
            "reopen" => assert!(Some(disk) == self.saved, "Reopening wrote to the scene"),
            _ => assert!(disk == self.disk, "{phase} wrote to the scene"),
        }
        if phase == "select" {
            self.baseline = scene.clone();
        }
        let diff = changes(&self.baseline, &scene);
        if preview || dirty || matches!(phase, "save" | "reopen") {
            assert!(diff > 50, "{phase} did not move visible geometry");
            if phase == "release" {
                assert_eq!(
                    changes(&self.last, &scene),
                    0,
                    "Preview and release differ at the same X"
                );
            } else if preview {
                assert!(changes(&self.last, &scene) > 50);
            }
        } else {
            assert_eq!(diff, 0, "{phase} did not restore original scene");
        }
        self.last = scene;
        println!("phase={phase} x={expected} globals=3 preview={preview} revision={} dirty={dirty} undo={} redo={} scene_diff={diff}",actual.revision,s.state.can_undo(),s.state.can_redo());
    }
}
