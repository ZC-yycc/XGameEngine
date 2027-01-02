//! 刚体更新时边算盒子边分组。上帧边界只用于切任务，拼接时复核当前盒子。
use super::{Bounds, Cluster, Visibility, GROUP_SIZE};
use crate::workers::CHUNK;
use std::ops::Range;

#[derive(Default)]
pub(crate) struct Block {
    pub(crate) rows: Range<usize>,
    groups: Vec<Cluster>,
}

impl Block {
    pub(crate) fn build(&mut self, mut boxes: impl ExactSizeIterator<Item = Option<Bounds>>) {
        debug_assert_eq!(boxes.len(), self.rows.len());
        self.groups.clear();
        // 把逐行变换与依赖前一行结果的合并分开。每个任务只暂存一小段，不保留全场的盒子。
        let mut batch = [None; 128];
        for start in self.rows.clone().step_by(batch.len()) {
            let count = (self.rows.end - start).min(batch.len());
            let part = &mut batch[..count];
            for (dst, bounds) in part.iter_mut().zip(&mut boxes) {
                *dst = bounds;
            }
            // 批次边界不能截断空间组。沿用最后一组，和整列依次合并的结果相同。
            let tail = self.groups.pop();
            Cluster::append(&mut self.groups, part.iter().copied(), start as u32, tail);
            if self.groups.is_empty() {
                // 无效盒子会清空整块，但剩余行的矩阵、材质和平移仍须写完。
                boxes.for_each(drop);
                break;
            }
        }
    }
}

impl Visibility {
    pub(crate) fn moving_blocks(&mut self, count: usize, parallel: bool) -> &mut [Block] {
        let blocks = &mut self.blocks;
        if !parallel {
            blocks.resize_with(1, Block::default);
            blocks[0].rows = 0..count;
            return blocks;
        }
        blocks.resize_with(count.div_ceil(CHUNK), Block::default);
        let mut start = 0;
        for (index, block) in blocks.iter_mut().enumerate() {
            let cut = (index + 1) * CHUNK;
            // 选覆盖切点的旧组起点，最多向左移动 31 行。没有旧分组时仍能独立重建。
            let end = if cut >= count {
                count
            } else {
                let at = self.groups.partition_point(|g| g.slots.end as usize <= cut);
                self.groups.get(at).map_or(cut, |g| g.slots.start as usize)
            };
            block.rows = start..end;
            start = end;
        }
        blocks
    }

    pub(crate) fn merge_moving(&mut self, bounds: impl Fn(usize) -> Option<Bounds>) {
        self.invalidate_indices();
        let groups = &mut self.groups;
        if let [only] = self.blocks.as_mut_slice() {
            std::mem::swap(groups, &mut only.groups);
            return;
        }
        groups.clear();
        for block in &self.blocks {
            // 每块非空。遇到无效行，保留整批停用分组的约定。
            if block.groups.is_empty() {
                groups.clear();
                break;
            }
            // 只有末组有空位时才重算相邻首行的盒子。此块已成功分组，所有行均有效。
            if groups.last().is_some_and(|g| {
                g.slots.end - g.slots.start < GROUP_SIZE
                    && g.accepts(&bounds(block.rows.start).unwrap())
            }) {
                // 跨界合并会移动后面所有满组的断点。必须从上块末组继续逐行判断。
                let last = groups.pop();
                Cluster::append(
                    groups,
                    block.rows.clone().map(&bounds),
                    block.rows.start as u32,
                    last,
                );
            } else {
                groups.extend_from_slice(&block.groups);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::workers::RenderWorkers;

    fn compare(v: &mut Visibility, boxes: &[Option<Bounds>], workers: &RenderWorkers) {
        let mut sequential = Visibility::default();
        sequential.regroup(boxes.iter().copied());
        let mut written = vec![0; boxes.len()];
        for block in v.moving_blocks(boxes.len(), workers.pool_for(boxes.len()).is_some()) {
            block.build(block.rows.clone().map(|i| {
                written[i] += 1;
                boxes[i]
            }));
        }
        assert!(written.into_iter().all(|n| n == 1));
        v.merge_moving(|i| boxes[i]);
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
            (127, 23, 0),
            (128, 23, 0),
            (129, 23, 0),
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
            for index in [0, 127, 128, 129, CHUNK - 1, CHUNK, n - 1]
                .into_iter()
                .filter(|&i| i < n)
            {
                let valid = boxes[index].take();
                compare(&mut view, &boxes, &renderer.workers);
                assert!(view.groups.is_empty());
                boxes[index] = valid;
                compare(&mut view, &boxes, &renderer.workers);
            }
        }
    }
}
