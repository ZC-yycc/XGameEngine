//! 只有显示端持有纹理和窗口句柄。
use super::{egui, AssetEntry, AssetKind, FIELD};
use crate::assets_ops::previews::{Decoded, ResultTile, Worker};
use egui::{ColorImage, TextureHandle};
use std::{collections::HashMap, path::Path};

pub(in crate::app) fn mesh_image(image: &xgc_render::ImageData) -> ColorImage {
    ColorImage {
        size: [image.width as usize, image.height as usize],
        pixels: image
            .rgba
            .iter()
            .map(|&[r, g, b, a]| {
                if a == 0 {
                    FIELD
                } else {
                    egui::Color32::from_rgb(r, g, b)
                }
            })
            .collect(),
    }
}

pub(super) enum Tile {
    Image(TextureHandle),
    Color([f32; 4]),
    Error(String),
}

#[derive(Default)]
pub(super) struct Previews {
    cache: HashMap<String, (u64, Tile)>,
    worker: Option<Worker>,
    frame: u64,
    deadline: Option<std::time::Instant>,
}

impl Previews {
    pub(super) fn new(capture: bool) -> Self {
        // 离屏截图只有一次布局机会，全部可见项共用一个期限。交互帧始终只轮询。
        Self {
            deadline: capture
                .then(|| std::time::Instant::now() + std::time::Duration::from_secs(3)),
            ..Default::default()
        }
    }

    fn upload(ctx: &egui::Context, path: &str, result: ResultTile) -> Tile {
        match result {
            Ok(Decoded::Image(image)) => Tile::Image(ctx.load_texture(
                path,
                mesh_image(&image),
                egui::TextureOptions::LINEAR,
            )),
            Ok(Decoded::Color(rgba)) => Tile::Color(rgba),
            Err(reason) => Tile::Error(reason),
        }
    }

    pub(super) fn poll(&mut self, ctx: &egui::Context) {
        self.frame = self.frame.wrapping_add(1);
        // 至少保留当前整屏。非可见项按最近显示的帧号淘汰，滚动不会积累整库纹理。
        if self.cache.len() > 96 {
            let last = self.frame.wrapping_sub(1);
            self.cache.retain(|_, (shown, _)| *shown == last);
        }
        let Some((path, result)) = self.worker.as_mut().and_then(Worker::poll) else {
            return;
        };
        let tile = Self::upload(ctx, &path, result);
        self.cache.insert(path, (self.frame, tile));
    }

    pub(super) fn visible(
        &mut self,
        ctx: &egui::Context,
        root: &Path,
        asset: &AssetEntry,
    ) -> Option<&Tile> {
        if !matches!(asset.kind, AssetKind::Model | AssetKind::Material) {
            return None;
        }
        use std::collections::hash_map::Entry;
        let vacant = match self.cache.entry(asset.path.clone()) {
            Entry::Occupied(entry) => {
                let (shown, tile) = entry.into_mut();
                *shown = self.frame;
                return Some(tile);
            }
            Entry::Vacant(entry) => entry,
        };
        if self.worker.is_none() {
            let repaint = ctx.clone();
            self.worker = Worker::start(root.to_owned(), move || repaint.request_repaint()).ok();
        }
        let Some(worker) = &mut self.worker else {
            return Some(
                &vacant
                    .insert((
                        self.frame,
                        Tile::Error("Cannot start the preview worker. Refresh to retry.".into()),
                    ))
                    .1,
            );
        };
        let result = worker.request(asset, self.deadline)?;
        let tile = Self::upload(ctx, &asset.path, result);
        Some(&vacant.insert((self.frame, tile)).1)
    }
}
