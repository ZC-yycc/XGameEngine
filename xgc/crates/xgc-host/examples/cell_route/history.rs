//! 在行驶路线外实际修改并卸载原生单元。计时段只让一个可见网格随相机跨区。
use super::*;
use xgc_base::EntityKey;

pub(super) fn route() -> Vec<[i32; 2]> {
    let mut path = vec![[192, 192]];
    for _ in 0..3 {
        path.extend((193..=1856).map(|x| [x, 192]));
        path.extend((192..1856).rev().map(|x| [x, 192]));
    }
    path
}

fn visit(stream: &mut CellStream, sim: &mut Simulation, target: WorldCell) {
    stream.request(target, [target]).unwrap();
    stream.wait_ready().unwrap();
    stream.try_commit(sim).unwrap().unwrap();
}

pub(super) struct Drive {
    first: WorldCell,
    actor: EntityId,
    handle: Option<EntityKey>,
    edits: usize,
    changed: Vec<(WorldCell, u64, Vec<Option<f32>>)>,
}

impl Drive {
    pub fn seed(
        count: usize,
        entries: &[Entry],
        sim: &mut Simulation,
        stream: &mut CellStream,
    ) -> Self {
        assert!(matches!(count, 0 | 1 | 10000));
        let first = cell([192, 192]);
        let home = entries.iter().find(|e| e.cell == first).unwrap();
        let mut changed = Vec::new();
        let mut edits = 0;
        for e in entries.iter().rev() {
            if edits == count {
                break;
            }
            assert!(e.cell.z > first.z + 1);
            visit(stream, sim, e.cell);
            let w = sim.world_mut();
            let mut expected = Vec::new();
            for raw in e.first + 1..e.first + COUNT {
                if edits == count {
                    break;
                }
                let k = w.key(EntityId::from_raw(raw)).unwrap();
                edits += 1;
                if edits % 4 == 0 {
                    assert!(w.despawn(k));
                    expected.push(None);
                } else {
                    let local = w.get_mut::<Transform>(k).unwrap();
                    local.position[1] += 0.5;
                    expected.push(Some(local.position[1]));
                }
            }
            changed.push((e.cell, e.first, expected));
        }
        assert_eq!(edits, count);
        Self {
            first,
            actor: EntityId::from_raw(home.first + 1),
            handle: None,
            edits,
            changed,
        }
    }

    pub fn drive(&mut self, w: &mut World, x: i32) {
        let k = *self
            .handle
            .get_or_insert_with(|| w.key(self.actor).unwrap());
        let dx = (w.origin().x - HOME.x) * 128;
        let local = w.get_mut::<Transform>(k).unwrap();
        local.position = [(x - dx) as f32 + 0.25, 1., 64.25];
        local.scale = [1.8, 1., 4.2];
    }

    pub fn check(&self, w: &World, point: [f32; 3], live: &BTreeSet<WorldCell>) -> usize {
        let k = self.handle.unwrap();
        assert_eq!(w.key(self.actor), Some(k));
        let t = w.get::<Transform>(k).unwrap();
        assert_eq!(t.position, [point[0], 1., point[2]]);
        usize::from(!live.contains(&self.first))
    }

    pub fn verify(self, stream: &mut CellStream, sim: &mut Simulation) -> serde_json::Value {
        stream.request(self.first, near(self.first)).unwrap();
        stream.wait_ready().unwrap();
        stream.try_commit(sim).unwrap().unwrap();
        let start = Instant::now();
        let progress = stream.saved_progress();
        let capture = ns(start);
        assert_eq!(progress.removed.len(), self.edits / 4);
        assert_eq!(progress.changed.len(), self.edits - self.edits / 4 + 1);
        let actor = &progress.changed[0];
        assert_eq!(actor.entity.id, self.actor.raw());
        assert_eq!(actor.cell, self.first);
        assert_eq!(actor.entity.position, [64.25, 1., 64.25]);
        let bytes = serde_json::to_vec(&progress).unwrap();
        for (cell, first, expected) in &self.changed {
            visit(stream, sim, *cell);
            let w = sim.world();
            assert!(!w.is_alive(self.handle.unwrap()));
            for (i, value) in expected.iter().enumerate() {
                let id = EntityId::from_raw(first + 1 + i as u64);
                assert_eq!(
                    w.key(id)
                        .map(|k| w.get::<Transform>(k).unwrap().position[1]),
                    *value
                );
            }
        }
        stream.request(self.first, near(self.first)).unwrap();
        stream.wait_ready().unwrap();
        stream.try_commit(sim).unwrap().unwrap();
        assert_eq!(stream.saved_progress(), progress);
        json!({"edits": self.edits, "cells": self.changed.len(), "changed": progress.changed.len(),
            "removed": progress.removed.len(), "capture_ns": capture, "bytes": bytes.len(),
            "digest": xgc_asset::content_digest(&bytes)})
    }
}
