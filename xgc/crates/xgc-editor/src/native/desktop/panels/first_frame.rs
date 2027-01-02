//! 以正式文档第一次绘制的可见矩形核对 Scene。输入 PNG 必须由同批命令行生成。
use super::super::shot::Snapshot;
use super::*;
use crate::{
    fixtures::{static_project, CHILDREN, SCENE},
    scene_view::{first_frame::*, flags::Column},
    scratch::Scratch,
};
use std::{fs, path::Path};
use xgc_ui::layout::Pixels;
use xgc_world::{Camera, GlobalTransform, World};

fn paint(frame: &mut Snapshot<'_>) -> (Pixels, Vec<u8>) {
    let pixels = frame.rgba().unwrap();
    let area = frame.scene_area();
    assert!(area.min.iter().all(|x| *x > 0));
    assert_eq!(
        area.size(),
        frame.doc.scene.texture.as_ref().unwrap().size()
    );
    (area, pixels)
}

fn verify_png(file: &Path, size: [u32; 2], rgba: &[u8]) {
    let mut png = png::Decoder::new(fs::File::open(file).unwrap())
        .read_info()
        .unwrap();
    let mut data = vec![0; png.output_buffer_size()];
    let info = png.next_frame(&mut data).unwrap();
    assert_eq!([info.width, info.height], size);
    assert_eq!(info.color_type, png::ColorType::Rgba);
    assert_eq!(info.bit_depth, png::BitDepth::Eight);
    assert_eq!(info.buffer_size(), rgba.len());
    assert_eq!(
        data.iter().zip(rgba).filter(|(a, b)| a != b).count(),
        0,
        "{}",
        file.display()
    );
}

fn branches(
    state: EditorState,
    gpu: GpuContext,
    fonts: &Fonts,
    size: [u32; 2],
    png: Option<&Path>,
) -> GpuContext {
    let original = state.world().world_data();
    let mut frame = Snapshot::new(state, gpu, fonts, size).unwrap();
    let (area, first) = paint(&mut frame);
    let kind = if let Some(file) = png {
        verify_png(file, size, &first);
        "XGame"
    } else {
        "static"
    };
    let doc = &mut frame.doc;
    assert_camera(&mut doc.state);
    assert_children(doc.state.world(), 0.);
    assert_eq!(doc.state.world().world_data(), original);
    let points = check_projection(
        &mut doc.state,
        &mut doc.renderer,
        area.min.map(|x| x as f32),
        area.size(),
    );

    // 独立于射线验证画面。隐藏父级后四个中心都必须失去原模型，恢复后逐字节相同。
    for id in [13, 22] {
        doc.state
            .scene_view()
            .unwrap()
            .toggle_flag(EntityId::from_raw(id), Column::Visibility);
    }
    let (hidden_area, hidden) = paint(&mut frame);
    assert_eq!(hidden_area, area);
    for ((raw, _), point) in CHILDREN.into_iter().zip(points) {
        let [x, y] = point.map(|n| n.floor() as u32);
        assert!(area.contains([x, y]));
        let i = ((y * size[0] + x) * 4) as usize;
        assert_ne!(
            &first[i..i + 3],
            &hidden[i..i + 3],
            "未看到 {raw} 在 {point:?} 的网格"
        );
        eprintln!(
            "source={kind} size={size:?} scene={area:?} entity={raw} pixel={point:?} visible={:?} hidden={:?}",
            &first[i..i+3], &hidden[i..i+3]
        );
    }
    frame
        .doc
        .state
        .scene_view()
        .unwrap()
        .reset_flags(Column::Visibility);
    let (restored_area, restored) = paint(&mut frame);
    assert_eq!(restored_area, area);
    assert!(first == restored, "恢复可见性后画面改变");
    let mut state = frame.doc.state;
    assert_eq!(state.world().world_data(), original);
    assert!(!state.is_dirty() && !state.can_undo() && !state.can_redo());
    if png.is_some() {
        assert_agent(state.path().unwrap(), &state);
    } else {
        let path = state.path().unwrap().to_owned();
        switch_and_save(&mut state, &path);
        let mut reopened = Snapshot::new(
            EditorState::open(&path).unwrap(),
            frame.doc.gpu,
            fonts,
            size,
        )
        .unwrap();
        let (actual, after) = paint(&mut reopened);
        assert_eq!(area, actual);
        let moved = (area.min[1]..area.max[1]).any(|y| {
            let offset = |x| ((y * size[0] + x) * 4) as usize;
            let row = offset(area.min[0])..offset(area.max[0]);
            first[row.clone()] != after[row]
        });
        assert!(moved, "切场编辑保存后，重开没有改变 Scene 画面");
        let state = &mut reopened.doc.state;
        assert_camera(state);
        assert_children(state.world(), 2.);
        state.play(Default::default()).unwrap();
        state.pause();
        assert_eq!(state.step().unwrap().unwrap().frame, 0);
        assert_children(state.world(), 2.);
        return reopened.doc.gpu;
    }
    frame.doc.gpu
}

#[test]
#[ignore = "需要 GPU、只读 XGC_SAVE_PROJECT 及同批正式入口生成的 XGC_FIRST_FRAME_PNG 三档截图"]
fn desktop_first_frame() {
    let project = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let png = PathBuf::from(std::env::var_os("XGC_FIRST_FRAME_PNG").unwrap());
    let file = project.join("scenes/showcase.json");
    let bytes = fs::read(&file).unwrap();
    let mut gpu = GpuContext::headless().unwrap();
    let info = gpu.adapter_info();
    assert_ne!(info.device_type, wgpu::DeviceType::Cpu);
    eprintln!("adapter={} backend={:?}", info.name, info.backend);
    let fonts = fonts::install(fonts::Sources::WithSystem).unwrap();
    for size @ [width, height] in [[1280, 720], [1440, 900], [1920, 1080]] {
        let fixture = static_project();
        gpu = branches(
            EditorState::open(&fixture.0).unwrap(),
            gpu,
            &fonts,
            size,
            None,
        );
        let path = png.join(format!("{width}x{height}.png"));
        gpu = branches(
            EditorState::open_snapshot(&project).unwrap(),
            gpu,
            &fonts,
            size,
            Some(&path),
        );
        assert_eq!(fs::read(&file).unwrap(), bytes);
    }
    let scratch = Scratch::new();
    let path = scratch.0.join(SCENE);
    let mut camera = World::new();
    camera.spawn((
        Camera::default(),
        GlobalTransform {
            position: [3., 5., 7.],
            ..Default::default()
        },
    ));
    xgc_store::save_world(&path, &camera.world_data()).unwrap();
    let size = [1280, 720];
    let mut single = Snapshot::new(EditorState::open(&path).unwrap(), gpu, &fonts, size).unwrap();
    single.rgba().unwrap();
    assert_camera(&mut single.doc.state);
    assert_eq!(single.doc.state.world().world_data(), camera.world_data());

    let mut demo = EditorState::demo();
    let before = demo.world().world_data();
    let eye = demo.world().active_camera().unwrap().2;
    let path = scratch.0.join("demo.json");
    demo.save_as(&path).unwrap();
    let mut frame = Snapshot::new(
        EditorState::open(&path).unwrap(),
        single.doc.gpu,
        &fonts,
        size,
    )
    .unwrap();
    frame.rgba().unwrap();
    let state = &mut frame.doc.state;
    assert_camera(state);
    assert_eq!(state.world().world_data(), before);
    state.play(Default::default()).unwrap();
    state.pause();
    assert_eq!(state.step().unwrap().unwrap().frame, 0);
    assert_eq!(state.world().active_camera().unwrap().2, eye);
}
