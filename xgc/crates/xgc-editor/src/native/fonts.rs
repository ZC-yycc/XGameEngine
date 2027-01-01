//! 编辑器安装自己的字面。仅字节和系统候选来源与游戏渲染共享。
use std::sync::OnceLock;
use xgc_ui::text::{Fonts, LoadFont};

const SANS: &[u8] = include_bytes!("../../fonts/DejaVuSans.ttf");
const MONO: &[u8] = include_bytes!("../../fonts/DejaVuSansMono.ttf");
pub const LICENSES: &str = concat!(
    include_str!("../../fonts/DejaVu-LICENSE.txt"),
    "\n",
    include_str!("../../../xgc-render/fonts/OFL.txt")
);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sources {
    Bundled,
    WithSystem,
}

fn cjk() -> Option<&'static [u8]> {
    static BYTES: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    BYTES
        .get_or_init(xgc_render::load_system_cjk_font)
        .as_deref()
}

fn korean() -> Option<&'static [u8]> {
    static BYTES: OnceLock<Option<Vec<u8>>> = OnceLock::new();
    BYTES
        .get_or_init(xgc_render::load_system_korean_font)
        .as_deref()
}

pub fn install(sources: Sources) -> Result<Fonts, String> {
    let loaders: &[LoadFont] = match sources {
        Sources::Bundled => &[],
        Sources::WithSystem => &[cjk, korean],
    };
    Fonts::new(SANS, MONO, xgc_render::UI_FALLBACK, loaders)
}

#[cfg(test)]
mod tests;
