//! 批量导入只并行读盘与解码。消费方按原顺序取件，首次报错、缓存时钟、
//! 帧内固定和预算淘汰都由调用线程决定。独立于 GPU 预取，不在工作线程上传。

use super::{read_model, Mesh, MeshCache, MeshError};
use std::collections::HashSet;
use std::sync::mpsc::{sync_channel, Receiver};

const WORKERS: usize = 4;

pub(crate) struct Batch<'a> {
    pub(crate) cache: &'a mut MeshCache,
    models: &'a [String],
    next: usize,
    lanes: Vec<Receiver<Result<Option<Mesh>, MeshError>>>,
}

impl MeshCache {
    /// 仅收集未驻留的独立外部模型，保留第一次访问顺序。列表另持名字，
    /// 因为消费时会原地修改绘制项。重复实例不逐项复制路径。
    pub(crate) fn pending_models<'a>(&self, models: impl Iterator<Item = &'a str>) -> Vec<String> {
        let mut seen = HashSet::new();
        let mut previous = None;
        let mut pending = Vec::new();
        for model in models {
            if previous == Some(model) {
                continue;
            }
            previous = Some(model);
            if !model.starts_with("builtin://") && !self.contains(model) && seen.insert(model) {
                pending.push(model.to_owned());
            }
        }
        pending
    }

    pub(crate) fn import_ordered<R>(
        &mut self,
        models: &[String],
        visit: impl FnOnce(&mut Batch<'_>) -> R,
    ) -> R {
        let mut batch = Batch {
            cache: self,
            models,
            next: 0,
            lanes: Vec::new(),
        };
        if models.len() < 2 {
            return visit(&mut batch);
        }
        let assets = batch.cache.assets();
        let n = models.len().min(WORKERS);
        std::thread::scope(move |scope| {
            for i in 0..n {
                // 每个线程只持一份待交付结果。提前返回时先释放接收端，工作线程
                // 随即退出，不能在等待 join 的同时还握着它们等待的接收端。
                let (tx, rx) = sync_channel(0);
                let assets = assets.clone();
                let worker = std::thread::Builder::new()
                    .name(format!("xgc-import-{i}"))
                    .spawn_scoped(scope, move || {
                        for model in models[i..].iter().step_by(n) {
                            if tx.send(read_model(&assets, model)).is_err() {
                                break;
                            }
                        }
                    });
                if worker.is_err() {
                    // 线程资源耗尽仍能按原来顺序完成导入。未提交过任何结果，先关闭所有交接通道。
                    batch.lanes.clear();
                    break;
                }
                batch.lanes.push(rx);
            }
            visit(&mut batch)
        })
    }
}

impl Batch<'_> {
    pub(crate) fn get(&mut self, model: &str) -> Result<Option<&Mesh>, MeshError> {
        // 预先命中的项可能刚被前面的导入淘汰，仍须走正常读取路径。
        if self.lanes.is_empty() || self.models.get(self.next).is_none_or(|name| name != model) {
            return self.cache.get(model);
        }
        let lane = self.next % self.lanes.len();
        self.next += 1;
        let loaded = self.lanes[lane].recv().expect("模型导入线程提前退出")?;
        Ok(loaded.and_then(|mesh| self.cache.install(model, mesh)))
    }
}
