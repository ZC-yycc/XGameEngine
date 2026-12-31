//! 缩略图按当前扫描内的文件下标缓存。刷新或切工程时随浏览器丢弃旧通道，筛选与滚动不改变文件身份。
use super::geometry;
use crate::{
    resource_ops::{Binding, Preview},
    AssetEntry, AssetKind, EditorState,
};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::{
        mpsc::{channel, Receiver, RecvTimeoutError, Sender, TryRecvError},
        Arc,
    },
    time::{Duration, Instant},
};
use xgc_render::ImageData;

pub enum Decoded {
    Image(ImageData),
    Color([f32; 4]),
}

pub type ResultTile = Result<Decoded, String>;

type Wake = Arc<dyn Fn() + Send + Sync>;

/// 交互时只轮询，读完后通知窗口。一次截图复用同一个期限，超时项继续显示类型图标。
pub struct Pass {
    deadline: Option<Instant>,
    wake: Option<Wake>,
}

impl Pass {
    pub fn interactive(wake: impl Fn() + Send + Sync + 'static) -> Self {
        Self {
            deadline: None,
            wake: Some(Arc::new(wake)),
        }
    }

    pub fn capture() -> Self {
        Self {
            deadline: Some(Instant::now() + Duration::from_secs(3)),
            wake: None,
        }
    }

    fn expired(&self) -> bool {
        self.deadline.is_some_and(|end| Instant::now() >= end)
    }
}

struct Job {
    file: AssetEntry,
    wake: Option<Wake>,
}

struct Worker {
    send: Sender<Job>,
    receive: Receiver<ResultTile>,
    loading: Option<usize>,
}

#[derive(Default)]
pub(super) struct Cache {
    worker: Option<Worker>,
    tiles: HashMap<usize, ResultTile>,
}

const STOPPED: &str = "Preview worker stopped. Refresh to retry.";
const CACHE_LIMIT: usize = 96;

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
        let (send, jobs) = channel::<Job>();
        let (done, receive) = channel();
        std::thread::Builder::new()
            .name("xgc-asset-preview".into())
            .spawn(move || {
                while let Ok(job) = jobs.recv() {
                    let result = std::panic::catch_unwind(|| decode(&root, &job.file))
                        .unwrap_or_else(|_| {
                            Err("The preview decoder failed. Check the file and refresh.".into())
                        });
                    if done.send(result).is_err() {
                        break;
                    }
                    if let Some(wake) = job.wake {
                        wake();
                    }
                }
            })?;
        Ok(Self {
            send,
            receive,
            loading: None,
        })
    }
}

impl Cache {
    pub(super) fn get(&self, index: usize) -> Option<&ResultTile> {
        self.tiles.get(&index)
    }

    // 一个清单至多有一个在途任务。必须先收完它，才能把通道用于另一行。
    fn finish(&mut self, deadline: Option<Instant>) -> bool {
        let Some(worker) = &mut self.worker else {
            return true;
        };
        let Some(index) = worker.loading else {
            return true;
        };
        let result = if let Some(end) = deadline {
            match worker
                .receive
                .recv_timeout(end.saturating_duration_since(Instant::now()))
            {
                Ok(tile) => Some(tile),
                Err(RecvTimeoutError::Timeout) => return false,
                Err(RecvTimeoutError::Disconnected) => None,
            }
        } else {
            match worker.receive.try_recv() {
                Ok(tile) => Some(tile),
                Err(TryRecvError::Empty) => return false,
                Err(TryRecvError::Disconnected) => None,
            }
        };
        worker.loading = None;
        let tile = result.unwrap_or_else(|| {
            self.worker = None;
            Err(STOPPED.into())
        });
        self.tiles.insert(index, tile);
        true
    }

    pub(super) fn prepare(
        &mut self,
        root: &Path,
        files: &[AssetEntry],
        rows: &[usize],
        pass: &Pass,
    ) {
        self.finish(None);
        for &index in rows {
            let file = &files[index];
            if !matches!(file.kind, AssetKind::Model | AssetKind::Material)
                || self.tiles.contains_key(&index)
            {
                continue;
            }
            // 同一窗口在交互帧之后请求截图时，可能已有一项刚完成或仍在解码。
            if !self.finish(pass.deadline) {
                break;
            }
            if self.tiles.contains_key(&index) {
                continue;
            }
            if pass.expired() {
                break;
            }
            if self.worker.is_none() {
                self.worker = Worker::start(root.to_owned()).ok();
            }
            let Some(worker) = &mut self.worker else {
                self.tiles.insert(
                    index,
                    Err("Cannot start the preview worker. Refresh to retry.".into()),
                );
                break;
            };
            if pass.expired() {
                break;
            }
            let job = Job {
                file: file.clone(),
                wake: pass.wake.clone(),
            };
            if worker.send.send(job).is_err() {
                self.worker = None;
                self.tiles.insert(index, Err(STOPPED.into()));
                break;
            }
            worker.loading = Some(index);
            if pass.deadline.is_none() {
                break;
            }
            if !self.finish(pass.deadline) {
                // 截图任务没有窗口唤醒回调，不能让下一帧交互等它通知。
                self.worker = None;
                break;
            }
        }
        // 一屏本身可能超过上限。可见行保持文件顺序，超限后只淘汰屏外项。
        if self.tiles.len() > CACHE_LIMIT {
            self.tiles
                .retain(|index, _| rows.binary_search(index).is_ok());
        }
    }
}

#[cfg(test)]
mod capture;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scratch::Scratch;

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
        let files = [entry];
        let (tx, rx) = channel();
        let notify = Pass::interactive(move || tx.send(()).unwrap());
        write("0.2");
        let mut old = Cache::default();
        old.prepare(&temp.0, &files, &[0], &notify);
        rx.recv_timeout(Duration::from_secs(8)).unwrap();
        assert!(old.get(0).is_none());
        drop(old);
        write("0.7");
        let mut current = Cache::default();
        assert!(current.get(0).is_none());
        current.prepare(&temp.0, &files, &[0], &notify);
        rx.recv_timeout(Duration::from_secs(8)).unwrap();
        current.prepare(&temp.0, &files, &[0], &notify);
        let Decoded::Color(color) = current.get(0).unwrap().as_ref().unwrap() else {
            panic!("材质应返回色块")
        };
        assert_eq!(*color, [0.7, 0.4, 0.8, 1.]);
        assert!(current.worker.as_ref().unwrap().loading.is_none());
        assert!(!path.with_extension("mat.meta").exists());
    }
}
