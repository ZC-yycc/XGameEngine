use super::{scene, Review, Screen};
use xgc_ui::{
    input::{DesktopClipboard, Key, ModifiersState, MouseButton::Left, NamedKey, Stroke},
    layout::Pixels,
    Button, Choice, NumberBox, Toggle, WidgetId as Id,
};

fn middle(p: Pixels) -> [f32; 2] {
    std::array::from_fn(|i| ((p.max[i] + p.min[i]) / 2) as f32)
}
impl Screen {
    fn at(&mut self, p: [f32; 2]) {
        assert!(self.t.press(Left, p));
        assert!(self.t.release(Left, p, 1., None));
        assert!(self.t.finish_input_batch(None));
    }
    fn click(&mut self, id: Id) {
        let r = self.t.geometry(id).unwrap().visible;
        let p = middle(r);
        assert!(!r.size().contains(&0), "{id:?} not visible");
        assert_eq!(self.t.hit_test(p.map(|x| x as u32)).unwrap().widget, id);
        self.at(p);
    }
    fn send(&mut self, key: Key, text: Option<String>) {
        assert!(self.t.key(
            Stroke {
                key,
                text,
                modifiers: ModifiersState::empty(),
                pressed: true,
                repeat: false
            },
            &mut DesktopClipboard::default()
        ));
    }
    fn key(&mut self, key: NamedKey) {
        self.send(Key::Named(key), None)
    }
    fn enter(&mut self, s: &str) {
        self.send(Key::Character(s.into()), Some(s.into()));
        self.key(NamedKey::Enter);
    }
    fn anchors(&self) -> [Pixels; 4] {
        [self.menu, self.search, self.choice, self.clear]
            .map(|id| self.t.geometry(id).unwrap().visible)
    }
}

pub(super) fn run(r: &mut Review<'_>, size: [u32; 2], scale: f64) -> Result<(), String> {
    let mut pending = Screen::build(size, scale, Default::default())?;
    r.frame(&mut pending, "loading")?;
    let anchors = pending.anchors();
    let mut s = Screen::build(size, scale, scene::load()?)?;
    let f = r.fonts;
    s.sync(f)?;
    assert_eq!(s.scene.len(), 24);
    assert_eq!(s.anchors(), anchors);
    assert!(!s.t.get::<Button>(s.clear).unwrap().enabled);
    assert!(s.t.focus(Some(s.clear)).is_err());
    s.click(s.table.list.row(16).unwrap());
    r.frame(&mut s, "selected")?;
    for view in [s.outline.list().view(), s.table.list.view()] {
        let g = s.t.geometry(view).unwrap();
        assert_eq!(
            g.bounds.size()[1] % s.t.view_metrics().unwrap().2.control_height,
            0.
        );
        assert!(g.bars[1].is_some());
    }
    assert_eq!(s.selected, Some(16));
    assert_eq!(s.outline.list().selected(), Some(16));
    assert_eq!(s.anchors(), anchors);
    let (flag, number) = s.details.as_ref().unwrap().material.unwrap();
    let roughness = s.t.get::<NumberBox>(number).unwrap().value;
    assert_eq!(roughness, 0.35);
    s.click(number);
    s.enter("7");
    r.frame(&mut s, "error")?;
    assert!(s.t.draft().unwrap().error().is_some());
    assert_eq!(s.t.get::<NumberBox>(number).unwrap().value, roughness);
    let area = s.t.ime_area().unwrap();
    let field = s.t.geometry(number).unwrap().visible;
    assert!(field.contains(area.min) && !area.size().contains(&0));
    let [_, y] = middle(field);
    let left = [(field.min[0] + 2) as f32, y];
    let right = [(field.max[0] - 2) as f32, y];
    assert!(s.t.press(Left, left));
    assert_eq!(s.t.draft().unwrap().cursor(), 0);
    assert!(s.t.pointer_moved(right));
    assert!(s.t.release(Left, right, 1., None));
    assert!(s.t.finish_input_batch(None));
    assert_eq!(s.t.draft().unwrap().selection(), 0..1);
    s.enter("0.6");
    assert_eq!(s.t.get::<NumberBox>(number).unwrap().value, 0.6);
    s.click(flag);
    s.sync(f)?;
    assert!(!s.t.get::<Toggle>(flag).unwrap().checked);
    assert_eq!(s.t.geometry(number).unwrap().visible.size()[1], 0);
    s.key(NamedKey::Space);
    s.sync(f)?;
    s.click(s.details.as_ref().unwrap().groups[0].header);
    s.sync(f)?;
    assert_eq!(
        s.t.geometry(s.details.as_ref().unwrap().groups[0].body)
            .unwrap()
            .visible
            .size()[1],
        0
    );
    s.key(NamedKey::ArrowRight);
    s.sync(f)?;
    s.click(s.menu);
    let point = middle(s.t.menu_layout().unwrap().row(0).unwrap());
    s.at(point);
    s.sync(f)?;
    assert!(!s.outline.list().keys().contains(&14));
    s.click(s.menu);
    s.key(NamedKey::End);
    s.key(NamedKey::Enter);
    s.sync(f)?;
    assert_eq!(s.outline.list().keys().len(), 24);
    s.click(s.choice);
    s.key(NamedKey::ArrowDown);
    r.frame(&mut s, "menu")?;
    s.key(NamedKey::Enter);
    s.sync(f)?;
    assert_eq!(s.t.get::<Choice>(s.choice).unwrap().index, 1);
    assert!(s
        .table
        .list
        .keys()
        .iter()
        .all(|k| !s.scene[k].mesh.is_empty()));
    s.click(s.search);
    s.enter("Pillar");
    s.sync(f)?;
    assert_eq!(s.table.list.keys(), [21, 22]);
    s.click(s.table.list.row(22).unwrap());
    s.sync(f)?;
    s.click(s.table.headers()[1]);
    s.sync(f)?;
    s.key(NamedKey::Enter);
    r.frame(&mut s, "sorted")?;
    assert_eq!(s.table.list.keys(), [22, 21]);
    assert_eq!(s.outline.list().selected(), Some(22));
    assert_eq!(s.selected, Some(22));
    s.click(s.search);
    s.enter("Pillar.unknown");
    r.frame(&mut s, "empty")?;
    assert!(s.table.list.rows().is_empty());
    assert_eq!(s.selected, Some(22));
    assert_eq!(s.anchors(), anchors);
    s.click(s.clear);
    s.sync(f)?;
    assert_eq!(s.table.list.keys().len(), 24);
    assert_eq!(s.table.list.selected(), Some(22));
    println!(
        "width={} stable=true sorted=[22,21] invalid_retained=true whole_rows=true drag_select=true before={roughness} after=0.6",
        size[0]
    );
    Ok(())
}
