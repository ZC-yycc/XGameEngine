use super::*;

#[test]
fn fit_uses_the_full_image_and_excludes_bars_and_parent_clip() {
    let mut view = GameView::default();
    let panel = [10., 20., 800., 600.];
    let fit = view
        .place(panel, panel, [1280, 720], 1.25, Pan::default())
        .unwrap();
    assert_eq!(fit.image, [10., 95., 800., 450.]);
    assert_eq!(fit.visible, fit.image);
    let cropped = view
        .place(
            panel,
            [160., 40., 300., 200.],
            [1280, 720],
            1.25,
            Pan::default(),
        )
        .unwrap();
    assert_eq!(cropped.image, fit.image);
    assert_eq!(cropped.visible, [160., 95., 300., 145.]);
    assert!(view
        .place(
            panel,
            [10., 20., 800., 75.],
            [1280, 720],
            1.,
            Pan::default()
        )
        .is_none());
    view.zoom = Zoom::Fit(50);
    assert_eq!(
        view.place(panel, panel, [1280, 720], 1., Pan::default())
            .unwrap()
            .image,
        [210., 207.5, 400., 225.]
    );
}

#[test]
fn physical_pixels_pan_to_the_limit_and_release_on_lost_view() {
    let area = [7., 8., 641., 357.];
    let mut view = GameView {
        zoom: Zoom::Pixels(2),
        ..Default::default()
    };
    let pan = |pressed, position| Pan {
        position: Some(position),
        held: true,
        pressed,
    };
    for density in [1., 1.25, 1.5, 2.] {
        view.reset_pan();
        let size = [1280, 720];
        let original = view
            .place(area, area, size, density, pan(true, [30., 40.]))
            .unwrap();
        assert!(view.panning());
        for (i, pixels) in size.into_iter().enumerate() {
            let edge = original.image[i] * density;
            assert!((edge - edge.round()).abs() < 0.001);
            assert!((original.image[2 + i] * density - 2. * pixels as f32).abs() < 0.001);
        }
        let moved = view
            .place(area, area, size, density, pan(false, [5000., -9000.]))
            .unwrap();
        assert!((moved.image[0] - area[0]).abs() <= 0.5);
        assert!((moved.image[1] + moved.image[3] - area[1] - area[3]).abs() <= 0.5);
        assert!(view
            .place(area, [0.; 4], size, density, Pan::default())
            .is_none());
        assert!(!view.panning());
    }
    for density in [0., -1., f32::NAN, f32::INFINITY] {
        assert!(view
            .place(area, area, [640, 480], density, Pan::default())
            .is_none());
    }
    assert!(view
        .place(area, area, [0, 720], 1., Pan::default())
        .is_none());
}

#[test]
fn safe_area_checks_only_visible_hud_content_and_keeps_legend_off_the_image() {
    let mut world = World::new();
    for (start, visible, interactable, text) in [
        ([-5., 2.], true, true, ""),
        ([20., 20.], false, true, "hidden"),
        ([0., 0.], true, false, ""),
        ([1090., 10.], true, false, "offscreen"),
        ([980., 450.], true, false, "text"),
        ([100., 80.], true, true, "inside"),
    ] {
        world.spawn((
            UiElement {
                offset_min: start,
                offset_max: [start[0] + 40., start[1] + 20.],
                visible,
                interactable,
                text: text.into(),
                ..Default::default()
            },
            UiLayout::default(),
        ));
    }
    let size = [1000, 500];
    let mut view = GameView {
        safe: true,
        ..Default::default()
    };
    for (panel, resolution) in [
        ([0., 0., 600., 500.], size),
        ([0., 0., 600., 500.], [720, 1280]),
    ] {
        let fitted = view
            .place(panel, panel, resolution, 1., Pan::default())
            .unwrap();
        assert!(clip(fitted.legend.unwrap(), fitted.image).is_none());
    }
    let before = world.world_data();
    let mut outside = vec![];
    assert_eq!(GameView::safe_area(size), [50., 25., 900., 450.]);
    assert_eq!(
        view.inspect_safe_area(&world, size, |rect| outside.push(rect)),
        2
    );
    assert!(outside.contains(&[0., 2., 35., 20.]) && outside.contains(&[980., 450., 20., 20.]));
    assert_eq!(before, world.world_data());
}
