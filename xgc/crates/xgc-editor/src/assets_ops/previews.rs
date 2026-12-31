//! 缩略图只解码可见项。每个工程的请求和结果使用一对独立通道，刷新后旧结果无人接收。
use super::geometry;
use crate::{
    resource_ops::{Binding, Preview},
    AssetEntry, AssetKind, EditorState,
};
use std::{
    path::{Path, PathBuf},
    sync::mpsc::{channel, Receiver, Sender, TryRecvError},
    time::Instant,
};
use xgc_render::ImageData;

pub(crate) enum Decoded {
    Image(ImageData),
    Color([f32; 4]),
}

pub(crate) type ResultTile = Result<Decoded, String>;

pub(crate) struct Worker {
    send: Sender<AssetEntry>,
    receive: Receiver<ResultTile>,
    loading: Option<String>,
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
    pub(crate) fn start(root: PathBuf, wake: impl Fn() + Send + 'static) -> std::io::Result<Self> {
        let (send, jobs) = channel::<AssetEntry>();
        let (done, receive) = channel();
        std::thread::Builder::new()
            .name("xgc-asset-preview".into())
            .spawn(move || {
                while let Ok(entry) = jobs.recv() {
                    let result =
                        std::panic::catch_unwind(|| decode(&root, &entry)).unwrap_or_else(|_| {
                            Err("The preview decoder failed. Check the file and refresh.".into())
                        });
                    if done.send(result).is_err() {
                        break;
                    }
                    wake();
                }
            })?;
        Ok(Self {
            send,
            receive,
            loading: None,
        })
    }

    pub(crate) fn request(
        &mut self,
        asset: &AssetEntry,
        deadline: Option<Instant>,
    ) -> Option<ResultTile> {
        if self.loading.is_some() {
            return None;
        }
        if self.send.send(asset.clone()).is_err() {
            return Some(Err("Preview worker stopped. Refresh to retry.".into()));
        }
        if let Some(end) = deadline {
            if let Ok(result) = self
                .receive
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            {
                return Some(result);
            }
        }
        self.loading = Some(asset.path.clone());
        None
    }

    pub(crate) fn poll(&mut self) -> Option<(String, ResultTile)> {
        let path = self.loading.as_ref()?;
        let tile = match self.receive.try_recv() {
            Ok(t) => t,
            Err(TryRecvError::Empty) => return None,
            Err(TryRecvError::Disconnected) => {
                Err("Preview worker stopped. Refresh to retry.".into())
            }
        };
        let path = path.clone();
        self.loading = None;
        Some((path, tile))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;
    use std::sync::mpsc;
    use std::time::Duration;

    #[test]
    fn refresh_does_not_accept_an_old_job_for_the_same_path() {
        let temp = Scratch::new();
        let entry = AssetEntry {
            path: "Tint.mat".into(),
            kind: AssetKind::Material,
        };
        let path = temp.0.join(&entry.path);
        let write = |value| {
            std::fs::write(
                &path,
                format!("(base_color:({value},0.4,0.8,1.0),metallic:0.0,roughness:0.4)"),
            )
            .unwrap()
        };
        write("0.2");
        let (tx, rx) = mpsc::channel();
        let mut old = Worker::start(temp.0.clone(), move || {
            let _ = tx.send(());
        })
        .unwrap();
        assert!(old.request(&entry, None).is_none());
        rx.recv_timeout(Duration::from_secs(8)).unwrap();
        assert!(old.request(&entry, None).is_none());
        drop(old);
        write("0.7");
        let (tx, rx) = mpsc::channel();
        let mut current = Worker::start(temp.0.clone(), move || {
            let _ = tx.send(());
        })
        .unwrap();
        assert!(current.poll().is_none());
        assert!(current.request(&entry, None).is_none());
        rx.recv_timeout(Duration::from_secs(8)).unwrap();
        let (result_path, result) = current.poll().unwrap();
        assert_eq!(result_path, entry.path);
        let Decoded::Color(color) = result.unwrap() else {
            panic!("材质应返回色块")
        };
        assert_eq!(color, [0.7, 0.4, 0.8, 1.]);
        assert!(current.poll().is_none());
        assert!(!path.with_extension("mat.meta").exists());
    }
}
