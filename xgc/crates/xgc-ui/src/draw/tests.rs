use super::*;

#[test]
fn clip_is_nested_and_restored_without_sorting_across_overlaps() {
    let mut list = DrawList::new([40, 36]);
    let rect = Pixels {
        min: [0, 0],
        max: list.size(),
    };
    list.rect(rect, Color::WHITE);
    list.clipped(
        Pixels {
            min: [10, 8],
            max: [45, 30],
        },
        |list| {
            list.rect(rect, Color::WHITE);
            list.line([0., 0.], [40., 36.], 2., Color::WHITE);
            list.clipped(
                Pixels {
                    min: [0, 0],
                    max: [20, 20],
                },
                |list| list.rect(rect, Color::WHITE),
            );
            list.clipped(
                Pixels {
                    min: [0, 0],
                    max: [10, 8],
                },
                |_| panic!("空裁剪区不应执行"),
            );
            list.rect(rect, Color::WHITE);
        },
    );
    list.rect(rect, Color::WHITE);
    assert_eq!(list.batches.len(), 5);
    assert_eq!(list.batches[1].vertices, 6..18);
    assert_eq!(
        list.batches[2].clip,
        Pixels {
            min: [10, 8],
            max: [20, 20]
        }
    );
    assert_eq!(list.batches[3].clip, list.batches[1].clip);
    assert_eq!(list.batches[4].clip, rect);
}

#[test]
fn invisible_or_invalid_geometry_does_not_allocate_batches() {
    let mut list = DrawList::new([20, 20]);
    list.line([0., 0.], [2., 2.], f32::NAN, Color::WHITE);
    list.line([0., 0.], [f32::INFINITY, 2.], 2., Color::WHITE);
    list.rect(
        Pixels {
            min: [20, 15],
            max: [21, 18],
        },
        Color::WHITE,
    );
    list.rect(
        Pixels {
            min: [15, 15],
            max: [20, 19],
        },
        Color([50, 50, 50, 0]),
    );
    list.rect(
        Pixels {
            min: [0, 0],
            max: [0, 5],
        },
        Color::WHITE,
    );
    assert_eq!(list.stats(), PaintStats::default());
}

#[test]
fn every_icon_scales_and_uses_the_same_solid_batch() {
    for size in [16, 24, 32] {
        let mut list = DrawList::new([size; 2]);
        for icon in Icon::ALL {
            let previous = list.stats().vertices;
            list.icon(
                Pixels {
                    min: [0; 2],
                    max: [size; 2],
                },
                icon,
                Color::WHITE,
            );
            assert!(list.stats().vertices > previous, "{icon:?}");
        }
        assert_eq!(list.stats().batches, 1);
        assert_eq!(list.stats().image_batches, 0);
    }
}
