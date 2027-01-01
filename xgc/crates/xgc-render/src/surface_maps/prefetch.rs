//! 预测只保留一批 CPU 像素。绘制时仍从实际材质表取得原文，逐字节确认后才能使用。
use super::{decode, image_size, MapImage, TextureData};
use crate::{assets::Materials, MaterialUpdateStats};
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread::{self, JoinHandle},
    time::Instant,
};
use xgc_asset::{AssetPaths, ReadAccounting};

const MAX_BYTES: u64 = 16 << 20;
const MAX_IMAGES: usize = 12;

struct Entry {
    image: MapImage,
    pixels: TextureData,
    decode_us: u64,
}

fn prepare(paths: AssetPaths, refs: Vec<String>, canceled: &AtomicBool, budget: u64) -> Vec<Entry> {
    let mut ready = Vec::new();
    let mut read = ReadAccounting::default();
    let mut rgba = 0;
    let check = || {
        if canceled.load(Ordering::Acquire) {
            Err("贴图预取已取消".into())
        } else {
            Ok(())
        }
    };
    for name in refs {
        if check().is_err() {
            break;
        }
        let limit = budget - read.bytes - rgba;
        let Ok(image) = paths.read_map_bounded(&name, limit, &mut read, check) else {
            continue;
        };
        let Ok((w, h)) = image_size(&image, 8192) else {
            continue;
        };
        let bytes = u64::from(w) * u64::from(h) * 4;
        if bytes > budget - read.bytes - rgba || check().is_err() {
            continue;
        }
        let start = Instant::now();
        if let Ok(pixels) = decode(&image) {
            rgba += bytes;
            ready.push(Entry {
                image,
                pixels,
                decode_us: start.elapsed().as_micros() as u64,
            });
        }
    }
    ready
}

struct Job {
    canceled: Arc<AtomicBool>,
    handle: JoinHandle<Vec<Entry>>,
}

#[derive(Default)]
pub(crate) struct MapPrefetch {
    names: Option<Arc<[String]>>,
    running: Option<Job>,
    ready: Vec<Entry>,
}

impl MapPrefetch {
    pub(crate) fn cancel(&mut self) {
        self.names = None;
        self.ready.clear();
        if let Some(job) = &self.running {
            job.canceled.store(true, Ordering::Release);
        }
    }

    fn collect(&mut self) {
        if self
            .running
            .as_ref()
            .is_some_and(|j| j.handle.is_finished())
        {
            let job = self.running.take().unwrap();
            let result = job.handle.join();
            if !job.canceled.load(Ordering::Acquire) {
                self.ready = result.unwrap_or_default();
            }
        }
    }

    pub(crate) fn request(
        &mut self,
        paths: &AssetPaths,
        materials: &Materials,
        names: Option<&Arc<[String]>>,
    ) -> usize {
        self.collect();
        if self
            .names
            .as_ref()
            .zip(names)
            .is_some_and(|(a, b)| Arc::ptr_eq(a, b))
        {
            return self.ready.len();
        }
        self.cancel();
        // 撤销的任务在退出前仍占预算，新的提示由下一帧重试。
        let Some(names) = names.filter(|_| self.running.is_none()) else {
            return 0;
        };
        self.names = Some(names.clone());
        let refs = materials.pending_images(names, MAX_IMAGES);
        if refs.is_empty() {
            return 0;
        }
        let paths = paths.clone();
        let canceled = Arc::new(AtomicBool::new(false));
        let flag = canceled.clone();
        if let Ok(handle) = thread::Builder::new()
            .name("xgc-map".into())
            .spawn(move || prepare(paths, refs, &flag, MAX_BYTES))
        {
            self.running = Some(Job { canceled, handle });
        }
        0
    }

    pub(crate) fn take(
        &mut self,
        image: &MapImage,
        stats: &mut MaterialUpdateStats,
    ) -> Option<TextureData> {
        self.collect();
        let n = self.ready.iter().position(|e| &e.image == image)?;
        let entry = self.ready.swap_remove(n);
        stats.prefetched_layers += 1;
        stats.prefetched_source_bytes += entry.image.bytes.len() as u64;
        stats.prefetched_decode_us += entry.decode_us;
        Some(entry.pixels)
    }
}

impl Drop for MapPrefetch {
    fn drop(&mut self) {
        self.cancel();
        if let Some(job) = self.running.take() {
            let _ = job.handle.join();
        }
    }
}
