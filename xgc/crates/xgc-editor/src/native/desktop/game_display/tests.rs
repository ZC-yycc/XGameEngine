use super::*;
use xgc_world::{UiElement, UiLayout, World};

struct Harness {
    tree: Tree,
    tools: Tools,
    display: Display,
    world: World,
}
impl Harness {
    fn new() -> Self {
        let mut tree = Tree::new();
        let root = tree.root();
        let display = Display::default();
        let tools = Tools::mount(&mut tree, root, &display).unwrap();
        Self {
            tree,
            tools,
            display,
            world: World::new(),
        }
    }

    fn layout(&mut self, size: [u32; 2], density: f64) {
        let t = &mut self.tree;
        let mut measure = |s: &str, px: f64| [s.len() as f64 * px * 0.5, px];
        self.tools
            .arrange(t, size[0] as f64 / density, Theme::default())
            .unwrap();
        t.layout(size, density, Theme::default(), &mut measure)
            .unwrap();
        self.display.prepare(t, &self.tools, &self.world).unwrap();
        t.layout(size, density, Theme::default(), &mut measure)
            .unwrap();
    }

    fn click(&mut self, r: Pixels) {
        let p = std::array::from_fn(|i| (r.min[i] + r.max[i]) as f32 * 0.5);
        self.tree.press(MouseButton::Left, p);
        self.tree.release(MouseButton::Left, p, 1., None);
        self.tree.finish_input_batch(None);
    }
    fn choose(&mut self, id: Id, n: usize) {
        self.click(self.tree.geometry(id).unwrap().visible);
        let m = self.tree.menu_layout().unwrap();
        self.click(m.row(n).unwrap());
        assert_eq!(self.tree.get::<Choice>(id).unwrap().index as usize, n);
        self.display.read(&self.tree, &self.tools);
    }
}

#[test]
fn all_render_sizes_and_display_scales_keep_the_same_hud_coordinates() {
    let mut h = Harness::new();
    for (i, (size, _)) in SIZES.iter().enumerate() {
        h.layout([853, 507], 1.);
        h.choose(h.tools.size, i);
        for (j, (zoom, _)) in SCALES.iter().enumerate() {
            h.layout([853, 507], 1.);
            h.choose(h.tools.zoom, j);
            h.layout([853, 507], 1.);
            assert_eq!(h.display.resolution(), *size);
            let p = h.display.placement.as_ref().unwrap();
            let [w, h] = size.map(|n| n as f32);
            let [x, y, iw, ih] = p.image;
            if let Zoom::Pixels(n) = zoom {
                assert_eq!(iw, w * *n as f32);
                assert_eq!(ih, h * *n as f32);
                assert_eq!(x.fract(), 0.);
                assert_eq!(y.fract(), 0.);
            }
            for [u, v] in [[0.5, 0.5], [0.001, 0.001], [0.999, 0.999]] {
                if matches!(zoom, Zoom::Pixels(_)) && u != 0.5 {
                    continue;
                }
                let [a, b] = p.pixel([x + u * iw, y + v * ih]).unwrap();
                assert!((a - u * w).abs() < 0.002 && (b - v * h).abs() < 0.002);
            }
            assert!(p.pixel([1., 1.]).is_none());
            assert!(p.pixel([x + iw, y + ih]).is_none());
        }
    }
}

#[test]
fn pixel_pan_changes_only_visible_hits_and_cancels_when_hidden() {
    let mut h = Harness::new();
    h.layout([1171, 687], 1.5);
    h.choose(h.tools.zoom, 5);
    h.layout([1171, 687], 1.5);
    let c = h.tools.canvas;
    let p = [580., 350.];
    let get = |h: &Harness| h.display.placement.as_ref().unwrap().pixel(p).unwrap();
    let before = get(&h);
    let middle = |down| ViewInput::Button(MouseButton::Middle, down, Some(p));
    assert!(h.display.navigate(&h.tree, c, middle(true)));
    assert!(h
        .display
        .navigate(&h.tree, c, ViewInput::Move(Some([380., 450.]))));
    h.layout([1171, 687], 1.5);
    assert_eq!(get(&h), [before[0] + 100., before[1] - 50.]);
    assert!(h.display.view.panning());
    h.layout([1171, 37], 1.5);
    assert!(h.display.placement.is_none() && !h.display.view.panning());
    h.layout([1171, 687], 1.5);
    h.choose(h.tools.zoom, 0);
    h.layout([1171, 687], 1.5);
    assert!(!h.display.navigate(&h.tree, c, middle(true)));
}

#[test]
fn safe_area_reports_visible_clipped_controls_outside_the_inset_without_reframing() {
    let mut h = Harness::new();
    for visible in [true, false] {
        h.world.spawn((
            UiElement {
                offset_min: [-3., 3.],
                offset_max: [50., 32.],
                interactable: true,
                visible,
                ..Default::default()
            },
            UiLayout::default(),
        ));
    }
    let world = h.world.world_data();
    h.layout([799, 519], 1.);
    let before = h.display.placement.as_ref().unwrap().image;
    h.click(h.tree.geometry(h.tools.safe).unwrap().visible);
    assert!(h.tree.geometry(h.tools.canvas).is_some());
    assert!(h.display.read(&h.tree, &h.tools));
    h.layout([799, 519], 1.);
    assert_eq!(h.display.outside, [[0., 3., 50., 29.]]);
    assert_eq!(h.display.placement.as_ref().unwrap().image, before);
    assert!(h
        .tree
        .get::<Label>(h.tools.status)
        .unwrap()
        .text
        .contains("1 outside"));
    for w in [289, 460, 799, 1001] {
        h.layout([w, 519], 1.);
        let status = h.tree.geometry(h.tools.status).unwrap().visible;
        let image = h.tree.geometry(h.tools.canvas).unwrap().visible;
        assert!(status.size()[0] >= 200);
        assert!(status.max[1] <= image.min[1]);
    }
    assert_eq!(world, h.world.world_data());
}
