//! 排除开发机已安装字体，验证发布到没有补充语言包的系统时仍能绘制六语。
use super::{Faces, FontAtlas};
use ab_glyph::Font;
use std::collections::BTreeSet;

#[test]
fn portable_hud_without_system_fonts() {
    static FACES: std::sync::OnceLock<Faces> = std::sync::OnceLock::new();
    let faces = FACES.get_or_init(|| {
        Faces::assemble(Vec::new(), Vec::new()).expect("没有系统字体也须绘制关卡文字")
    });
    let mut atlas = FontAtlas::with_faces(faces);
    let projects = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../projects");
    let mut chars = BTreeSet::from_iter(' '..='~');
    chars.extend("한글点击".chars());
    for project in ["Dawnline", "XGame"] {
        let text = std::fs::read_to_string(projects.join(project).join("locales.ron")).unwrap();
        chars.extend(text.chars().filter(|c| !c.is_whitespace()));
    }
    for bold in [false, true] {
        for &ch in &chars {
            let face = faces
                .find(ch, bold)
                .unwrap_or_else(|| panic!("缺少 {ch} bold={bold}"));
            if ch != ' ' {
                let glyph = atlas
                    .glyph(ch, 22., bold, |_| {})
                    .unwrap_or_else(|| panic!("无法绘制 {ch}"));
                assert!(glyph.width > 0. && glyph.height > 0., "{ch}");
            }
            assert_ne!(face.glyph_id(ch).0, 0, "{ch}");
        }
        assert!(faces.find('\u{10ffff}', bold).is_none());
    }
}
