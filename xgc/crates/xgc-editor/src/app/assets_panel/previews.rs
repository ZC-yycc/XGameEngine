//! 只派发可见项。单个后台线程逐项读取，主线程只上传成图。刷新时切断旧结果通道。
use super::{egui, AssetEntry, AssetKind, Binding};
use crate::{app::resource_picker::geometry, resource_ops::Preview, EditorState};
use egui::{ColorImage, TextureHandle};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::mpsc::{channel, Receiver, Sender, TryRecvError},
};

enum Decoded {
    Image(ColorImage),
    Color([f32; 4]),
}

pub(super) enum Tile {
    Image(TextureHandle),
    Color([f32; 4]),
    Error(String),
}

type ResultTile = Result<Decoded, String>;
struct Worker {
    send: Sender<(AssetEntry, egui::Context)>,
    receive: Receiver<ResultTile>,
    loading: Option<String>,
}

#[derive(Default)]
pub(super) struct Previews {
    cache: HashMap<String, (u64, Tile)>,
    worker: Option<Worker>,
    frame: u64,
    deadline: Option<std::time::Instant>,
}

fn decode(root: &Path, asset: &AssetEntry) -> ResultTile {
    let path = &asset.path;
    let slot = match asset.kind {
        AssetKind::Model => Binding::Model,
        AssetKind::Material => Binding::Material,
        _ => return Err("Unsupported preview type".into()),
    };
    let preview = EditorState::read_preview(root, slot, path).map_err(|reason| {
        if reason.starts_with("Missing or unreadable") || reason.starts_with("Select a readable") {
            reason
        } else if slot == Binding::Model {
            "Cannot load the mesh. Check triangle data and referenced files, then refresh.".into()
        } else {
            "Cannot read this material. Check its RON fields, then refresh.".into()
        }
    })?;
    match preview {
        Preview::Model(mesh) => Ok(Decoded::Image(geometry::thumbnail(&mesh))),
        Preview::Material(m) => Ok(Decoded::Color(m.base_color)),
        _ => Err("Unexpected preview type".into()),
    }
}

impl Worker {
    fn start(root: PathBuf) -> std::io::Result<Self> {
        let (send, jobs) = channel::<(AssetEntry, egui::Context)>();
        let (done, receive) = channel();
        std::thread::Builder::new()
            .name("xgc-asset-preview".into())
            .spawn(move || {
                while let Ok((entry, ctx)) = jobs.recv() {
                    let result =
                        std::panic::catch_unwind(|| decode(&root, &entry)).unwrap_or_else(|_| {
                            Err("The preview decoder failed. Check the file and refresh.".into())
                        });
                    if done.send(result).is_err() {
                        break;
                    }
                    ctx.request_repaint();
                }
            })?;
        Ok(Self {
            send,
            receive,
            loading: None,
        })
    }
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
            Ok(Decoded::Image(image)) => {
                Tile::Image(ctx.load_texture(path, image, egui::TextureOptions::LINEAR))
            }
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
        let Some(worker) = &mut self.worker else {
            return;
        };
        let Some(path) = worker.loading.take() else {
            return;
        };
        let tile = match worker.receive.try_recv() {
            Ok(result) => Self::upload(ctx, &path, result),
            Err(TryRecvError::Empty) => {
                worker.loading = Some(path);
                return;
            }
            Err(TryRecvError::Disconnected) => {
                self.worker = None;
                Tile::Error("Preview worker stopped. Refresh to retry.".into())
            }
        };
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
            self.worker = Worker::start(root.to_owned()).ok();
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
        if worker.loading.is_none() {
            if worker.send.send((asset.clone(), ctx.clone())).is_err() {
                self.worker = None;
                return Some(
                    &vacant
                        .insert((
                            self.frame,
                            Tile::Error("Preview worker stopped. Refresh to retry.".into()),
                        ))
                        .1,
                );
            }
            if let Some(end) = self.deadline {
                let timeout = end.saturating_duration_since(std::time::Instant::now());
                if let Ok(result) = worker.receive.recv_timeout(timeout) {
                    let tile = Self::upload(ctx, &asset.path, result);
                    return Some(&vacant.insert((self.frame, tile)).1);
                }
            }
            worker.loading = Some(asset.path.clone());
        }
        None
    }
}
