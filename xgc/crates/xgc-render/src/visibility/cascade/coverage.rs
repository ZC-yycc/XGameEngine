//! 用海岸实窗同帧保存的矩阵回放筛选。只记录几何关系，不在计时帧内增加统计。
use super::{
    collect_spans, enclose, volume, Bounds, Clip, Layer, Mat4, RigidCasters, Volume, CASTER_GROUP,
};
use std::{fs, path::PathBuf};

fn matrix(bytes: &[u8]) -> Mat4 {
    assert_eq!(bytes.len(), 64);
    std::array::from_fn(|i| f32::from_le_bytes(bytes[i * 4..][..4].try_into().unwrap()))
}

// 逐位询问正式分类器。两组位分别表示整盒在外、整盒在内，剩下的位需继续下探。
fn masks(clip: &Volume, b: &Bounds) -> [u16; 2] {
    let mut flags = [0; 2];
    for i in 0..9 {
        let bit = 1 << i;
        match clip.classify::<true>(b, bit) {
            None => flags[0] |= bit,
            Some(0) => flags[1] |= bit,
            Some(remaining) => assert_eq!(remaining, bit),
        }
    }
    flags
}

#[test]
#[ignore = "需要海岸交错实窗的同一帧参数与投射矩阵"]
fn capture_coast_volume_masks() {
    let root = PathBuf::from(std::env::var_os("XGC_CASCADE_CAPTURE").unwrap());
    let output = PathBuf::from(std::env::var_os("XGC_CASCADE_MASKS").unwrap());
    let frame = fs::read(root.with_extension("frame")).unwrap();
    let casters = fs::read(root.with_extension("casters")).unwrap();
    assert_eq!(frame.len(), 1008);
    assert_eq!(casters.len(), 32_769 * 64);
    // 32,768 项交错负载按逻辑编号模 3 分组。接影墙另占第一组首槽。
    let groups =
        [0..10_924, 10_924..21_847, 21_847..32_769].map(|range| range.collect::<Vec<u32>>());
    let boxes = [
        crate::Mesh::cube(),
        crate::Mesh::cylinder(),
        crate::Mesh::sphere(),
    ]
    .map(|m| Bounds::from_mesh(&m).unwrap());
    let mut blocks = Vec::new();
    let mut transforms = casters.chunks_exact(64).map(matrix);
    for (rows, local) in groups.iter().zip(boxes) {
        for group in rows.chunks(CASTER_GROUP) {
            let mut b = Bounds::EMPTY;
            for _ in group {
                b.union(&local.transformed(transforms.next().unwrap()));
            }
            blocks.push(b);
        }
    }
    assert!(transforms.next().is_none());
    let scene = enclose(&blocks);
    let rigid = RigidCasters {
        scene,
        groups: &groups,
        chunks: &blocks,
    };
    let mut spans = Vec::new();
    collect_spans(&rigid, &mut spans);
    let mut layers = Vec::new();
    for bytes in frame[256..512].chunks_exact(64) {
        let m = matrix(bytes);
        let clip = volume(m, scene).unwrap();
        let mut layer = Layer::default();
        let mut skipped = vec![0; 32_769];
        layer.prepare(m, &rigid, &spans, Some(&mut skipped));
        let packed: Vec<_> = layer.runs.iter().cloned().flatten().collect();
        let mut chunks = blocks.as_slice();
        let mut nodes = Vec::new();
        for (rows, slots) in groups.iter().zip(&layer.slots) {
            let (model, rest) = chunks.split_at(rows.len().div_ceil(CASTER_GROUP));
            chunks = rest;
            let mut expected = Vec::new();
            for (ids, b) in rows.chunks(CASTER_GROUP).zip(model) {
                let hidden = clip.disjoint(b);
                for &id in ids {
                    assert_eq!(skipped[id as usize], usize::from(hidden));
                    if !hidden {
                        expected.push(id);
                    }
                }
            }
            let actual = slots.clone().map(|i| {
                if packed.is_empty() {
                    i
                } else {
                    packed[i as usize]
                }
            });
            assert!(actual.eq(expected));
            nodes.push([8, 32, 256, 512, 1024].map(|n| {
                model
                    .chunks(n / CASTER_GROUP)
                    .map(|c| masks(&clip, &enclose(c)))
                    .collect::<Vec<_>>()
            }));
        }
        assert!(chunks.is_empty());
        assert_eq!(layer.culled, skipped.iter().sum::<usize>());
        layers.push(serde_json::json!({
            "scene": masks(&clip, &scene), "models": nodes, "hidden": layer.culled,
            "slots": layer.slots.iter().map(|r| [r.start,r.end]).collect::<Vec<_>>(),
            "runs": layer.runs.iter().map(|r| [r.start,r.end]).collect::<Vec<_>>(),
        }));
    }
    assert_eq!(layers.len(), 4);
    fs::write(output, serde_json::to_vec(&layers).unwrap()).unwrap();
}
