use super::*;
use crate::glb::{LayerSample, PlayedClip};
use xgc_world::LayerMode;

fn clip(name: &str, count: usize, sign: f32) -> AnimationClip {
    let channels = (0..count)
        .map(|node| AnimationChannel {
            node,
            path: AnimationPath::Translation,
            interpolation: Interpolation::Linear,
            times: vec![0.0, 0.25, 1.0],
            values: vec![0.25, 0.5, 1.0, sign, node as f32, 4.0, 2.0, 0.5, 3.0],
        })
        .collect::<Vec<_>>();
    AnimationClip {
        name: name.into(),
        duration: 1.0,
        layout: ChannelLayout::new(&channels),
        channels,
        weights: Vec::new(),
    }
}

fn model() -> AnimationSet {
    AnimationSet {
        nodes: (0usize..4)
            .map(|index| AnimationNode {
                name: format!("joint_{index}"),
                parent: index.checked_sub(1),
                translation: [0.25, 0.5, 0.75],
                rotation: [0.0, 0.0, 0.0, 1.0],
                scale: [1.0; 3],
            })
            .collect(),
        clips: vec![clip("base", 3, 1.0), clip("other", 2, -2.0)],
    }
}

fn layer() -> LayerSample {
    LayerSample {
        mode: LayerMode::Override,
        clip: "other".into(),
        time: 0.13,
        looping: true,
        weight: 0.35,
        fade: None,
        mask: vec![],
    }
}

fn compare(set: &AnimationSet, layers: &[LayerSample], scratch: &mut PoseScratch) {
    let joints = [2, 0, 1, 2, 3];
    let mut output = Vec::new();
    for time in [-0.15, 0.0, 0.25, 0.65, 1.0, 1.25] {
        for looping in [false, true] {
            let played = || PlayedClip {
                clip: "base",
                time,
                looping,
                root_motion: None,
            };
            let expected = set
                .joint_pose_played(played(), None, None, layers, &joints)
                .unwrap();
            set.joint_pose_played_into(
                JointPoseInputs {
                    played: played(),
                    crossfade: None,
                    additive: None,
                    layers,
                    joint_nodes: &joints,
                },
                scratch,
                &mut output,
            )
            .unwrap();
            assert_eq!(output.len(), expected.len());
            for (actual, expected) in output.iter().zip(expected) {
                assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
            }
        }
    }
}

#[test]
fn linear_translation_layers_need_no_full_trs_buffers() {
    let mut scratch = PoseScratch::default();
    compare(&model(), &[layer(), layer()], &mut scratch);
    assert!(
        scratch.locals.is_empty() && scratch.first.is_empty(),
        "纯位移层不应展开整副 TRS 暂存"
    );
}

#[test]
fn mixed_layers_recompute_from_base_when_the_last_layer_is_ineligible() {
    let mut scratch = PoseScratch::default();
    let mut set = model();
    let mut masked = layer();
    masked.mask.push("joint_1".into());
    let mut fade = layer();
    fade.fade = Some(("base".into(), 0.31, true, 0.4));
    let mut additive = layer();
    additive.mode = LayerMode::Additive;
    for last in [masked, fade, additive] {
        compare(&set, &[layer(), last], &mut scratch);
        compare(&set, &[layer()], &mut scratch);
    }
    set.nodes[0].scale[1] = 2.0;
    compare(&set, &[layer()], &mut scratch);
}

#[test]
fn frame_table_requires_dense_linear_translation_channels() {
    let dense = clip("dense", 2, 1.0);
    assert_eq!(dense.sample_table_bytes(), 2 * 3 * 3 * size_of::<f32>());
    let mut channels = dense.channels().to_vec();
    channels.swap(0, 1);
    assert_eq!(ChannelLayout::new(&channels), ChannelLayout::Shared);
    channels.swap(0, 1);
    channels[1].node = 0;
    assert_eq!(ChannelLayout::new(&channels), ChannelLayout::Shared);
    channels[1].node = 1;
    channels[1].path = AnimationPath::Scale;
    assert_eq!(ChannelLayout::new(&channels), ChannelLayout::Shared);
    channels[1].path = AnimationPath::Translation;
    channels[1].interpolation = Interpolation::Step;
    assert_eq!(ChannelLayout::new(&channels), ChannelLayout::Shared);
    channels[1].interpolation = Interpolation::Linear;
    channels[1].times[1] = 0.5;
    assert_eq!(ChannelLayout::new(&channels), ChannelLayout::Independent);
}

#[test]
fn output_keeps_joint_order_and_rejects_out_of_range_indices() {
    let set = model();
    let mut sampler = crate::glb::AnimationSampler::default();
    let played = || PlayedClip {
        clip: "base",
        time: 0.2,
        looping: true,
        root_motion: None,
    };
    for joints in [
        &[0, 1, 2][..],
        &[2, 1, 0, 1],
        &[0, 1, 2, 3, 4],
        &[4],
        &[],
        &[0],
    ] {
        let expected = set.joint_pose_played(played(), None, None, &[], joints);
        assert_eq!(
            sampler.sample(&set, played(), None, None, &[], joints),
            expected.as_deref()
        );
    }
}
