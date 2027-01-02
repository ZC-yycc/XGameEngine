//! 明确请求截图时才读回像素。只读快照不读个人布局，也不恢复工程事务。
#[cfg(test)]
mod camera;
#[cfg(test)]
mod game_display;
#[cfg(test)]
mod game_input;
#[cfg(test)]
mod history;
#[cfg(test)]
mod play;
use super::*;
use std::path::{Component, Path};

fn destination(path: &Path, state: &EditorState) -> Result<PathBuf, String> {
    let invalid = "Choose a PNG file outside the project.";
    let name = path.file_name().ok_or(invalid)?;
    if !path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
        || name.to_string_lossy().contains(':')
    {
        return Err(invalid.into());
    }
    let mut parent = std::path::absolute(path).map_err(|_| invalid)?;
    parent.pop();
    let mut tail = Vec::new();
    // 在建目录之前核对实际父路径，包含通过目录链接指回项目的情况。
    while !parent.try_exists().map_err(|_| invalid)? {
        let Some(Component::Normal(part)) = parent.components().next_back() else {
            return Err(invalid.into());
        };
        tail.push(part.to_owned());
        parent.pop();
    }
    let mut dir = parent.canonicalize().map_err(|_| invalid)?;
    if !dir.is_dir()
        || dir
            .ancestors()
            .any(|p| p.join("project.xgc").exists() || p.join("project.xgc.in").exists())
    {
        return Err(invalid.into());
    }
    if let Some(root) = state.project_root() {
        if dir.starts_with(root.canonicalize().map_err(|_| invalid)?) {
            return Err(invalid.into());
        }
    }
    dir.extend(tail.into_iter().rev());
    let result = dir.join(name);
    if result.is_symlink()
        || result.is_dir()
        || state
            .path()
            .is_some_and(|p| p.canonicalize().ok().as_ref() == Some(&result))
    {
        return Err(invalid.into());
    }
    Ok(result)
}

pub fn shot(path: Option<PathBuf>, size: [u32; 2], output: &Path) -> Result<(), String> {
    let state = match path {
        Some(path) => EditorState::open_snapshot(path)?,
        None => EditorState::demo(),
    };
    let file = destination(output, &state)?;
    let [width, height] = size;
    if width
        .checked_mul(height)
        .and_then(|n| n.checked_mul(4))
        .is_none_or(|bytes| bytes == 0)
    {
        return Err("Choose a smaller positive image size.".into());
    }
    let gpu =
        GpuContext::headless().map_err(|e| format!("Could not create the graphics device. {e}"))?;
    let limits = gpu.device().limits();
    if size
        .iter()
        .any(|n| *n == 0 || *n > limits.max_texture_dimension_2d)
        || u64::from(width).next_multiple_of(64) * 4 * u64::from(height) > limits.max_buffer_size
    {
        return Err("Image exceeds the device limits. Choose a smaller size.".into());
    }
    let fonts = fonts::install(fonts::Sources::WithSystem)?;
    let rgba = Snapshot::new(state, gpu, &fonts, size)?.rgba()?;
    let mut bytes = Vec::new();
    let mut encoder = png::Encoder::new(&mut bytes, width, height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header().map_err(|e| e.to_string())?;
    writer.write_image_data(&rgba).map_err(|e| e.to_string())?;
    writer.finish().map_err(|e| e.to_string())?;
    xgc_store::write_atomic(&file, &bytes)
        .map_err(|_| "Cannot write the screenshot. Check the output folder.".into())
}

/// 仅用于显式截图。保留正式文档、面板和纹理，取证时可在同一场景上重绘。
pub(super) struct Snapshot<'a> {
    pub(super) doc: Document<'static>,
    fonts: &'a Fonts,
    tree: Tree,
    bar: Bar,
    dock: Dock,
    workspace: Workspace<Panel>,
    painter: Painter,
    controls: ControlPainter<'a>,
}

impl<'a> Snapshot<'a> {
    pub(super) fn new(
        state: EditorState,
        gpu: GpuContext,
        fonts: &'a Fonts,
        size: [u32; 2],
    ) -> Result<Self, String> {
        let mut tree = Tree::new();
        let mut bar = Bar::mount(&mut tree, &state, None)?;
        let root = tree.root();
        let mut dock = Dock::mount(&mut tree, root, MAIN)?;
        bar.footer(&mut tree)?;
        let mut workspace = Workspace::new(|_, _| Panel::default());
        let mut measure = |s: &str, h| fonts.measure(s, h);
        tree.layout(size, 1., Default::default(), &mut measure)?;
        dock.sync(&mut tree, &mut workspace, &mut measure, |_, _| true)?;
        let doc = Document::new(state, gpu, NativePluginTrust::default())?;
        let painter = Painter::new(doc.gpu.device());

        Ok(Self {
            doc,
            fonts,
            tree,
            bar,
            dock,
            workspace,
            painter,
            controls: ControlPainter::new(fonts),
        })
    }

    pub(super) fn rgba(&mut self) -> Result<Vec<u8>, String> {
        self.doc.prepare(
            &mut self.tree,
            &self.dock,
            &mut self.workspace,
            self.fonts,
            Some(&mut self.bar),
            &self.painter,
        )?;
        let list = self.doc.draw(
            &mut self.controls,
            &mut self.tree,
            &self.dock,
            &self.workspace,
            Some(&self.bar),
            &self.painter,
        )?;
        let (rgba, _) = native::capture(&self.doc.gpu, &mut self.painter, &list)?;
        Ok(rgba)
    }

    #[cfg(test)]
    pub(super) fn scene_area(&self) -> xgc_ui::layout::Pixels {
        let scene = self
            .workspace
            .registered()
            .find(|id| id.kind() == Kind::Scene)
            .unwrap();
        let body = self.dock.body(scene).unwrap();
        self.tree.geometry(body).unwrap().visible
    }
}
