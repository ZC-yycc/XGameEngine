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
        layer.prepare(m, &rigid, &spans, Some(&mut skipped), None);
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

// 从已有的实窗采集重建同序矩阵，再回放全部四层。不同平台的 sin_cos 可能
// 舍入不同，只有投射体摘要与原采集相同时才能用来衡量剔除量。
fn coast_groups(cols: usize, rows: usize, frame: usize) -> [Vec<Mat4>; 3] {
    use crate::camera::model_matrix;
    use xgc_world::GlobalTransform;
    let mut groups: [Vec<Mat4>; 3] = Default::default();
    groups[0].push(model_matrix(&GlobalTransform {
        position: [0., 0., -4.],
        scale: [cols as f32 * 1.4, rows as f32 * 1.4, 0.2],
        ..Default::default()
    }));
    for slot in 0..cols * rows {
        let i = (slot % rows) * cols + slot / rows;
        let (x, y, z) = match i {
            0..12 => (
                -2.5 + (i % 4) as f32,
                -1. + (i / 4) as f32,
                rows as f32 - 5.,
            ),
            12..84 => (
                -2. + ((i - 12) % 12) as f32,
                1. + ((i - 12) / 12) as f32,
                rows as f32 - 14.,
            ),
            84..284 => (
                -10. + ((i - 84) % 20) as f32,
                -10. + ((i - 84) / 20) as f32,
                rows as f32 - 30.,
            ),
            _ => (
                (i % cols) as f32 - (cols - 1) as f32 * 0.5,
                (i / cols) as f32 - (rows - 1) as f32 * 0.5,
                0.,
            ),
        };
        let (s, c) = (frame as f32 * 0.041 + (i % 47) as f32 * 0.23).sin_cos();
        groups[i % 3].push(model_matrix(&GlobalTransform {
            position: [x + 0.09 * c, y + 0.13 * s, z + 0.6 * c],
            rotation: [0., s, 0., c],
            scale: [0.72; 3],
        }));
    }
    groups
}

#[test]
#[ignore = "需同机海岸实窗的转向记录，逐步核对投射矩阵摘要"]
fn replay_receiver_coverage() {
    use super::ReceiverView;
    use crate::visibility::InstanceBounds;
    use std::io::Write;
    let input = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../bench/evidence/coast-texels");
    let out = std::env::var_os("XGC_RECEIVER_OUTPUT").unwrap();
    let mut file = std::io::BufWriter::new(fs::File::create_new(out).unwrap());
    let locals = [
        crate::Mesh::cube(),
        crate::Mesh::cylinder(),
        crate::Mesh::sphere(),
    ]
    .map(|m| InstanceBounds::new(Bounds::from_mesh(&m).unwrap()));
    for (cols, rows, expected) in [(208, 117, 67), (256, 128, 64)] {
        let n = cols * rows;
        let src = fs::read_to_string(input.join(format!("scan-{n}.jsonl"))).unwrap();
        let mut lines = src
            .lines()
            .map(|s| serde_json::from_str::<serde_json::Value>(s).unwrap());
        let header = lines.next().unwrap();
        let mut records = 0;
        for row in lines.filter(|r| r["size"] == 1024) {
            let frame: Vec<u8> = serde_json::from_value(row["frame"].clone()).unwrap();
            let step = row["step"].as_u64().unwrap() as usize;
            let index = step + 24;
            let models = coast_groups(cols, rows, index);
            let bytes: Vec<u8> = models
                .iter()
                .flatten()
                .flatten()
                .flat_map(|f| f.to_le_bytes())
                .collect();
            assert_eq!(
                row["casters"],
                xgc_asset::content_digest(&bytes),
                "投射体 {n} {step}"
            );
            let mut start = 0;
            let mut chunks = Vec::new();
            let mut groups = Vec::new();
            for (local, model) in locals.iter().zip(&models) {
                for block in model.chunks(CASTER_GROUP) {
                    let mut b = Bounds::EMPTY;
                    for m in block {
                        b.union(&local.transform(*m).unwrap());
                    }
                    chunks.push(b);
                }
                let end = start + model.len() as u32;
                groups.push((start..end).collect::<Vec<_>>());
                start = end;
            }
            let rigid = RigidCasters {
                scene: enclose(&chunks),
                groups: &groups,
                chunks: &chunks,
            };
            let mut spans = Vec::new();
            collect_spans(&rigid, &mut spans);
            let mut before = [0; 4];
            let mut removed = [0; 3];
            for (i, slice) in frame[256..512].chunks_exact(64).enumerate() {
                let m = matrix(slice);
                let mut skips = vec![0; n + 1];
                let mut full = Layer::default();
                full.prepare(m, &rigid, &spans, Some(&mut skips), None);
                before[i] = full.culled;
                if i != 3 {
                    continue;
                }
                let mut filtered = Layer::default();
                let mut reduced = vec![0; n + 1];
                let view = ReceiverView {
                    camera: matrix(&frame[..64]),
                    size: 1024,
                    softness: 0.,
                };
                filtered.prepare(m, &rigid, &spans, Some(&mut reduced), Some(view));
                for (j, ids) in groups.iter().enumerate() {
                    for &id in ids {
                        let t = id as usize;
                        assert!(skips[t] <= reduced[t]);
                        removed[j] += reduced[t] - skips[t];
                    }
                }
                assert_eq!(filtered.culled, full.culled + removed.iter().sum::<usize>());
            }
            // 从整组八项换成更细的叶盒，单独核对每个模型尾段。原记录提供同姿态的剔除下界。
            let camera = matrix(&frame[..64]);
            let mut primary = Layer::default();
            primary.camera(camera, &rigid, &spans, None);
            let frustum = super::super::Frustum::new(camera);
            let leaves = groups.iter().flat_map(|rows| rows.chunks(CASTER_GROUP));
            let hidden: usize = leaves
                .zip(&chunks)
                .filter(|(_, b)| frustum.classify::<false>(b, super::PLANES).is_none())
                .map(|(rows, _)| rows.len())
                .sum();
            assert_eq!(primary.culled, hidden);
            assert!(hidden >= header["camera_culled"][index].as_u64().unwrap() as usize);
            assert!(
                before.iter().sum::<usize>()
                    >= header["shadow_work"][index][1].as_u64().unwrap() as usize
            );
            let item = serde_json::json!({"count":n,"step":step,"culled":before,"removed":removed,
                "casters":row["casters"],"camera":hidden,"group":CASTER_GROUP});
            writeln!(file, "{item}").unwrap();
            records += 1;
        }
        assert_eq!(records, expected);
    }
    file.flush().unwrap();
}
