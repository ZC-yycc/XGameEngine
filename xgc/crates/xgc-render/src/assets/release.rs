//! 只移交大贴图最后一个 CPU 缓冲。缓存记账、固定集合和 GPU 淘汰均由渲染线程当帧处理。
//! 实窗 S5 的超时淘汰帧里，CPU 释放中位 3.832 ms，GPU 释放仅 0.049 ms。

use crate::texture_data::TextureData;
use std::sync::{mpsc, Arc};
use std::thread::{self, JoinHandle};

#[derive(Default)]
pub(super) struct TextureRelease {
    sender: Option<mpsc::SyncSender<Vec<u8>>>,
    worker: Option<JoinHandle<()>>,
}

impl TextureRelease {
    pub(super) fn discard(&mut self, texture: Option<Arc<TextureData>>, budget: usize) {
        let Some(texture) = texture.and_then(Arc::into_inner) else {
            return;
        };
        let pixels = texture.rgba;
        // 小贴图直接释放。最多额外挂住缓存预算的 1/32，且不超过一张 2048² RGBA8。
        // 用实际容量约束，避免短切片或超大模型绕过上限。
        if !(1 << 20..=(budget / 32).min(16 << 20)).contains(&pixels.capacity()) {
            return;
        }
        if let Some(sender) = &self.sender {
            // 零容量通道。线程正忙或已退出时在这里释放，绝不让待释放数据排队。
            let _ = sender.try_send(pixels);
            return;
        }
        let (sender, receiver) = mpsc::sync_channel(0);
        self.sender = Some(sender);
        // 首块缓冲随线程启动移交。启动失败会释放闭包，后续 try_send 也会立即返回。
        self.worker = thread::Builder::new()
            .name("xgc-texture-release".into())
            .spawn(move || {
                drop(pixels);
                for pixels in receiver {
                    drop(pixels);
                }
            })
            .ok();
    }
}

impl Drop for TextureRelease {
    fn drop(&mut self) {
        self.sender.take();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

#[test]
fn eviction_hands_off_only_the_unique_texture_and_removes_the_model_immediately() {
    use super::{mesh_footprint_bytes, CachedMesh, Mesh, MeshCache, MODEL_CACHE_BUDGET_BYTES};
    use std::sync::{mpsc, Arc};

    // 用一格已知容量截住移交的缓冲，避免依赖后台线程的唤醒时机。
    let (tx, rx) = mpsc::sync_channel(1);
    let mut cache = MeshCache::new(".");
    cache.release.sender = Some(tx);
    cache.begin_frame();
    let mut evict = |model: &str, texture: Arc<TextureData>, by_distance: bool| {
        let mut mesh = Mesh::fullscreen_triangle();
        mesh.texture = Some(texture);
        let bytes = mesh_footprint_bytes(&mesh);
        // 用逻辑占位模拟缓存已满，不为测试分配半 GiB。
        let resident = CachedMesh {
            mesh: Mesh::fullscreen_triangle(),
            bounds: Default::default(),
            bytes: MODEL_CACHE_BUDGET_BYTES,
            last_used: 1,
            last_frame: 1,
        };
        cache.meshes.insert("keep".into(), resident);
        cache.meshes.insert(
            model.into(),
            CachedMesh {
                mesh,
                bounds: Default::default(),
                bytes,
                last_used: 0,
                last_frame: 0,
            },
        );
        cache.bytes = cache.budget_bytes + bytes;
        if by_distance {
            cache.evict_over_budget_with(Some("keep"), 1, |_| 0.0);
        } else {
            cache.evict_over_budget(Some("keep"));
        }
        assert!(!cache.contains(model));
        assert_eq!(cache.bytes(), cache.budget_bytes());
        assert_eq!(cache.drain_evicted(), [model]);
    };
    let make = || Arc::new(TextureData::from_rgba(1024, 1024, vec![7; 4 << 20]));
    let shared = make();
    evict("shared", Arc::clone(&shared), true);
    assert_eq!(Arc::strong_count(&shared), 1);
    assert!(rx.try_recv().is_err());
    let ptr = shared.rgba.as_ptr();
    evict("unique", shared, true);
    evict("full", make(), false);
    let released = rx.try_recv().expect("渲染线程仍在同步释放独占大贴图");
    assert_eq!(released.as_ptr(), ptr);
    assert!(rx.try_recv().is_err());
    evict("lru", make(), false);
    assert_eq!(rx.try_recv().unwrap().len(), 4 << 20);
}

#[test]
fn small_or_over_budget_textures_do_not_start_a_worker() {
    let mut release = TextureRelease::default();
    release.discard(Some(TextureData::white()), 512 << 20);
    let make = || Arc::new(TextureData::from_rgba(512, 512, vec![0; 1 << 20]));
    release.discard(Some(make()), 16 << 20);
    assert!(release.sender.is_none());
    release.discard(Some(make()), 32 << 20);
    assert!(release.worker.is_some());
    // sender 必须先关闭，否则 join 会一直等下一条消息。
    drop(release);
}
