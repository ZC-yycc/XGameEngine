//! UI08 文字验收。使用真实字库、控件测量、矢量图标、图集和离屏回读。
use std::{collections::BTreeSet, path::PathBuf};
use xgc_editor::native::{
    capture,
    fonts::{install, Sources},
};
use xgc_render::GpuContext;
use xgc_ui::{
    draw::{Color, DrawList, Icon, Painter, Rect},
    layout::{Flow, LayoutSpec, Theme},
    text::{
        Fonts, GlyphCache,
        Style::{self, Code, Ui},
        TextLayout,
    },
    Button, WidgetTree,
};

const INK: Color = Color::rgb(227, 231, 238);
const MUTED: Color = Color::rgb(165, 177, 194);
const BLUE: Color = Color::rgb(125, 194, 255);
const GOLD: Color = Color::rgb(250, 194, 111);
const BG: Color = Color::rgb(26, 29, 35);
const PANEL: Color = Color::rgb(34, 38, 46);
const RULE: Color = Color::rgb(58, 64, 75);
const ACCENT: &str = "Cafe\u{301}";

struct Label {
    at: [f32; 2],
    color: Color,
    layout: TextLayout,
}

// 从相同控件的实际测量结果落字，校验含内边距的尺寸。
fn menu(fonts: &Fonts, scale: f32) -> Result<Vec<Label>, String> {
    let mut tree = WidgetTree::new();
    let root = tree.root();
    let theme = Theme::default();
    tree.set_layout(
        root,
        LayoutSpec {
            flow: Flow::Row,
            ..Default::default()
        },
    )?;
    let mut buttons = Vec::new();
    for name in ["File", "Edit", "View", "Project", "Window", "Help"] {
        buttons.push((tree.mount(root, Button::new(name))?, name));
    }
    let mut rows = Vec::new();
    let measure = tree.layout(
        [800, (32. * scale) as u32],
        scale.into(),
        theme,
        &mut |s, p| fonts.measure(s, p),
    )?;
    assert_eq!(measure.text_runs, buttons.len());
    for (id, name) in buttons {
        let p = tree.geometry(id).unwrap().visible;
        let layout = fonts.layout(name, theme.font_size as f32 * scale, Ui)?;
        let [w, h] = layout.size();
        assert!(
            ((p.max[0] - p.min[0]) as f32 - w - 2. * theme.text_padding as f32 * scale).abs() <= 1.
        );
        assert!(h <= (p.max[1] - p.min[1]) as f32);
        rows.push(Label {
            at: [
                8. * scale + (p.min[0] + p.max[0]) as f32 * 0.5 - w * 0.5,
                (32. * scale - h) * 0.5,
            ],
            color: INK,
            layout,
        });
    }
    Ok(rows)
}

fn page(fonts: &Fonts, scale: f32, list: &mut DrawList<'_>) -> Result<Vec<Label>, String> {
    let [w, h] = list.size().map(|d| d as f32 / scale);
    let rect = |x: f32, y: f32, r: f32, b: f32| Rect {
        min: [x * scale, y * scale],
        max: [r * scale, b * scale],
    };
    let mut rows = menu(fonts, scale)?;
    let mut label =
        |x: f32, y: f32, px: f32, style: Style, color, text: &str| -> Result<(), String> {
            let layout = fonts.layout(text, px * scale, style)?;
            let at = [x * scale, y * scale];
            assert!(
                at[0] + layout.size()[0] <= w * scale && at[1] + layout.size()[1] <= h * scale,
                "overflow {text}"
            );
            if text.contains('\u{10ffff}') {
                assert_eq!(layout.missing(), std::slice::from_ref(&(1..5)));
            } else {
                assert!(layout.missing().is_empty(), "{text}");
            }
            rows.push(Label { layout, at, color });
            Ok(())
        };
    list.rect(rect(0., 0., w, h), BG);
    list.rect(rect(0., 0., w, 32.), PANEL);
    list.rect(rect(0., 33., 224., h - 30.), PANEL);
    list.icon(rect(15., 50., 33., 68.), Icon::Folder, BLUE);
    label(42., 47., 15., Ui, INK, "Dawnline")?;
    label(16., 89., 13., Ui, MUTED, "String keys")?;
    list.rect(rect(0., 116., 224., 150.), Color::rgb(44, 68, 94));
    list.rect(rect(0., 116., 3., 150.), BLUE);
    for (i, name) in [
        "route.goal",
        "route.lit",
        "route.checkpoint",
        "route.resume",
        "route.reset",
        "title",
    ]
    .iter()
    .enumerate()
    {
        label(
            24.,
            122. + i as f32 * 34.,
            14.,
            Code,
            if i == 0 { Color::WHITE } else { MUTED },
            name,
        )?;
    }
    list.icon(rect(248., 54., 268., 74.), Icon::File, BLUE);
    label(280., 48., 20., Ui, INK, "locales.ron")?;
    label(418., 54., 14., Code, MUTED, "route.goal")?;
    label(248., 98., 13., Ui, MUTED, "Locale")?;
    label(404., 98., 13., Ui, MUTED, "Translation")?;
    for (i, (locale, message)) in [
        ("en", "Jump at the stripes. Light 3 beacons."),
        ("zh-CN", "在橙线上起跳，点亮三座信标"),
        ("zh-TW", "在橙線上起跳，點亮三座信標"),
        ("ja", "オレンジの線で跳び、灯台を３つ灯そう"),
        ("ko", "주황색 선에서 뛰어 봉화 3개 켜기"),
        ("ru", "Прыгайте с полос. Зажгите 3 маяка."),
    ]
    .into_iter()
    .enumerate()
    {
        let y = 126. + 44. * i as f32;
        list.rect(rect(248., y, w - 24., y + 1.), RULE);
        label(248., y + 11., 15., Code, BLUE, locale)?;
        label(404., y + 8., 17., Ui, INK, message)?;
    }
    list.rect(rect(224., 406., w, 407.), RULE);
    list.icon(rect(248., 429., 266., 447.), Icon::Code, MUTED);
    label(276., 425., 15., Ui, INK, "Source")?;
    list.rect(rect(248., 463., w - 24., 548.), PANEL);
    for (i, s) in [
        r#""en":    "Jump at the stripes. Light 3 beacons.","#,
        r#""zh-CN": "在橙线上起跳，点亮三座信标","#,
    ]
    .into_iter()
    .enumerate()
    {
        let y = 477. + i as f32 * 28.;
        label(266., y, 15., Code, MUTED, &(i + 1).to_string())?;
        label(312., y, 15., Code, Color::rgb(156, 215, 187), s)?;
    }
    for (x, name, s) in [
        (248., "Combining mark", ACCENT),
        (462., "Ligature", "office"),
        (632., "Right to left", "مرحبا   שלום"),
        (890., "Missing glyph", "A\u{10ffff}B"),
    ] {
        label(x, 575., 13., Ui, MUTED, name)?;
        label(x, 601., 21., Ui, INK, s)?;
    }
    list.rect(rect(0., h - 30., w, h), PANEL);
    list.icon(rect(15., h - 23., 31., h - 7.), Icon::Warning, GOLD);
    label(40., h - 26., 14., Ui, GOLD, "Missing glyph for U+10FFFF")?;
    label(
        w - 154.,
        h - 26.,
        14.,
        Code,
        MUTED,
        &format!("UTF-8    {}%", (scale * 100.) as u32),
    )?;
    let sample = rows.iter().find(|l| l.at[1] == 601. * scale).unwrap();
    let stop = sample.layout.caret(ACCENT.len()).unwrap();
    assert_eq!(sample.layout.hit(stop.position).unwrap().byte, ACCENT.len());
    let [x, y] = sample.at;
    let x = x + stop.position[0] + scale;
    list.line([x, y], [x, y + stop.height], scale, BLUE);
    Ok(rows)
}

fn visible(pixels: &[u8], w: u32, at: [f32; 2], size: [f32; 2]) -> bool {
    let [x, y] = at.map(|p| p.floor() as u32);
    let [r, b] = std::array::from_fn(|i| (at[i] + size[i]).ceil() as u32);
    (y..b).any(|j| (x..r).any(|i| pixels[((j * w + i) * 4) as usize] > 100))
}

fn render(
    gpu: &GpuContext,
    painter: &mut Painter,
    fonts: &Fonts,
    size: [u32; 2],
    scale: f32,
) -> Result<Vec<u8>, String> {
    let mut cache = GlyphCache::new(fonts);
    let mut list = DrawList::new(size);
    let labels = page(fonts, scale, &mut list)?;
    let layouts: Vec<_> = labels.iter().map(|l| &l.layout).collect();
    assert!(cache
        .draw(&mut DrawList::new(size), layouts[0], [0., 0.], INK)
        .is_err());
    let stats = cache.prepare(fonts, painter, gpu.device(), gpu.queue(), &layouts)?;
    assert!(stats.uploads > 0);
    let repeat = cache.prepare(fonts, painter, gpu.device(), gpu.queue(), &layouts)?;
    assert_eq!((repeat.uploads, repeat.resets), (0, 0));
    for l in &labels {
        cache.draw(&mut list, &l.layout, l.at, l.color)?;
    }
    let (rgba, draw) = capture(gpu, painter, &list)?;
    assert!(draw.image_batches > 0);
    for l in &labels {
        assert!(
            visible(&rgba, size[0], l.at, l.layout.size()),
            "empty at {:?}",
            l.at
        );
    }
    println!(
        "size={size:?} scale={scale} labels={} atlas={stats:?} warm_uploads={} batches={}",
        labels.len(),
        repeat.uploads,
        draw.batches
    );
    Ok(rgba)
}

// 逐格核对真实墨迹。额外两组比较组合字符与预组字、缺字与替代字的完整像素。
fn coverage(gpu: &GpuContext, painter: &mut Painter, fonts: &Fonts) -> Result<(), String> {
    let codes: BTreeSet<_> = [
        include_str!("../../../../projects/Dawnline/locales.ron"),
        include_str!("../../../../projects/XGame/locales.ron"),
        include_str!("../src/scene_ops/project/locales.ron"),
    ]
    .into_iter()
    .flat_map(str::chars)
    .chain('!'..='~')
    .filter(|c| !c.is_whitespace())
    .collect();
    let mut lines = Vec::new();
    for c in &codes {
        let line = fonts.layout(&c.to_string(), 18., Ui)?;
        assert!(line.missing().is_empty(), "missing {c:?}");
        lines.push(line);
    }
    for s in ["é", "e\u{301}", "�", "\u{10ffff}"] {
        lines.push(fonts.layout(s, 18., Ui)?);
    }
    let mut cache = GlyphCache::new(fonts);
    let stats = cache.prepare(
        fonts,
        painter,
        gpu.device(),
        gpu.queue(),
        &lines.iter().collect::<Vec<_>>(),
    )?;
    let size = [1024, 32 * (lines.len() as u32).div_ceil(32)];
    let pos = |i: usize| [(i % 32) * 32, (i / 32) * 32];
    let mut list = DrawList::new(size);
    for (i, line) in lines.iter().enumerate() {
        let [x, y] = pos(i);
        cache.draw(
            &mut list,
            line,
            [(x + 5) as f32, (y + 2) as f32],
            Color::WHITE,
        )?;
    }
    let (rgba, _) = capture(gpu, painter, &list)?;
    let cell = |i| {
        let [x, y] = pos(i);
        let mut data = Vec::new();
        for j in y..y + 32 {
            let start = (j * 1024 + x) * 4;
            data.extend_from_slice(&rgba[start..start + 32 * 4]);
        }
        data
    };
    for (i, c) in codes.iter().enumerate() {
        assert!(
            cell(i).chunks_exact(4).any(|p| p[0] > 0),
            "no ink for {c:?}"
        );
    }
    for i in [codes.len(), codes.len() + 2] {
        let data = cell(i);
        assert!(data.chunks_exact(4).any(|p| p[0] > 0));
        assert!(data == cell(i + 1), "glyph mismatch at {i}");
    }
    assert_eq!(fonts.system_queries(), 0);
    println!("bundled visible={} normalized_equal=true replacement_equal=true system_queries=0 {stats:?}",codes.len());
    Ok(())
}

// 让每个字形独占一页。复用、跨字库拒绝和重新装入当前帧都要可观察。
fn reuse(gpu: &GpuContext, painter: &Painter, fonts: &Fonts, other: &Fonts) -> Result<(), String> {
    let mut cache = GlyphCache::new(fonts);
    let glyphs = (800..805)
        .map(|p| fonts.layout("W", p as f32, Ui))
        .collect::<Result<Vec<_>, _>>()?;
    let foreign = other.layout("W", 800., Ui)?;
    let prepare = |cache: &mut GlyphCache, lines: &[&TextLayout]| {
        cache.prepare(fonts, painter, gpu.device(), gpu.queue(), lines)
    };
    assert!(prepare(&mut cache, &[&foreign]).is_err());
    let first = prepare(&mut cache, &glyphs[..4].iter().collect::<Vec<_>>())?;
    assert_eq!((first.pages, first.uploads, first.resets), (4, 4, 0));
    let visible = [&glyphs[1], &glyphs[4]];
    let next = prepare(&mut cache, &visible)?;
    assert_eq!((next.pages, next.uploads, next.resets), (2, 2, 1));
    assert_eq!(prepare(&mut cache, &visible)?.uploads, 0);
    let mut list = DrawList::new([1024; 2]);
    assert!(cache.draw(&mut list, &glyphs[0], [0., 0.], INK).is_err());
    for line in visible {
        cache.draw(&mut list, line, [0., 0.], INK)?;
    }
    println!("atlas full={first:?} rebuilt={next:?} stale_rejected=true foreign_rejected=true");
    Ok(())
}

fn main() -> Result<(), String> {
    let gpu = GpuContext::headless().map_err(|e| e.to_string())?;
    println!(
        "adapter={} backend={:?}",
        gpu.adapter_info().name,
        gpu.adapter_info().backend
    );
    let mut painter = Painter::new(gpu.device());
    let bundled = install(Sources::Bundled)?;
    let normal = install(Sources::WithSystem)?;
    reuse(&gpu, &painter, &bundled, &normal)?;
    coverage(&gpu, &mut painter, &bundled)?;
    for (size, scale) in [([1280, 720], 1.), ([1440, 900], 1.25), ([1920, 1080], 1.5)] {
        let rgba = render(&gpu, &mut painter, &bundled, size, scale)?;
        assert!(rgba == render(&gpu, &mut painter, &normal, size, scale)?);
        if let Some(dir) = std::env::var_os("XGC_WINDOWS_OUTPUT") {
            let path = PathBuf::from(dir).join(format!("text-{}.rgba", size[0]));
            std::fs::write(path, &rgba).map_err(|e| e.to_string())?;
        }
    }
    assert_eq!(bundled.system_queries(), 0);
    assert!(normal.system_queries() > 0);
    println!(
        "pixel_equal=3 bundled_queries=0 system_candidates={}",
        normal.system_queries()
    );
    Ok(())
}
