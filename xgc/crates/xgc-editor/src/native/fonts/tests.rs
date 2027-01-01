use super::*;
use std::collections::BTreeSet;
use xgc_ui::text::{Coverage, Style, TextLayout};

fn roundtrip(layout: &TextLayout, byte: usize) {
    let caret = layout.caret(byte).unwrap();
    let hit = layout.hit(caret.position).unwrap();
    assert_eq!(hit.byte, byte, "{caret:?} hit={hit:?}");
}

#[test]
fn bundled_menu_and_all_sample_locales_without_system_queries() {
    let fonts = install(Sources::Bundled).unwrap();
    let mut codes = BTreeSet::from_iter(' '..='~');
    for s in [
        include_str!("../../../../../../projects/XGame/locales.ron"),
        include_str!("../../../../../../projects/Dawnline/locales.ron"),
        include_str!("../../scene_ops/project/locales.ron"),
        "File Edit View Window Help Open Project Settings Preferences Save As…",
        "繁體中文 日本語 かな 한국어 Русский مرحبا שלום ± × ✓ — →",
    ] {
        codes.extend(s.chars().filter(|c| !c.is_whitespace()));
    }
    for c in &codes {
        let s = c.to_string();
        let line = fonts.layout(&s, 18., Style::Ui).unwrap();
        assert!(line.missing().is_empty(), "missing {c:?}");
        assert!(
            line.glyph_count() > 0 && line.size()[0] > 0.,
            "invalid {c:?}"
        );
    }
    assert_eq!(fonts.coverage(Style::Ui, "中"), Coverage::Bundled);
    assert_eq!(fonts.coverage(Style::Ui, "A"), Coverage::Primary);
    assert_eq!(fonts.system_queries(), 0);
    println!("bundled codepoints={} system_queries=0", codes.len());
}

#[test]
fn combining_marks_ligatures_and_crlf_preserve_source_offsets() {
    let fonts = install(Sources::Bundled).unwrap();
    for scale in [1., 1.25, 1.5, 2.] {
        let px = 16. * scale;
        let s = "Cafe\u{301} office\r\nA\u{308} 中\n";
        let layout = fonts.layout(s, px, Style::Ui).unwrap();
        assert!(layout.missing().is_empty());
        for i in [0, 1, 2, 3, 6, 7, 8, 9, 10, 11, 12, 13, 15, 18, 19, 22, 23] {
            roundtrip(&layout, i);
        }
        for i in [4, 5, 14, 16, 17, 20, 21, 24] {
            assert_eq!(layout.caret(i), None, "{i}");
        }
        let h = layout.caret(0).unwrap().height;
        assert_eq!(layout.caret(15).unwrap().position, [0., h]);
        assert_eq!(layout.caret(s.len()).unwrap().position, [0., h * 2.]);
        let accent = fonts.layout("e\u{301}", px, Style::Ui).unwrap();
        assert_eq!(
            accent.size(),
            fonts.layout("é", px, Style::Ui).unwrap().size()
        );
        assert_eq!(accent.glyph_count(), 1);
        let ligature = fonts.layout("ffi", px, Style::Ui).unwrap();
        assert!(ligature.glyph_count() < 3);
        for pos in 0..=3 {
            roundtrip(&ligature, pos);
        }
    }
}

#[test]
fn code_uses_fixed_cells_tab_stops_and_double_width_cjk() {
    let fonts = install(Sources::Bundled).unwrap();
    let ui = |s| fonts.layout(s, 16., Style::Ui).unwrap().size()[0];
    assert!(ui("W") > ui("i"));
    for px in [12., 15., 21., 24.] {
        let line = fonts.layout("iW\t中a\u{301}", px, Style::Code).unwrap();
        let w = line.caret(1).unwrap().position[0];
        for (pos, cells) in [(0, 0.), (1, 1.), (2, 2.), (3, 4.), (6, 6.), (9, 7.)] {
            assert!((line.caret(pos).unwrap().position[0] - w * cells).abs() < 0.01);
            roundtrip(&line, pos);
        }
        assert_eq!(line.caret(7), None);
        assert!(line.missing().is_empty());
    }
}

#[test]
fn rtl_and_mixed_text_follow_visual_order() {
    let fonts = install(Sources::Bundled).unwrap();
    for text in ["שלום", "مرحبا"] {
        let line = fonts.layout(text, 20., Style::Ui).unwrap();
        assert!(line.missing().is_empty());
        let mut prev = f32::INFINITY;
        for offset in text.char_indices().map(|(n, _)| n).chain([text.len()]) {
            roundtrip(&line, offset);
            let x = line.caret(offset).unwrap().position[0];
            assert!(x < prev);
            prev = x;
        }
    }
    let mixed = fonts.layout("ID שלום 42", 18., Style::Ui).unwrap();
    assert!(mixed.caret(3).unwrap().position[0] > mixed.caret(5).unwrap().position[0]);
    assert!(mixed.caret(0).unwrap().position[0] < mixed.caret(1).unwrap().position[0]);
    roundtrip(&mixed, 5);
}

#[test]
fn replacement_takes_one_grapheme_and_retains_its_input_range() {
    let fonts = install(Sources::Bundled).unwrap();
    let text = "x\u{10ffff}\u{301}z";
    let layout = fonts.layout(text, 16., Style::Ui).unwrap();
    assert_eq!(layout.missing(), std::slice::from_ref(&(1..7)));
    assert_eq!(layout.glyph_count(), 3);
    assert_eq!(
        layout.size(),
        fonts.layout("x�z", 16., Style::Ui).unwrap().size()
    );
    for i in [0, 1, 7, 8] {
        roundtrip(&layout, i);
    }
    assert_eq!(layout.caret(5), None);
    assert!(layout.hit([f32::NAN, 0.]).is_none());
    assert!(fonts.layout(text, f32::NAN, Style::Ui).is_err());
    assert!(fonts.layout(text, 0., Style::Ui).is_err());
    let empty = fonts.layout("", 16., Style::Ui).unwrap();
    assert_eq!(empty.hit([50., 33.]).unwrap().byte, 0);
    assert_eq!(fonts.system_queries(), 0);
}

#[test]
fn system_faces_are_lazy_and_never_needed_by_bundled_labels() {
    let fonts = install(Sources::WithSystem).unwrap();
    let text = "Window  中文  Русский  かな  한글";
    let a = fonts.layout(text, 18., Style::Ui).unwrap();
    assert!(a.missing().is_empty());
    assert_eq!(fonts.system_queries(), 0);
    let fallback = fonts.coverage(Style::Ui, "龘");
    assert!(matches!(fallback, Coverage::System | Coverage::Missing));
    assert!(fonts.system_queries() > 0);
    let b = fonts.layout(text, 18., Style::Ui).unwrap();
    assert_eq!(a.size(), b.size());
    println!(
        "system-only probe={fallback:?} queries={}",
        fonts.system_queries()
    );
}

#[test]
fn editor_font_notices_are_embedded_and_fonts_are_parseable() {
    for s in [
        "DejaVu Sans Version 2.37",
        "DejaVu Sans Mono Version 2.37",
        "Bitstream",
        "Tavmjong Bah",
        "SIL Open Font License 1.1",
        "XGC UI Fallback",
    ] {
        assert!(LICENSES.contains(s), "{s}");
    }
    assert!(Fonts::new(&[], MONO, xgc_render::UI_FALLBACK, &[]).is_err());
    assert!(Fonts::new(SANS, SANS, xgc_render::UI_FALLBACK, &[]).is_err());
}
