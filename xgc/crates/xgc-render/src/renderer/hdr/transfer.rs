//! 单独测量设备的 sRGB 编码。不经过材质、阴影、混合、曝光曲线或窗口合成。
use super::{BloomSettings, GpuContext, HdrStage, Look, ToneMapMode, HDR_FORMAT};
use wgpu::{TextureFormat, TextureUsages};

#[test]
fn half_float_to_srgb_preserves_order_and_reports_device_thresholds() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    // 正半精度位型的数值有序。覆盖 0 到 1（0x3c00）及下一段超白输入。
    let size = wgpu::Extent3d {
        width: 256,
        height: 61,
        depth_or_array_layers: 1,
    };
    let texture = |format, usage| {
        context.device().create_texture(&wgpu::TextureDescriptor {
            label: Some("half-to-srgb"),
            size,
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
    };
    let scene = texture(
        HDR_FORMAT,
        TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
    );
    let input: Vec<u8> = (0..(size.width * size.height) as u16)
        .flat_map(|bits| [bits, bits, bits, 0])
        .flat_map(u16::to_le_bytes)
        .collect();
    context.queue().write_texture(
        scene.as_image_copy(),
        &input,
        wgpu::ImageDataLayout {
            offset: 0,
            bytes_per_row: Some(size.width * 8),
            rows_per_image: Some(size.height),
        },
        size,
    );
    let view = scene.create_view(&Default::default());
    let mut stage = HdrStage::new(&context);
    for format in [TextureFormat::Rgba8UnormSrgb, TextureFormat::Bgra8UnormSrgb] {
        let output = texture(
            format,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        );
        stage.present(
            &context,
            &output.create_view(&Default::default()),
            &view,
            format,
            Look {
                bloom: BloomSettings {
                    intensity: 0.,
                    ..Default::default()
                },
                exposure: 1.,
                tone_map: ToneMapMode::Off,
            },
            None,
        );
        let rgb = context
            .read_texture_rgba8(&output, size.width, size.height)
            .unwrap();
        let mut thresholds = vec![0];
        let mut last = 0;
        for (bits, pixel) in rgb.chunks_exact(4).enumerate() {
            let byte = pixel[0];
            assert_eq!(pixel, [byte, byte, byte, 255]);
            assert!(byte >= last && byte <= last.saturating_add(1));
            if byte != last {
                thresholds.push(bits);
                last = byte;
            }
        }
        assert_eq!(rgb[0], 0);
        assert_eq!(rgb[0x3c00 * 4], 255);
        assert_eq!(thresholds.len(), 256);
        let info = context.adapter_info();
        let sample = serde_json::json!({
            "gpu": info.name, "backend": format!("{:?}", info.backend),
            "format": format!("{format:?}"), "count": rgb.len() / 4,
            "thresholds": thresholds
        });
        println!("XGC_SRGB {sample}");
    }
}
