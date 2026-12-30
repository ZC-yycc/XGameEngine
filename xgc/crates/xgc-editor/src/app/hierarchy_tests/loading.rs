//! 验收实际运行副本的预载、取消、激活与停止。
use super::{
    gpu::{frames_at, press},
    text, EditorApp, EditorState,
};
use std::{path::PathBuf, time::Instant};

#[test]
#[ignore = "需 GPU、XGC_SAVE_PROJECT 同级 Dawnline 与 XGC_WINDOWS_OUTPUT"]
fn loading_scene_dawnline_between_steps() {
    let root = PathBuf::from(std::env::var_os("XGC_SAVE_PROJECT").unwrap());
    let path = root.parent().unwrap().join("Dawnline");
    let out = PathBuf::from(std::env::var_os("XGC_WINDOWS_OUTPUT").unwrap());
    for (width, height) in [(1280, 720), (1440, 900), (1920, 1080)] {
        let shot = |name: &str| out.join(format!("{name}-{width}.png"));
        let now = Instant::now();
        let mut frame = frames_at(width, height, || now);
        let mut app = EditorApp::new(EditorState::load(&path, false).unwrap(), Default::default());
        let before = app.state.world().world_data();
        let pick = app.state.selected();
        macro_rules! clicks {
            ($($key:expr),*)=>{$(press(width,&mut frame,&mut app,$key,None);)*}
        }
        clicks!("Play", "Pause", "Window", "Scene Loading", "Prepare");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("request")));
        text(&screen, "Requested");
        clicks!("Step", "Cancel Load");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("cancelled")));
        text(&screen, "Cancelled");
        assert_eq!(app.state.play_scene_generation(), Some(0));
        // 模拟读取时才发现丢失的模型。重试重新读取同一份干净工程。
        let project = app.state.project.clone().unwrap();
        let runner = &mut app.state.play.as_mut().unwrap().runner;
        let catalog = runner.scene_catalog().unwrap().clone();
        let current = runner.current_scene().unwrap().to_string();
        let broken = std::cell::Cell::new(true);
        runner.set_scene_source(
            catalog,
            current,
            project.manifest().next_entity_id,
            move |file| {
                if broken.replace(false) {
                    let mut world = xgc_world::World::new();
                    world.spawn((xgc_world::MeshRenderer {
                        model: "unavailable.glb".into(),
                    },));
                    return Ok(world.world_data());
                }
                project.load_scene(&file.world).map_err(|e| e.to_string())
            },
        );
        clicks!("Prepare", "Step", "Step");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("failed")));
        text(&screen, "Failed");
        assert_eq!(app.state.play_scene_generation(), Some(0));
        let status = |app: &EditorApp<'_>| {
            app.state
                .play
                .as_ref()
                .unwrap()
                .runner
                .scene_loads()
                .next()
                .unwrap()
                .clone()
        };
        assert!(status(&app).asset.unwrap().contains("unavailable.glb"));
        clicks!("Retry Load", "Step", "Step", "Dock Right");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("checking")));
        text(&screen, "Preparing");
        assert_eq!(status(&app).checked, 1);
        clicks!("Close", "Window", "Scene Loading");
        let count = status(&app).total;
        assert!((2..45).contains(&count));
        for _ in 1..count {
            clicks!("Step");
        }
        let (screen, _) = frame(&mut app, vec![], Some(&shot("ready")));
        eprintln!("{width} {:?}", status(&app));
        text(&screen, "Ready");
        assert_eq!(app.state.play_scene_generation(), Some(0));
        clicks!("Maximize");
        frame(&mut app, vec![], None);
        frame(&mut app, vec![], Some(&shot("load-max")));
        clicks!("Restore", "Activate");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("activating")));
        text(&screen, "Activating");
        assert_eq!(app.state.play_scene_generation(), Some(0));
        clicks!("Step");
        assert_eq!(app.state.play_scene_generation(), Some(1));
        assert_eq!(app.state.selected(), None);
        assert_eq!(
            &*app
                .state
                .play
                .as_ref()
                .unwrap()
                .runner
                .current_scene()
                .unwrap(),
            "scenes/Summit.json"
        );
        clicks!("Step");
        let (screen, _) = frame(&mut app, vec![], Some(&shot("summit")));
        text(&screen, "Active");
        let selected = |screen: &super::egui::FullOutput, name: &str| {
            let pos = text(screen, name);
            screen.shapes.iter().any(|item|matches!(&item.shape,super::egui::Shape::Rect(r) if r.fill==super::super::theme::ACTIVE && r.rect.contains(pos)))
        };
        assert!(selected(&screen, "Summit"), "顶部必须随运行副本切关");
        assert!(!selected(&screen, "Ridge"));
        assert_eq!(app.state.current_scene(), Some("scenes/Ridge.json"));
        clicks!("Ridge");
        assert_eq!(app.state.play_scene_generation(), Some(1));
        assert_eq!(app.state.diagnostic_scene(), "scenes/Summit.json");
        clicks!("Stop");
        let (stopped, _) = frame(&mut app, vec![], Some(&shot("stopped")));
        assert!(selected(&stopped, "Ridge"));
        assert_eq!(app.state.play_scene_generation(), None);
        assert_eq!(app.state.selected(), pick);
        assert_eq!(app.state.world().world_data(), before);
    }
}
