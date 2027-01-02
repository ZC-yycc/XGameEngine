//! 刚体每帧重算分组。上帧边界只用于划分并行任务，拼接时按当前盒子复核。
use super::{Bounds, Cluster, Visibility};
use crate::workers::{RenderWorkers, CHUNK};
use rayon::prelude::*;
use std::ops::Range;

#[derive(Default)]
pub(super) struct Block {
    rows: Range<usize>,
    groups: Vec<Cluster>,
}

impl Visibility {
    pub(crate) fn regroup_moving(&mut self, boxes: &[Option<Bounds>], workers: &RenderWorkers) {
        let Some(pool) = workers.pool_for(boxes.len()) else {
            self.regroup(boxes.iter().copied());
            return;
        };
        let groups = &mut self.groups;
        let blocks = &mut self.blocks;
        blocks.resize_with(boxes.len().div_ceil(CHUNK), Block::default);
        let mut start = 0;
        for (index, block) in blocks.iter_mut().enumerate() {
            let cut = (index + 1) * CHUNK;
            // 选覆盖切点的旧组起点，最多向左移动 31 行。没有旧分组时仍能独立重建。
            let end = if cut >= boxes.len() {
                boxes.len()
            } else {
                let at = groups.partition_point(|g| g.slots.end as usize <= cut);
                groups.get(at).map_or(cut, |g| g.slots.start as usize)
            };
            block.rows = start..end;
            start = end;
        }
        pool.install(|| {
            blocks.par_iter_mut().for_each(|block| {
                workers.mark();
                block.groups.clear();
                Cluster::append(
                    &mut block.groups,
                    boxes[block.rows.clone()].iter().copied(),
                    block.rows.start as u32,
                    None,
                );
            });
        });
        groups.clear();
        for block in blocks {
            // 每块非空。遇到无效行，保留整批停用分组的约定。
            if block.groups.is_empty() {
                groups.clear();
                break;
            }
            let first = boxes[block.rows.start].as_ref().unwrap();
            if groups.last().is_some_and(|g| g.accepts(first)) {
                // 跨界合并会移动后面所有满组的断点。必须从上块末组继续逐行判断。
                let last = groups.pop();
                Cluster::append(
                    groups,
                    boxes[block.rows.clone()].iter().copied(),
                    block.rows.start as u32,
                    last,
                );
            } else {
                groups.extend_from_slice(&block.groups);
            }
        }
        self.invalidate_indices();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn compare(v: &mut Visibility, boxes: &[Option<Bounds>], workers: &RenderWorkers) {
        let mut sequential = Visibility::default();
        sequential.regroup(boxes.iter().copied());
        v.regroup_moving(boxes, workers);
        assert_eq!(v.groups.len(), sequential.groups.len());
        for (a, b) in v.groups.iter().zip(&sequential.groups) {
            assert_eq!(a.slots, b.slots);
            assert_eq!(
                a.bounds.min.map(f32::to_bits),
                b.bounds.min.map(f32::to_bits)
            );
            assert_eq!(
                a.bounds.max.map(f32::to_bits),
                b.bounds.max.map(f32::to_bits)
            );
        }
    }

    #[test]
    fn moving_boundaries_and_invalid_rows_match_sequential_groups() {
        let mut renderer = crate::Renderer::new(crate::MeshCache::new("."));
        renderer.set_parallel_threads(4).unwrap();
        let mut view = Visibility::default();
        for (n, row_width, offset) in [
            (8191, 513, 0),
            (8192, 8192, 0),
            (8217, 1, 0),
            (17301, 561, 7),
            (17301, 17301, 0),
            (17301, 561, 0),
            (17301, 561, 1),
            (17301, 561, 1),
            (10000, 997, 17),
        ] {
            let mut boxes: Vec<_> = (0..n)
                .map(|i| {
                    let x = ((i + offset) % row_width) as f32;
                    let y = ((i + offset) / row_width) as f32;
                    let z = if i % 2 == 0 { 0.0 } else { -0.0 };
                    Some(Bounds {
                        min: [x, y * 128., z],
                        max: [x + 1., y * 128. + 1., z],
                    })
                })
                .collect();
            compare(&mut view, &boxes, &renderer.workers);
            // 填平原来的间隙，让本帧跨过旧切点，后面的整组也必须跟着移动。
            for (i, b) in boxes.iter_mut().enumerate() {
                let x = i as f32;
                *b = Some(Bounds {
                    min: [x, 0., 0.],
                    max: [x + 1., 1., 1.],
                });
            }
            compare(&mut view, &boxes, &renderer.workers);
            for index in [0, CHUNK - 1, CHUNK, n - 1] {
                let valid = boxes[index].take();
                compare(&mut view, &boxes, &renderer.workers);
                assert!(view.groups.is_empty());
                boxes[index] = valid;
                compare(&mut view, &boxes, &renderer.workers);
            }
        }
    }
}
