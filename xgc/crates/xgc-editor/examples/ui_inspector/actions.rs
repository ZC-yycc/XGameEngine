use super::screen::Screen;
use xgc_editor::native::capture;
use xgc_reflect::Component;
use xgc_render::GpuContext;
use xgc_ui::{
    draw::Painter,
    input::{DesktopClipboard, Key, MouseButton::Left, NamedKey, Stroke},
    text::Fonts,
    visual::ControlPainter,
    Button, NumberBox, WidgetId as Id, WidgetTree as Tree,
};
use xgc_world::{Material, Transform};

fn click(t: &mut Tree, id: Id) {
    let r = t.geometry(id).unwrap().visible;
    assert!(!r.size().contains(&0), "{id:?} not visible");
    let p = std::array::from_fn(|i| ((r.max[i] + r.min[i]) / 2) as f32);
    assert_eq!(t.hit_test(p.map(|x| x as u32)).unwrap().widget, id);
    assert!(t.press(Left, p));
    assert!(t.release(Left, p, 1., None));
    assert!(t.finish_input_batch(None));
}
fn send(t: &mut Tree, key: Key, text: Option<String>) {
    assert!(t.key(
        Stroke {
            key,
            text,
            modifiers: Default::default(),
            pressed: true,
            repeat: false
        },
        &mut DesktopClipboard::default()
    ));
}
fn type_text(t: &mut Tree, text: &str) {
    send(t, Key::Character(text.into()), Some(text.into()))
}
fn rest(t: &mut Tree) {
    t.focus(None).unwrap();
    t.pointer_moved([5., 5.]);
}

pub fn run(f: &Fonts) -> Result<(), String> {
    let gpu = GpuContext::headless().map_err(|e| e.to_string())?;
    println!(
        "adapter={} backend={:?}",
        gpu.adapter_info().name,
        gpu.adapter_info().backend
    );
    let mut painter = Painter::new(gpu.device());
    let mut controls = ControlPainter::new(f);
    for (size, scale) in [([1280, 720], 1.), ([1440, 900], 1.25), ([1920, 1080], 1.5)] {
        let mut anchor = None;
        let mut frame = |s: &mut Screen, t: &mut Tree, state: &str| -> Result<Vec<u8>, String> {
            s.sync(t, f, size, scale)?;
            let mid = t.geometry(s.inspect).unwrap().visible;
            assert_eq!(mid, *anchor.get_or_insert(mid));
            let list = controls.draw(t, &painter, gpu.device(), gpu.queue(), |id| s.look(id))?;
            let (rgba, stats) = capture(&gpu, &mut painter, &list)?;
            // 在各数值框左侧独立检查 X/Y/Z/W 和颜色通道的字形像素。
            for (path, axes) in [
                ("position", 3),
                ("rotation", 4),
                ("scale", 3),
                ("base_color", 4),
            ] {
                if s.panel.editor(path, 0).is_none() {
                    continue;
                }
                for axis in 0..axes {
                    let field = s.panel.editor(path, axis).unwrap();
                    let r = t.geometry(field).unwrap().visible;
                    let start = r.min[0] - (44. * scale).round() as u32;
                    let stop = r.min[0] - (8. * scale).round() as u32;
                    assert!(
                        (r.min[1]..r.max[1])
                            .any(|y| (start..stop)
                                .any(|x| rgba[((y * size[0] + x) * 4) as usize] > 128)),
                        "{path} {axis} label"
                    );
                }
            }
            let stem = format!("inspector-{}-{state}", size[0]);
            println!(
                "{stem} type={} parents={} vertices={} batches={}",
                s.panel.name(),
                s.panel.ancestors().len(),
                stats.vertices,
                stats.batches
            );
            if let Some(dir) = std::env::var_os("XGC_WINDOWS_OUTPUT") {
                std::fs::write(
                    std::path::PathBuf::from(dir).join(format!("{stem}.rgba")),
                    &rgba,
                )
                .map_err(|e| e.to_string())?;
            }
            Ok(rgba)
        };
        let mut t = Tree::new();
        let mut s = Screen::build(&mut t)?;
        frame(&mut s, &mut t, "transform")?;
        assert!(s.panel.editor("position", 2).is_some());
        let button = s.buttons.iter().find(|b| b.0 == Transform::ID.0).unwrap().1;
        let material = s.buttons.iter().find(|b| b.0 == Material::ID.0).unwrap().1;
        let old = t.get::<Button>(button).unwrap().label.clone();
        click(&mut t, s.inspect);
        s.sync(&mut t, f, size, scale)?;
        click(&mut t, button);
        rest(&mut t);
        let before = frame(&mut s, &mut t, "selected")?;
        assert_eq!(s.panel.name(), "button");
        assert_eq!(s.panel.ancestors().first(), Some(&t.root()));
        assert_eq!(s.panel.ancestors().last(), t.parent(button)?.as_ref());
        assert!(s.panel.editor("layout.width", 0).is_none());
        let edit = s.panel.editor("button.label", 0).unwrap();
        click(&mut t, edit);
        type_text(&mut t, "Local pose");
        let draft = frame(&mut s, &mut t, "draft")?;
        assert_ne!(t.draft().unwrap().text(), old);
        assert_eq!(t.get::<Button>(button).unwrap().label, old);
        assert!(draft != before);
        send(&mut t, Key::Named(NamedKey::Escape), None);
        rest(&mut t);
        let cancelled = frame(&mut s, &mut t, "cancel")?;
        assert!(cancelled == before, "Cancel must restore all pixels");
        click(&mut t, edit);
        type_text(&mut t, "Local pose");
        send(&mut t, Key::Named(NamedKey::Enter), None);
        rest(&mut t);
        let changed = frame(&mut s, &mut t, "commit")?;
        assert_eq!(t.get::<Button>(button).unwrap().label, "Local pose");
        assert!(changed != before);
        click(&mut t, s.inspect);
        s.sync(&mut t, f, size, scale)?;
        click(&mut t, material);
        rest(&mut t);
        let initial = frame(&mut s, &mut t, "material")?;
        let field = s.panel.editor("roughness", 0).unwrap();
        assert_eq!(t.get::<NumberBox>(field).unwrap().value, 0.35);
        let anchor = t.geometry(field).unwrap().visible;
        click(&mut t, field);
        type_text(&mut t, "7");
        send(&mut t, Key::Named(NamedKey::Enter), None);
        frame(&mut s, &mut t, "error")?;
        assert!(t.draft().unwrap().error().is_some());
        assert_eq!(anchor, t.geometry(field).unwrap().visible);
        assert_eq!(t.get::<NumberBox>(field).unwrap().value, 0.35);
        send(&mut t, Key::Named(NamedKey::Escape), None);
        rest(&mut t);
        let recovered = frame(&mut s, &mut t, "recovered")?;
        assert!(t.draft().is_none() && recovered == initial);
    }
    assert_eq!(f.system_queries(), 0);
    Ok(())
}
