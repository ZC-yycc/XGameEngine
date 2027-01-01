//! 对活动项与非活动项使用同一组真实手势。
use super::*;

#[test]
fn split_the_active_view_away_from_its_own_tabs_then_close_either_one() {
    for kind in [Kind::Scene, Kind::Game] {
        let mut f = Fixture::new(1920, 1.5);
        let scene = f.w.primary(Kind::Scene);
        let game = f.w.primary(Kind::Game);
        let area = f.t.geometry(f.body(scene)).unwrap().visible;
        let p = [
            (area.max[0] - 8) as f32,
            ((area.min[1] + area.max[1]) / 2) as f32,
        ];
        f.press(f.tab(scene));
        f.t.pointer_moved(p);
        assert_eq!(
            f.dock.hint(&f.t).map(|h| h.place),
            Some(Place::Split(game, Side::Right))
        );
        f.end(p, 1.);
        assert!(
            f.t.geometry(f.body(scene)).unwrap().visible.min[0]
                > f.t.geometry(f.body(game)).unwrap().visible.min[0]
        );
        let close = f.w.primary(kind);
        let other = if close == scene { game } else { scene };
        let old = f.body(other);
        f.action(close, "Close");
        assert!(f.w.open(other) && !f.w.open(close));
        assert_eq!(f.body(other), old);
        f.w.show(close).unwrap();
        f.sync();
        assert!(f.w.open(other) && f.w.open(close));
    }
}

#[test]
fn double_clicking_an_inactive_tab_activates_it_and_zooms_on_the_second_release() {
    let mut f = Fixture::new(1280, 1.);
    let game = f.w.primary(Kind::Game);
    f.click(game, 1.);
    assert!(f.w.root(MAIN).unwrap().visible().contains(&game));
    f.click(game, 1.1);
    assert_eq!(f.w.zoomed(MAIN), Some(game));
    f.action(game, "Restore");
    assert!(f.w.root(MAIN).unwrap().visible().contains(&game));
}

#[test]
fn left_right_and_bottom_keep_text_and_title_order_across_zoom_and_home() {
    use xgc_ui::input::ModifiersState as Mods;
    for (width, scale) in [(1280, 1.), (1440, 1.25), (1920, 1.5)] {
        let mut f = Fixture::new(width, scale);
        for kind in [Kind::Hierarchy, Kind::Inspector, Kind::Assets] {
            let id = f.w.primary(kind);
            let field =
                f.t.mount(f.body(id), TextBox::new("Filter", kind.title()))
                    .unwrap();
            f.sync();
            let old = f.w.root(MAIN).cloned();
            f.w.state_mut(id).query = kind.title().into();
            f.t.pointer_moved(f.tab(id));
            assert!(f.send(Key::Named(NamedKey::Space), None, Mods::SHIFT));
            assert_eq!(f.w.zoomed(MAIN), Some(id));
            assert!(f.send(Key::Named(NamedKey::Escape), None, Mods::empty()));
            assert_eq!(f.w.root(MAIN), old.as_ref());
            let p = f.tab(id);
            f.press(p);
            f.end([0., 350.], 2.);
            f.w.home(id).unwrap();
            f.sync();
            assert_eq!(f.t.get::<TextBox>(field).unwrap().value, kind.title());
            assert_eq!(f.w.state(id).query, kind.title());
            assert_eq!(
                f.w.root(MAIN)
                    .unwrap()
                    .tabs()
                    .iter()
                    .filter(|&&x| x == id)
                    .count(),
                1
            );
        }
    }
}

#[test]
fn every_resident_zone_ignores_interrupted_drops_and_reopens_only_its_own_body() {
    for (source, destination) in [
        (Kind::Hierarchy, Kind::Inspector),
        (Kind::Inspector, Kind::Assets),
        (Kind::Assets, Kind::Hierarchy),
    ] {
        let mut f = Fixture::new(1440, 1.25);
        let id = f.w.primary(source);
        let target = f.w.primary(destination);
        let previous = f.w.root(MAIN).cloned();
        let body = f.body(id);
        let other = f.body(target);
        let field =
            f.t.mount(body, TextBox::new("Filter", source.title()))
                .unwrap();
        f.sync();
        let mut p = f.tab(target);
        p[0] += 4.;
        f.press(f.tab(id));
        f.t.pointer_moved(p);
        assert_eq!(f.dock.hint(&f.t).unwrap().place, Place::After(target));
        f.t.window_focus(false);
        f.t.window_focus(true);
        f.t.finish_input_batch(None);
        f.sync();
        assert_eq!(f.w.root(MAIN), previous.as_ref());
        assert!(f.dock.hint(&f.t).is_none());
        f.press(f.tab(id));
        f.end(p, 1.);
        f.action(id, "Close");
        assert!(f.w.open(target) && !f.w.open(id));
        assert_eq!(f.body(target), other);
        f.dock.toggle_windows(&mut f.t, &f.w).unwrap();
        f.sync();
        f.type_text(source.title());
        assert_eq!(f.dock.results().unwrap(), [id]);
        f.send(Key::Named(NamedKey::Enter), None, Default::default());
        assert_eq!(f.body(id), body);
        assert!(f.w.open(target) && f.w.open(id));
        assert_eq!(f.t.get::<TextBox>(field).unwrap().value, source.title());
    }
}

#[test]
fn four_columns_and_bottom_tabs_return_after_compaction_at_all_three_widths() {
    for (width, scale) in [(1280, 1.), (1440, 1.25), (1920, 1.5)] {
        let mut f = Fixture::new(width, scale);
        let scene = f.w.primary(Kind::Scene);
        let game = f.w.primary(Kind::Game);
        let assets = f.w.primary(Kind::Assets);
        let log = f.w.primary(Kind::Log);
        f.w.place(game, Place::Split(scene, Side::Right)).unwrap();
        f.sync();
        let ids =
            [Kind::Hierarchy, Kind::Scene, Kind::Game, Kind::Inspector].map(|k| f.w.primary(k));
        let columns = |f: &Fixture| ids.map(|id| f.t.geometry(f.body(id)).unwrap().visible);
        let wide = columns(&f);
        for col in wide {
            assert!(col.size()[0] as f64 >= 220. * scale);
        }
        assert!(wide.windows(2).all(|pair| pair[0].max[0] < pair[1].min[0]));
        let tree = f.w.root(MAIN).cloned();
        f.resize(400);
        f.resize(width);
        assert_eq!(f.w.root(MAIN), tree.as_ref());
        assert_eq!(columns(&f), wide);
        let original = f.t.geometry(f.body(assets)).unwrap().visible;
        assert!(original.size()[1] as f64 >= 130. * scale);
        f.click(log, 1.);
        assert_eq!(f.t.geometry(f.body(log)).unwrap().visible, original);
        f.w.hide(assets).unwrap();
        f.w.hide(log).unwrap();
        f.sync();
        assert!(columns(&f)[0].size()[1] > wide[0].size()[1]);
        f.w.show(assets).unwrap();
        f.w.show(log).unwrap();
        f.sync();
        assert_eq!(columns(&f), wide);
        assert_eq!(f.t.geometry(f.body(log)).unwrap().visible, original);
    }
}
