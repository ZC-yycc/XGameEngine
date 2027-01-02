//! 从正式控件树选取取景工具。实图和相机参数均来自隔离工程。
use super::*;
use std::path::Path;
use xgc_ui::Choice;

fn save(out: &Path, size: [u32; 2], action: &str, data: &[u8]) {
    let file = std::fs::File::create(out.join(format!("{}-{action}.png", size[0]))).unwrap();
    let mut encoder = png::Encoder::new(file, size[0], size[1]);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut png = encoder.write_header().unwrap();
    png.write_image_data(data).unwrap();
    png.finish().unwrap();
}

fn aspect(tree: &Tree, id: Id) -> Option<Id> {
    if tree.get::<Choice>(id).is_some_and(|c| {
        ["16:9", "4:3", "1:1", "9:16"]
            .iter()
            .all(|ratio| c.items.iter().any(|s| s.contains(ratio)))
    }) && tree
        .geometry(id)
        .is_some_and(|g| !g.visible.size().contains(&0))
    {
        return Some(id);
    }
    tree.children(id)
        .unwrap()
        .iter()
        .find_map(|&k| aspect(tree, k))
}

#[test]
#[ignore = "需要显卡、XGC_SAVE_PROJECT 指向 XGame 副本，XGC_CAMERA_OUTPUT 为新建的截图目录"]
fn camera_framing_at_three_widths() {
    let path = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let out = PathBuf::from(std::env::var_os("XGC_CAMERA_OUTPUT").unwrap());
    let fonts = fonts::install(fonts::Sources::WithSystem).unwrap();
    let mut gpu = GpuContext::headless().unwrap();
    assert_ne!(gpu.adapter_info().device_type, wgpu::DeviceType::Cpu);
    for size in [[1280, 720], [1440, 900], [1920, 1080]] {
        let state = EditorState::open_snapshot(&path).unwrap();
        let id = state.world().active_camera().unwrap().0;
        if size[0] == 1280 {
            // 只在新建的验收目录序列化一份未改动的世界，供实窗保存前后逐字段核对。
            crate::create_snapshot(&out.join("control.json"), &state.world().world_data()).unwrap();
        }
        let mut f = Snapshot::new(state, gpu, &fonts, size).unwrap();
        f.rgba().unwrap();
        f.doc.state.select(Some(id));
        let rgba = f.rgba().unwrap();
        save(&out, size, "camera", &rgba);
        let body = f.dock.body(f.workspace.primary(Kind::Scene)).unwrap();
        let menu = aspect(&f.tree, body).expect("选中相机后 Scene 缺少四档画幅取景入口");
        check_framing(&mut f, size, &out, menu);
        gpu = f.doc.gpu;
    }
}

fn find(t: &Tree, id: Id, name: &str) -> Option<Id> {
    if t.get::<xgc_ui::Button>(id).is_some_and(|b| b.label == name)
        || t.get::<xgc_ui::Label>(id).is_some_and(|l| l.text == name)
    {
        assert!(
            !t.geometry(id).unwrap().visible.size().contains(&0),
            "{name}"
        );
        return Some(id);
    }
    t.children(id)
        .unwrap()
        .iter()
        .find_map(|&k| find(t, k, name))
}
fn find_components(t: &Tree, id: Id) -> Option<Id> {
    if t.get::<Choice>(id)
        .is_some_and(|c| c.items == ["Camera", "Transform"])
    {
        return Some(id);
    }
    t.children(id)
        .unwrap()
        .iter()
        .find_map(|&k| find_components(t, k))
}
fn hit(f: &mut Snapshot<'_>, id: Id) {
    let p = f.tree.geometry(id).unwrap().visible;
    assert!(!p.size().contains(&0));
    f.click(p);
}

// 除了线段数量，还要验证从侧面检查时，取景窗没有覆盖近面和朝向标记。
fn check_occlusion(f: &Snapshot<'_>, overlay: Id, width: u32) {
    let scene = f.scene_area();
    let panel = f.tree.geometry(overlay).unwrap().visible;
    let hidden = f
        .doc
        .scene
        .edges
        .iter()
        .flatten()
        .filter(|p| {
            let point = std::array::from_fn(|i| {
                scene.min[i] + (p[i] * scene.size()[i] as f32).round() as u32
            });
            panel.contains(point)
        })
        .count();
    eprintln!(
        "width={width} preview={:?} hidden_endpoints={hidden}",
        panel.size()
    );
    assert_eq!(hidden, 0, "取景窗遮住视锥端点");
}

fn check_framing(f: &mut Snapshot<'_>, size: [u32; 2], out: &Path, menu: Id) {
    use xgc_ui::input::MouseButton;
    let scene = f.workspace.primary(Kind::Scene);
    let inspector = f.dock.body(f.workspace.primary(Kind::Inspector)).unwrap();
    let area = f.scene_area();
    let before = f.doc.state.world().world_data();
    let camera = f.doc.state.selected().unwrap();
    let home = f.doc.state.scene_view().unwrap().orbit.view(size);
    let tools = f.workspace.state(scene).overlay.as_ref().unwrap();
    let (root, image, pin, close) = (tools.root, tools.image, tools.pin, tools.close);
    let panel = f.tree.geometry(root).unwrap().visible;
    assert!(
        area.min[0] <= panel.min[0]
            && area.min[1] <= panel.min[1]
            && panel.max[0] <= area.max[0]
            && panel.max[1] <= area.max[1]
    );
    let corner = panel.min.map(|v| v as f32 + 2.);
    assert!(f.tree.wheel(corner, [0., 26.]));
    assert!(f.tree.press(MouseButton::Right, corner));
    f.tree.pointer_moved([corner[0] + 350., corner[1] + 30.]);
    f.tree.release(MouseButton::Right, corner, 1., None);
    f.tree.finish_input_batch(None);
    f.rgba().unwrap();
    assert_eq!(home, f.doc.state.scene_view().unwrap().orbit.view(size));
    let inspect = find(&f.tree, inspector, "Show Frustum").unwrap();
    assert!(find(&f.tree, inspector, "Game camera").is_some());
    assert!(find(&f.tree, inspector, "CameraFollow.lua").is_some());
    assert!(find(&f.tree, inspector, "FOV Y (deg)").is_some());
    let component = find_components(&f.tree, inspector).unwrap();
    for index in [1, 0] {
        hit(f, component);
        let pixels = f.rgba().unwrap();
        if index == 1 {
            save(out, size, "filter", &pixels);
        }
        let options = f.tree.menu_layout().expect("组件菜单没有显示");
        assert_eq!(options.owner, component);
        f.click(options.row(index).unwrap());
        let pixels = f.rgba().unwrap();
        if index == 1 {
            save(out, size, "transform", &pixels);
        }
        let button = f.tree.geometry(component).unwrap().visible;
        assert_eq!(button.size(), [128, 26], "切换属性挤掉了组件菜单");
        assert!(find(&f.tree, inspector, "CameraFollow.lua").is_some());
        assert_eq!(
            f.tree.get::<Choice>(component).unwrap().index as usize,
            index
        );
        assert_eq!(
            find(&f.tree, inspector, "FOV Y (deg)").is_some(),
            index == 0
        );
    }
    hit(f, inspect);
    let pixels = f.rgba().unwrap();
    save(out, size, "frustum", &pixels);
    assert_eq!(f.scene_area(), area);
    assert_ne!(home, f.doc.state.scene_view().unwrap().orbit.view(size));
    let edges = f.doc.scene.edges.len();
    assert!(edges >= 6, "视锥边不足 {edges}");
    check_occlusion(f, root, size[0]);
    hit(f, menu);
    save(out, size, "aspects", &f.rgba().unwrap());
    f.click(f.tree.menu_layout().unwrap().row(3).unwrap());
    save(out, size, "portrait", &f.rgba().unwrap());
    assert_eq!(f.tree.get::<Choice>(menu).unwrap().index, 3);
    check_occlusion(f, root, size[0]);
    hit(f, pin);
    f.rgba().unwrap();
    let spinner = f
        .doc
        .state
        .entities()
        .into_iter()
        .find(|e| e.name == "Spinner")
        .unwrap()
        .id;
    f.doc.state.select(Some(spinner));
    save(out, size, "pin", &f.rgba().unwrap());
    assert_eq!(f.doc.state.selected(), Some(spinner));
    assert_eq!(f.doc.preview.target(&f.doc.state), Some(camera));
    hit(f, image);
    f.rgba().unwrap();
    assert_eq!(f.doc.state.selected(), Some(camera));
    hit(f, close);
    save(out, size, "closed", &f.rgba().unwrap());
    assert!(f.workspace.state(scene).overlay.is_none() && f.doc.scene.edges.is_empty());
    let open = find(&f.tree, inspector, "Preview").unwrap();
    hit(f, open);
    f.rgba().unwrap();
    assert!(f.workspace.state(scene).overlay.is_some());
    assert_eq!(f.scene_area(), area);
    assert_eq!(before, f.doc.state.world().world_data());
    assert!(!f.doc.state.can_undo() && !f.doc.state.is_dirty());
    eprintln!("width={} camera={camera} edges={edges} pin={spinner} close=true reopen=true unchanged=true",size[0]);
}
