//! 与 GPU 结果独立的颜色和双线性采样对照。只在验收截帧时读回。
use super::{box_at, ORIGINS, SIZE, VIEW};
use xgc_editor::native::{capture, Viewport};
use xgc_render::GpuContext;
use xgc_ui::draw::{Atlas, Color, DrawList, Painter};

pub fn color(gpu: &GpuContext, painter: &mut Painter) -> Result<(), String> {
    let device = gpu.device();
    let mut atlas = Atlas::new(painter, device, [16, 8])?;
    let fade = atlas.insert(gpu.queue(), [2, 1], &[255, 0, 0, 255, 0, 255, 0, 0])?;
    let blue = atlas.insert(gpu.queue(), [1, 1], &[0, 0, 255, 255])?;
    let second = Atlas::new(painter, device, [4, 4])?;
    let mut list = DrawList::new([80, 16]);
    let all = box_at([0, 0], list.size());
    assert!(list.tile(all, &second, &blue, Color::WHITE).is_err());
    list.rect(all, Color::rgb(0, 0, 0));
    list.rect(box_at([0, 0], [16, 16]), Color::rgb(32, 128, 240));
    list.rect(box_at([16, 0], [16, 16]), Color([255, 0, 0, 128]));
    list.tile(box_at([32, 0], [16, 16]), &atlas, &fade, Color::WHITE)?;
    list.tile(box_at([48, 0], [16, 16]), &atlas, &blue, Color::WHITE)?;
    list.clipped(box_at([52, 2], [24, 12]), |list| {
        list.clipped(box_at([56, 0], [24, 8]), |list| {
            list.rect(all, Color::rgb(0, 255, 0))
        });
    });
    // 线帽向起点左侧延伸，独立检查其覆盖率，不能盖住图集样本。
    list.line([68., 11.5], [80., 11.5], 2., Color::WHITE);
    let (rgba, stats) = capture(gpu, painter, &list)?;
    assert_eq!((stats.batches, stats.image_batches), (4, 1));
    let pixel = |x: usize, y: usize| -> [u8; 4] {
        let p = (80 * y + x) * 4;
        rgba[p..p + 4].try_into().unwrap()
    };
    assert_eq!(pixel(8, 8), [32, 128, 240, 255]);
    assert!(pixel(24, 8)[0].abs_diff(188) <= 1);
    assert_eq!(pixel(32, 8), [255, 0, 0, 255]);
    assert_eq!(pixel(47, 8), [0, 0, 0, 255]);
    let mut ramp = Vec::new();
    for x in 32..48 {
        let [r, g, b, a] = pixel(x, 8);
        assert_eq!([g, b, a], [0, 0, 255]);
        ramp.push(r);
    }
    assert!(ramp.windows(2).all(|p| p[0] >= p[1]) && (120..220).contains(&ramp[8]));
    for y in 0..16 {
        for x in 48..64 {
            let expected = if x >= 56 && (2..8).contains(&y) {
                [0, 255, 0, 255]
            } else {
                [0, 0, 255, 255]
            };
            assert_eq!(pixel(x, y), expected);
        }
    }
    assert_eq!(pixel(66, 11), [0, 0, 0, 255]);
    assert_eq!(pixel(67, 11), [255; 4]);
    assert!(pixel(67, 10)[0].abs_diff(srgb(1.5 - 0.5_f64.hypot(1.))) <= 1);
    assert_eq!(pixel(75, 11), [255; 4]);
    assert!(pixel(75, 10)[0].abs_diff(188) <= 1);
    assert_eq!(pixel(75, 9), [0, 0, 0, 255]);
    let mut other = Painter::new(device);
    assert!(capture(gpu, &mut other, &list).is_err());
    let mut empty = DrawList::new([4, 4]);
    let transparent = capture(gpu, painter, &empty)?.0;
    assert_eq!(transparent, [0; 64]);
    empty.rect(box_at([0, 0], [4, 4]), Color([0, 255, 0, 128]));
    let transparent = capture(gpu, painter, &empty)?.0;
    assert_eq!(transparent[3], 128);
    assert!(transparent[1].abs_diff(188) <= 1);
    println!(
        "srgb={:?} half={:?} fade={ramp:?} line={:?} clip=ok foreign=refused stats={stats:?}",
        pixel(8, 8),
        pixel(24, 8),
        pixel(75, 10)
    );
    Ok(())
}

fn linear(c: u8) -> f64 {
    let c = f64::from(c) / 255.;
    if c <= 0.04045 {
        c / 12.92
    } else {
        ((c + 0.055) / 1.055).powf(2.4)
    }
}
fn srgb(c: f64) -> u8 {
    let v = if c <= 0.0031308 {
        c * 12.92
    } else {
        1.055 * c.powf(1. / 2.4) - 0.055
    };
    (v * 255.).round() as u8
}

fn sample(pixels: &[u8], size: [u32; 2], p: [u32; 2], table: &[f64; 256]) -> [u8; 3] {
    let [x, y] = std::array::from_fn(|i| {
        ((p[i] as f64 + 0.5) * size[i] as f64 / VIEW[i] as f64 - 0.5)
            .clamp(0., (size[i] - 1) as f64)
    });
    let step = |a: u32, b: u32| ((b.min(size[1] - 1) * size[0] + a.min(size[0] - 1)) * 4) as usize;
    let (u, v) = (x as u32, y as u32);
    let src = [
        step(u, v),
        step(u + 1, v),
        step(u, v + 1),
        step(u + 1, v + 1),
    ];
    let blend = |a: f64, b: f64, f: f64| a + (b - a) * f;
    std::array::from_fn(|i| {
        let [a, b, c, d] = src.map(|offset| table[pixels[offset + i] as usize]);
        srgb(blend(
            blend(a, b, x.fract()),
            blend(c, d, x.fract()),
            y.fract(),
        ))
    })
}

pub fn validate(gpu: &GpuContext, views: [&Viewport; 2], output: &[u8]) -> Result<(), String> {
    let table = std::array::from_fn(|i| linear(i as u8));
    let mut left = Vec::new();
    let mut changes = 0;
    for (side, view) in views.into_iter().enumerate() {
        let [w, h] = view.size();
        let source = gpu
            .read_texture_rgba8(view.texture(), w, h)
            .map_err(|e| e.to_string())?;
        let [ox, oy] = ORIGINS[side];
        let mut max_delta = 0;
        let mut different = 0;
        for y in 0..VIEW[1] {
            for x in 0..VIEW[0] {
                let index = 4 * ((oy + y) * SIZE[0] + ox + x) as usize;
                let rgb = sample(&source, [w, h], [x, y], &table);
                let delta = rgb
                    .iter()
                    .enumerate()
                    .map(|(i, v)| v.abs_diff(output[index + i]))
                    .max()
                    .unwrap();
                assert_eq!(output[index + 3], 255);
                max_delta = max_delta.max(delta);
                different += usize::from(delta != 0);
                if side == 0 {
                    left.push(rgb);
                } else if rgb != left[(y * VIEW[0] + x) as usize] {
                    changes += 1;
                }
            }
        }
        // 包含硬件 sRGB 查表与双线性插值的量化误差。
        println!("side={side} source={w}x{h} compared={} nonzero_delta={different} max_byte_delta={max_delta}",VIEW[0]*VIEW[1]);
        assert!(max_delta <= 2);
    }
    assert!(changes > 100);
    println!("distinct_view_pixels={changes}");
    Ok(())
}
