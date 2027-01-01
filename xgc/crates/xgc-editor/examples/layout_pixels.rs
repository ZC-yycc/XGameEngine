//! UI06 离屏验收。只将命中部位的编号写入颜色通道，逐像素对照控件树。
use xgc_render::{FontAtlas, GpuContext};
use xgc_ui::layout::{Axis, Flow, Hit, LayoutSpec, LayoutStats, Length, Part, Pixels, Theme};
use xgc_ui::{Button, Container, NumberBox, WidgetId, WidgetTree};

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const RATIO: f64 = 0.37;

fn pipeline(device: &wgpu::Device) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("layout-part"),
        source: wgpu::ShaderSource::Wgsl(
            r#"
struct Vertex {
    @builtin(position) position: vec4<f32>,
    @location(0) @interpolate(flat) part: u32,
}
@vertex fn vs(@builtin(vertex_index) i:u32, @builtin(instance_index) part:u32) -> Vertex {
    var p = array<vec2<f32>,3>(vec2(-1.,-1.),vec2(3.,-1.),vec2(-1.,3.));
    return Vertex(vec4(p[i],0.,1.),part);
}
@fragment fn fs(v:Vertex) -> @location(0) vec4<f32> {
    return vec4(f32(v.part)/255.,0.,0.,1.);
}
"#
            .into(),
        ),
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("layout-part"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs"),
            compilation_options: Default::default(),
            targets: &[Some(FORMAT.into())],
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview: None,
        cache: None,
    })
}

// 用从后向前的覆盖顺序验证命中时从前向后的搜索。固定测试树只有三层。
fn regions(tree: &WidgetTree, widget: WidgetId, out: &mut Vec<(Hit, Pixels)>) {
    let g = tree.geometry(widget).unwrap();
    out.push((
        Hit {
            widget,
            part: Part::Body,
        },
        g.visible,
    ));
    for &id in tree.children(widget).unwrap() {
        regions(tree, id, out);
    }
    for axis in [Axis::Horizontal, Axis::Vertical] {
        if let Some(b) = g.bars[axis as usize] {
            out.push((
                Hit {
                    widget,
                    part: Part::Track(axis),
                },
                b.track,
            ));
            out.push((
                Hit {
                    widget,
                    part: Part::Thumb(axis),
                },
                b.thumb,
            ));
        }
    }
    if let Some(rect) = g.divider {
        out.push((
            Hit {
                widget,
                part: Part::Divider,
            },
            rect,
        ));
    }
}

fn compare(
    gpu: &GpuContext,
    pipeline: &wgpu::RenderPipeline,
    tree: &WidgetTree,
    [width, height]: [u32; 2],
) -> Result<(), String> {
    let device = gpu.device();
    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("layout-ids"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let mut parts = Vec::new();
    regions(tree, tree.root(), &mut parts);
    assert!(parts.len() <= 255);
    let view = target.create_view(&Default::default());
    let mut encoder = device.create_command_encoder(&Default::default());
    {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &view,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(pipeline);
        for (i, (_, rect)) in parts.iter().enumerate() {
            let [w, h] = rect.size();
            if w == 0 || h == 0 {
                continue;
            }
            let code = i as u32 + 1;
            pass.set_scissor_rect(rect.min[0], rect.min[1], w, h);
            pass.draw(0..3, code..code + 1);
        }
    }
    gpu.queue().submit([encoder.finish()]);
    let pixels = gpu
        .read_texture_rgba8(&target, width, height)
        .map_err(|e| e.to_string())?;
    assert_eq!(pixels.len(), (width * height * 4) as usize);
    let mut counts = vec![0; parts.len()];
    for (index, pixel) in pixels.chunks_exact(4).enumerate() {
        let p = [index as u32 % width, index as u32 / width];
        assert_eq!(pixel[3], 255, "uncovered at {p:?}");
        let id = usize::from(pixel[0]) - 1;
        assert_eq!(tree.hit_test(p), Some(parts[id].0), "hit mismatch at {p:?}");
        counts[id] += 1;
    }
    for part in [
        Part::Divider,
        Part::Thumb(Axis::Horizontal),
        Part::Track(Axis::Horizontal),
        Part::Thumb(Axis::Vertical),
        Part::Track(Axis::Vertical),
    ] {
        assert!(
            parts
                .iter()
                .zip(&counts)
                .any(|((hit, _), &n)| hit.part == part && n > 0),
            "missing {part:?}"
        );
    }
    Ok(())
}

fn main() -> Result<(), String> {
    let gpu = GpuContext::headless().map_err(|e| e.to_string())?;
    println!(
        "adapter={} backend={:?}",
        gpu.adapter_info().name,
        gpu.adapter_info().backend
    );
    let pipeline = pipeline(gpu.device());
    let mut atlas = FontAtlas::load().ok_or("Cannot load the font atlas.")?;
    let mut text = |s: &str, px: f64| {
        let quads = atlas.layout(
            s, px as f32, [0.; 2], [8192.; 2], None, "left", "top", false,
        );
        let width = quads
            .iter()
            .map(|g| f64::from(g.x + g.width))
            .fold(0., f64::max);
        [width, f64::from(atlas.line_height(px as f32))]
    };
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let theme = Theme::default();
    tree.set_layout(
        root,
        LayoutSpec {
            flow: Flow::Split {
                axis: Axis::Horizontal,
                ratio: RATIO,
            },
            ..Default::default()
        },
    )?;
    let list = tree.mount(
        root,
        Container {
            padding: 3.,
            gap: 2.,
        },
    )?;
    tree.set_layout(
        list,
        LayoutSpec {
            scroll: [true, true],
            ..Default::default()
        },
    )?;
    let mut labels = Vec::new();
    for i in 0..44 {
        labels.push(tree.mount(
            list,
            Button::new(format!("Select {i} {}", "long selection name ".repeat(12))),
        )?);
    }
    let stack = tree.mount(
        root,
        Container {
            padding: 4.,
            gap: 0.,
        },
    )?;
    tree.set_layout(
        stack,
        LayoutSpec {
            flow: Flow::Stack,
            ..Default::default()
        },
    )?;
    tree.mount(stack, NumberBox::default())?;
    let top = tree.mount(stack, Button::new("Save"))?;
    tree.set_layout(
        top,
        LayoutSpec {
            width: Length::Fixed(74.5),
            height: Length::Fixed(27.5),
            ..Default::default()
        },
    )?;
    let mut previous = None;
    for (size, scale) in [
        ([319, 201], 1.25),
        ([1280, 720], 1.25),
        ([1440, 900], 1.5),
        ([1920, 1080], 1.5),
        ([321, 207], 1.75),
    ] {
        let stats = tree.layout(size, scale, theme, &mut text)?;
        if previous == Some(scale) {
            assert_eq!((stats.measured, stats.text_runs), (0, 0));
        }
        previous = Some(scale);
        let split = tree.geometry(root).unwrap().divider.unwrap();
        assert_eq!(
            split.min[0],
            ((size[0] as f64 - theme.divider * scale) * RATIO).round() as u32
        );
        let extent = tree.geometry(list).unwrap().max_scroll;
        assert!(extent.iter().all(|&d| d > 0.));
        assert!(tree.scroll_to(list, extent.map(|v| v * 0.41))?);
        let scroll = tree.layout(size, scale, theme, &mut text)?;
        assert_eq!((scroll.measured, scroll.text_runs), (0, 0));
        assert_eq!(tree.geometry(labels[0]).unwrap().visible.size()[1], 0);
        let point = tree.geometry(top).unwrap().visible.min;
        assert_eq!(tree.update_hover(Some(point)).unwrap().widget, top);
        let hover = tree.layout(size, scale, theme, &mut text)?;
        assert_eq!(hover, LayoutStats::default());
        compare(&gpu, &pipeline, &tree, size)?;
        println!("size={size:?} scale={scale} divider={split:?} layout={stats:?} hover={hover:?} pixels={} mismatches=0",size[0]*size[1]);
    }
    Ok(())
}
