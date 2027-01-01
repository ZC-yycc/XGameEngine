//! 实窗记录玩家循环的重绘结束时刻。存档夹具与跨区包共享窗口、交换链和正式调度。
use super::*;
mod cadence;
pub(super) use cadence::Cadence;
mod devices;
use std::path::Path;
use winit::platform::windows::EventLoopBuilderExtWindows;
use xgc_store::{DataScope, ProjectSession, UserData};
use xgc_world::{
    Camera, GlobalTransform, Material, MeshRenderer, SaveValue, Script, Transform, World,
};

fn scene(root: &Path, interval: u64) -> UserData {
    let mut world = World::new();
    let eye = Transform {
        position: [0., 0., 20.],
        ..Default::default()
    };
    world.spawn((eye, GlobalTransform::from_local(&eye), Camera::default()));
    for i in 0..256 {
        let pose = Transform {
            position: [(i % 16) as f32 - 7.5, (i / 16) as f32 - 7.5, 0.],
            scale: [0.7; 3],
            ..Default::default()
        };
        world.spawn((
            pose,
            GlobalTransform::from_local(&pose),
            MeshRenderer {
                model: ["builtin://cube", "builtin://sphere", "builtin://cylinder"][i % 3].into(),
            },
            Material {
                base_color: [0.2 + (i % 8) as f32 * 0.09, 0.65, 0.4, 1.],
                ..Default::default()
            },
        ));
    }
    let pose = Transform {
        position: [0., 0., 2.],
        ..Default::default()
    };
    world.spawn((
        pose,
        GlobalTransform::from_local(&pose),
        MeshRenderer {
            model: "builtin://sphere".into(),
        },
        Script {
            paths: vec!["Scripts/drive.lua".into()],
        },
    ));
    ProjectSession::create(root, "main", &world, &[]).unwrap();
    std::fs::write(
        root.join("Scripts/drive.lua"),
        format!(
            r#"
        local n = 0
        function update(ctx)
            n = n + 1
            set_pos(ctx,5*math.sin(n*0.05),3*math.cos(n*0.05),2)
            if n>=60 and n<360 and (n-60)%{interval}==0 then
                assert(save_set(ctx, "step", n))
                save_game(ctx, "drive")
            end
        end
    "#
        ),
    )
    .unwrap();
    let project = xgc_store::load_project(&root.join("project.xgc")).unwrap();
    UserData::local(DataScope::Player, Some(&project.game_id), root)
}

struct Trace<'a> {
    app: Application<'a>,
    limit: u64,
    devices: Option<devices::Trace>,
    delayed: Option<bool>,
    profile: bool,
    start: Instant,
    // 开始、结束、前后固定步、进入和离开时的在途状态、已确认提示。
    frames: Vec<(u64, u64, u64, u64, bool, bool, bool)>,
    gpu: Option<(String, String, u32, u32)>,
    interrupted: bool,
}

impl ApplicationHandler for Trace<'_> {
    fn new_events(&mut self, _: &ActiveEventLoop, cause: winit::event::StartCause) {
        if let winit::event::StartCause::ResumeTimeReached {
            requested_resume, ..
        } = cause
        {
            if requested_resume == self.app.next_frame {
                if let Some(c) = self.app.screen.as_mut().and_then(|s| s.cadence.as_mut()) {
                    c.timer();
                }
            }
        }
    }

    fn resumed(&mut self, events: &ActiveEventLoop) {
        self.app.resumed(events);
        if let Some(screen) = &mut self.app.screen {
            if let Some(delayed) = self.delayed {
                screen
                    .cadence
                    .get_or_insert_with(|| Cadence::new(self.start, self.limit, delayed));
            }
            if self.profile && screen.scene_parts.is_none() {
                screen.scene_parts = Some(Vec::with_capacity(self.limit as usize * 2));
                if self.devices.is_some() {
                    screen
                        .gpu
                        .begin_pass_timings(self.limit as u32 * 16)
                        .unwrap();
                }
            }
            let adapter = screen.gpu.adapter_info();
            self.gpu = Some((
                adapter.name.clone(),
                format!("{:?}", adapter.backend),
                screen.config.width,
                screen.config.height,
            ));
        }
    }
    fn about_to_wait(&mut self, events: &ActiveEventLoop) {
        if self.app.player.modal()
            || self.app.occluded
            || self.start.elapsed() > Duration::from_secs(40)
        {
            self.interrupted = true;
            events.exit();
        } else {
            self.app.about_to_wait(events);
            // 已排除菜单、遮挡和退出，正常可绘制窗口只有请求重绘后转入 Wait。
            if events.control_flow() == ControlFlow::Wait {
                if let Some(c) = self
                    .app
                    .screen
                    .as_mut()
                    .filter(|s| s.drawable())
                    .and_then(|s| s.cadence.as_mut())
                {
                    c.requested();
                }
            }
        }
    }
    fn window_event(&mut self, events: &ActiveEventLoop, id: WindowId, event: WindowEvent) {
        let draw = matches!(event, WindowEvent::RedrawRequested);
        let pending = |p: &PlayerApp| p.runner.as_ref().is_some_and(ScriptedRunner::save_pending);
        let before = self.app.player.frames;
        let from = pending(self.app.player);
        let cpu = (draw && self.devices.is_some()).then(devices::thread);
        let start = self.start.elapsed().as_nanos() as u64;
        self.app.window_event(events, id, event);
        if draw {
            let end = self.start.elapsed().as_nanos() as u64;
            if let Some(c) = self.app.screen.as_mut().and_then(|s| s.cadence.as_mut()) {
                c.finish(self.app.next_frame);
            }
            let p = &self.app.player;
            if let Some(cpu) = cpu {
                self.devices.as_mut().unwrap().record(
                    cpu,
                    &self.app.screen.as_ref().unwrap().gpu,
                    p.renderer.as_ref().unwrap(),
                );
            }
            self.frames.push((
                start,
                end,
                before,
                p.frames,
                from,
                pending(p),
                p.saved_at.is_some(),
            ));
            if p.frames >= self.limit {
                events.exit();
            }
        }
    }
}

#[test]
#[ignore = "独占实窗测量，仅由 save_window.py 设置隔离数据目录和保存间隔"]
fn presented_checkpoints() {
    let home =
        std::path::PathBuf::from(std::env::var_os("XGC_SAVE_TRIAL").expect("缺少独立测量目录"));
    assert_eq!(
        std::env::var_os("LOCALAPPDATA").as_deref(),
        Some(home.as_os_str())
    );
    let interval = std::env::var("XGC_SAVE_INTERVAL")
        .unwrap()
        .parse::<u64>()
        .unwrap();
    assert!(matches!(interval, 3 | 30));
    let root = home.join("Project");
    std::fs::create_dir(&root).unwrap();
    let profile = scene(&root, interval);
    let mut player = open_trial(&root);
    let trace = run(&mut player, 360, Probe::Window);
    assert!(trace.app.player.saved_at.is_some());
    assert!(!trace.app.player.runner.as_ref().unwrap().save_pending());
    let timings = &trace.app.screen.as_ref().unwrap().timings;
    assert_eq!(trace.app.player.save_samples.len() as u64, 300 / interval);
    let dir = profile.root().unwrap();
    let save = xgc_store::read_save(&dir, "drive").unwrap();
    assert_eq!(save.entities.len(), 258);
    assert_eq!(
        save.vars["step"],
        SaveValue::Number((360 - interval) as f64)
    );
    let data = std::fs::read(xgc_store::save_slot_path(&dir, "drive").unwrap()).unwrap();
    println!(
        "presented={}",
        serde_json::json!({
            "gpu":trace.gpu.unwrap(), "interval":interval,"frames":trace.frames,
            "stages":timings, "writes":trace.app.player.save_samples,
            "bytes":data.len(),"digest":xgc_asset::content_digest(&data),"entities":save.entities.len()
        })
    );
}

fn open_trial(root: &Path) -> PlayerApp {
    let player = PlayerApp::new(
        Launch::new(root, None, None).unwrap(),
        Default::default(),
        None,
    );
    assert!(player.error.is_none(), "{:?}", player.error);
    player
}

enum Probe {
    Window,
    Stages,
    Devices,
    Cadence(bool),
}

fn run(player: &mut PlayerApp, limit: u64, probe: Probe) -> Trace<'_> {
    let events = EventLoop::builder().with_any_thread(true).build().unwrap();
    let trace_device = matches!(probe, Probe::Devices);
    let mut trace = Trace {
        limit,
        profile: matches!(probe, Probe::Stages | Probe::Devices),
        delayed: match probe {
            Probe::Cadence(delayed) => Some(delayed),
            _ => None,
        },
        devices: trace_device.then(|| devices::Trace::new(limit as usize * 2)),
        app: Application {
            player,
            title: "XGC Checkpoint Test",
            icon: None,
            screen: None,
            cursor: None,
            occluded: false,
            trace_device,
            next_frame: Instant::now(),
        },
        start: Instant::now(),
        frames: Vec::with_capacity(limit as usize * 2),
        gpu: None,
        interrupted: false,
    };
    events.run_app(&mut trace).unwrap();
    assert!(!trace.interrupted && trace.app.player.frames >= limit);
    assert!(trace.app.player.can_close());
    assert!(trace.app.player.error.is_none());
    let timings = &trace.app.screen.as_ref().unwrap().timings;
    assert_eq!(trace.frames.len(), timings.len());
    trace
}

#[test]
#[ignore = "独占实窗测量，使用隔离目录与独立导出包"]
fn presented_town() {
    town(Probe::Window)
}

#[test]
#[ignore = "与石廊实窗相同的窗口循环，另开 CPU 分段计时"]
fn profile_town() {
    town(Probe::Stages)
}

#[test]
#[ignore = "独占实窗，跨查询集采集线程、提交和显卡数据"]
fn devices_town() {
    town(Probe::Devices)
}

#[test]
#[ignore = "独占实窗，记录固定步截止和事件到达时刻"]
fn cadence_town() {
    town(Probe::Cadence(false))
}

#[test]
#[ignore = "独占实窗，在固定位置注入取图前延迟，与普通实窗分开统计"]
fn delayed_town() {
    town(Probe::Cadence(true))
}

// 起点和终点与窗口外层同一对时钟。组合有变化时拒绝套用旧段名。
pub(super) fn scene_parts(renderer: &mut Renderer, mut begin: Instant, end: Instant) -> [u64; 7] {
    let markers = renderer.end_cpu_markers();
    let fields = ["list", "visibility", "shadows", "prepare", "upload", "main"];
    assert!(markers.iter().map(|m| m.0).eq(fields), "{markers:?}");
    std::array::from_fn(|i| {
        let at = markers.get(i).map_or(end, |m| m.1);
        let ns = (at - begin).as_nanos() as u64;
        begin = at;
        ns
    })
}

fn town(probe: Probe) {
    let root = std::path::PathBuf::from(std::env::var_os("XGC_TOWN").unwrap());
    let home = std::env::var_os("XGC_TOWN_HOME").unwrap();
    assert_eq!(std::env::var_os("LOCALAPPDATA"), Some(home));
    let mut player = open_trial(&root);
    let mut trace = run(&mut player, 1249, probe);
    let runner = trace.app.player.runner.as_mut().unwrap();
    assert_eq!(runner.world().len(), 1153);
    let hash = runner.world().state_hash();
    let stats = runner.cell_stream().unwrap().stats();
    assert_eq!(stats.activated, 243);
    let renderer = trace.app.player.renderer.as_ref().unwrap();
    let mut record = serde_json::json!({
        "gpu":trace.gpu.unwrap(), "frames":trace.frames, "cells":stats, "state":hash,
        "stages":trace.app.screen.as_ref().unwrap().timings,
        "builds":renderer.surface_installations(),"texture_bytes":renderer.project_texture_bytes(),
        "last_material":renderer.material_update_stats(),
        "sky_builds":renderer.sky_pipeline_creations(),
        "models":renderer.gpu_mesh_count()
    });
    if let Some(parts) = &trace.app.screen.as_ref().unwrap().scene_parts {
        record["scene_parts"] = serde_json::json!(parts);
    }
    if let Some(devices) = trace.devices {
        record["devices"] = devices.finish(&mut trace.app.screen.as_mut().unwrap().gpu);
    }
    if let Some(c) = &trace.app.screen.as_ref().unwrap().cadence {
        assert_eq!(c.rows.len(), trace.frames.len());
        record["cadence"] = serde_json::json!({
            "steps_ns": Duration::from_secs_f32(runner.fixed_dt()).as_nanos() as u64,
            "delayed": trace.delayed.unwrap(), "rows": c.rows
        });
    }
    println!("town={record}");
}
