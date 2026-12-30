//! S6 的 50,000 实体编辑工作流。性能用例默认忽略，使用 Release 复跑。

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use xgc_base::EntityId;
use xgc_store::{
    save_project, save_world, ProjectContent, ProjectManifest, PROJECT_FORMAT_VERSION,
};
use xgc_world::{Camera, GlobalTransform, MeshRenderer, Name, Parent, Transform, World};

use super::{egui, install_fonts, EditorApp};
use crate::EditorState;

mod viewport;

const ENTITIES: usize = 50_000;
const DISTRICTS: usize = 50;
const BUILDINGS: usize = 999;
const MESHES: usize = 2_000;
const SCENE: &str = "scenes/city.json";
const SCREEN: [f32; 2] = [1280.0, 720.0];
const IDLE_SAMPLES: usize = 32;
const ACTION_SAMPLES: usize = 10;

thread_local! {
    static ALLOCATIONS: Cell<Option<(u64, u64)>> = const { Cell::new(None) };
}

struct CountingAllocator;

fn count(pointer: *mut u8, size: usize) -> *mut u8 {
    if !pointer.is_null() {
        let _ = ALLOCATIONS.try_with(|counter| {
            if let Some((calls, bytes)) = counter.get() {
                counter.set(Some((calls + 1, bytes + size as u64)));
            }
        });
    }
    pointer
}

// SAFETY: 指针和布局原样交给 System。计数只访问不会分配的线程本地 Cell。
unsafe impl GlobalAlloc for CountingAllocator {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        count(unsafe { System.alloc(layout) }, layout.size())
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        count(unsafe { System.alloc_zeroed(layout) }, layout.size())
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        count(unsafe { System.realloc(pointer, layout, size) }, size)
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        unsafe { System.dealloc(pointer, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: CountingAllocator = CountingAllocator;

#[derive(Clone, Copy)]
struct Sample {
    elapsed: Duration,
    allocations: Option<(u64, u64)>,
}

fn measure<T>(track: bool, task: impl FnOnce() -> T) -> (T, Sample) {
    ALLOCATIONS.with(|counter| counter.set(track.then_some((0, 0))));
    let start = Instant::now();
    let result = task();
    let elapsed = start.elapsed();
    let allocations = ALLOCATIONS.with(|counter| counter.take());
    (
        result,
        Sample {
            elapsed,
            allocations,
        },
    )
}

fn report(label: &str, samples: &[Duration]) {
    assert!(!samples.is_empty());
    let mut sorted = samples.to_vec();
    sorted.sort_unstable();
    let percentile =
        |p: usize| sorted[(sorted.len() * p).div_ceil(100) - 1].as_secs_f64() * 1_000.0;
    println!(
        "s6 {label} n={} p50_ms={:.3} p95_ms={:.3} p99_ms={:.3} raw_ns={:?}",
        sorted.len(),
        percentile(50),
        percentile(95),
        percentile(99),
        samples.iter().map(Duration::as_nanos).collect::<Vec<_>>()
    );
}

fn report_alloc(label: &str, sample: Sample) {
    let (calls, bytes) = sample.allocations.unwrap();
    println!("s6 {label} rust_test_thread_alloc_calls={calls} rust_requested_bytes={bytes}");
}

struct Fixture {
    root: PathBuf,
    initial_hash: u64,
    targets: [EntityId; 2],
}

impl Fixture {
    fn write() -> Self {
        let mut world = World::new();
        let mut targets = Vec::new();
        for district in 0..DISTRICTS {
            let root = world.spawn((
                Name {
                    value: format!("district-{district:03}"),
                },
                Transform::default(),
            ));
            let parent = world.entity(root).unwrap();
            for building in 1..=BUILDINGS {
                if district == DISTRICTS - 1 && building == BUILDINGS {
                    break; // 最后一个位置留给相机，场景总数仍为 50,000。
                }
                let name = Name {
                    value: format!("building-{district:03}-{building:03}"),
                };
                let parent = Parent { entity: parent };
                if building % 25 == 3 {
                    let column = (building - 1) / 25;
                    world.spawn((
                        name,
                        parent,
                        GlobalTransform {
                            position: [
                                column as f32 * 2.0 - 39.0,
                                district as f32 * 2.0 - 49.0,
                                0.0,
                            ],
                            ..Default::default()
                        },
                        MeshRenderer {
                            model: "builtin://cube".into(),
                        },
                    ));
                } else {
                    let key = world.spawn((name, parent, Transform::default()));
                    if district == 0 && building <= 2 {
                        targets.push(world.entity(key).unwrap());
                    }
                }
            }
        }
        world.spawn((
            Name {
                value: "editor-camera".into(),
            },
            Camera::default(),
            GlobalTransform {
                position: [0.0, 0.0, 105.0],
                ..Default::default()
            },
        ));
        assert_eq!(world.len(), ENTITIES);
        assert_eq!(world.count::<Parent>(), ENTITIES - DISTRICTS - 1);
        assert_eq!(world.count::<MeshRenderer>(), MESHES);

        // PID 可能被 Windows 复用。每轮必须从独立目录写出项目，不能借用上一轮的产物。
        let parent = std::env::var_os("XGC_S6_OUTPUT_ROOT")
            .map_or_else(|| std::env::temp_dir().join("xgc-s6"), PathBuf::from);
        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = parent.join(format!("project-{}-{nonce}", std::process::id()));
        std::fs::create_dir_all(parent).unwrap();
        std::fs::create_dir(&root).unwrap();
        save_world(&root.join(SCENE), &world.world_data()).unwrap();
        save_project(
            &root.join("project.xgc"),
            &ProjectManifest {
                format_version: PROJECT_FORMAT_VERSION,
                game_id: "ab1234567890abcdeffedcba09876543".parse().unwrap(),
                native_plugins: Vec::new(),
                name: "S6 Editor City".into(),
                next_entity_id: world.next_entity_id().raw(),
                scene_catalog: xgc_store::SceneCatalog::from_world_paths(SCENE, [SCENE]),
                content: ProjectContent {
                    models: "Resources".into(),
                    textures: "Resources".into(),
                    audio: "Resources".into(),
                    shaders: None,
                    prefabs: "Prefabs".into(),
                    scripts: "Scripts".into(),
                },
                search_paths: Vec::new(),
                input: None,
                render: Default::default(),
                quality: Default::default(),
                layers: Default::default(),
            },
        )
        .unwrap();
        Self {
            root,
            initial_hash: world.state_hash(),
            targets: targets.try_into().unwrap(),
        }
    }
}

#[derive(Clone, Copy)]
struct UiSample {
    layout: Sample,
    tessellation: Sample,
}

impl UiSample {
    fn total(self) -> Duration {
        self.layout.elapsed + self.tessellation.elapsed
    }
}

struct CityUi {
    app: EditorApp<'static>,
    ctx: egui::Context,
}

impl CityUi {
    fn new(state: EditorState) -> Self {
        let ctx = egui::Context::default();
        install_fonts(&ctx);
        Self {
            app: EditorApp::new(state, Default::default()),
            ctx,
        }
    }

    fn frame(
        &mut self,
        events: Vec<egui::Event>,
        locate: Option<&str>,
        track: bool,
    ) -> (UiSample, Option<egui::Pos2>) {
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN.into())),
            events,
            ..Default::default()
        };
        // 使用生产面板与宽度，视口渲染单独计时。
        let (output, layout) = measure(track, || {
            self.ctx.run(input, |ctx| {
                self.app.workspace(ctx, |_, _| {});
            })
        });
        let position = locate.map(|text| text_position(&output, text));
        let (primitives, tessellation) = measure(track, || {
            self.ctx.tessellate(output.shapes, output.pixels_per_point)
        });
        assert!(primitives.iter().any(|item| matches!(&item.primitive,
            egui::epaint::Primitive::Mesh(mesh) if !mesh.indices.is_empty())));
        (
            UiSample {
                layout,
                tessellation,
            },
            position,
        )
    }

    fn locate(&mut self, text: &str) -> egui::Pos2 {
        self.frame(Vec::new(), Some(text), false).1.unwrap()
    }

    fn click(&mut self, pos: egui::Pos2, track: bool) -> UiSample {
        self.frame(pointer_button(pos, true), None, false);
        self.frame(pointer_button(pos, false), None, track).0
    }

    fn world(&self) -> &World {
        self.app.state.world()
    }

    fn round(
        &mut self,
        fixture: &Fixture,
        target: usize,
        undo: egui::Pos2,
        redo: egui::Pos2,
        track: bool,
    ) -> [UiSample; 4] {
        let entity = fixture.targets[target];
        let name = format!("building-000-{:03}", target + 1);
        let row = self.locate(&format!("#{entity}"));
        assert_ne!(self.app.state.selected(), Some(entity));
        let select = self.click(row, track);
        assert_eq!(self.app.state.selected(), Some(entity));

        let field = self.locate(&name);
        self.click(field, false);
        // 先将光标移到末尾，避免连续点击留下的选词改变输入语义。
        let end = |pressed| egui::Event::Key {
            key: egui::Key::End,
            physical_key: None,
            pressed,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        };
        let edit = self
            .frame(
                vec![end(true), end(false), egui::Event::Text("X".into())],
                None,
                track,
            )
            .0;
        let key = self.world().key(entity).unwrap();
        let edited_name = &self.world().get::<Name>(key).unwrap().value;
        assert_eq!(edited_name, &format!("{name}X"));
        assert!(self.app.state.is_dirty() && self.app.state.can_undo());
        let edited_hash = self.world().state_hash();
        assert_ne!(edited_hash, fixture.initial_hash);

        let undo_frame = self.click(undo, track);
        assert_eq!(self.app.status.as_deref(), Some("Undone"));
        assert_eq!(self.world().state_hash(), fixture.initial_hash);
        assert!(self.app.state.can_redo());
        let redo_frame = self.click(redo, track);
        assert_eq!(self.app.status.as_deref(), Some("Redone"));
        assert_eq!(self.world().state_hash(), edited_hash);
        self.click(undo, false);
        assert_eq!(self.world().state_hash(), fixture.initial_hash);
        assert!(!self.app.state.can_undo());
        assert_eq!(self.world().len(), ENTITIES);
        [select, edit, undo_frame, redo_frame]
    }
}

fn pointer_button(pos: egui::Pos2, pressed: bool) -> Vec<egui::Event> {
    vec![
        egui::Event::PointerMoved(pos),
        egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        },
    ]
}

fn text_position(output: &egui::FullOutput, text: &str) -> egui::Pos2 {
    output
        .shapes
        .iter()
        .find_map(|shape| {
            let egui::epaint::Shape::Text(text_shape) = &shape.shape else {
                return None;
            };
            let center = text_shape.pos + text_shape.galley.size() * 0.5;
            (text_shape.galley.text() == text && shape.clip_rect.contains(center)).then_some(center)
        })
        .unwrap_or_else(|| panic!("找不到可见 egui 文本 {text:?}"))
}

fn report_ui(label: &str, samples: &[UiSample]) {
    let totals: Vec<_> = samples.iter().map(|sample| sample.total()).collect();
    let layouts: Vec<_> = samples.iter().map(|sample| sample.layout.elapsed).collect();
    let meshes: Vec<_> = samples
        .iter()
        .map(|sample| sample.tessellation.elapsed)
        .collect();
    report(&format!("{label}_cpu"), &totals);
    report(&format!("{label}_layout"), &layouts);
    report(&format!("{label}_tessellation"), &meshes);
}

fn benchmark_ui(ui: &mut CityUi, fixture: &Fixture) {
    let undo = ui.locate("Undo");
    let redo = ui.locate("Redo");
    ui.round(fixture, 0, undo, redo, false);
    let idle: Vec<_> = (0..IDLE_SAMPLES)
        .map(|_| ui.frame(Vec::new(), None, false).0)
        .collect();
    let idle_alloc = ui.frame(Vec::new(), None, true).0;
    report_ui("idle", &idle);
    report_alloc("idle_layout", idle_alloc.layout);
    report_alloc("idle_tessellation", idle_alloc.tessellation);

    let rounds: Vec<_> = (0..ACTION_SAMPLES)
        .map(|i| ui.round(fixture, (i + 1) % 2, undo, redo, false))
        .collect();
    let tracked = ui.round(fixture, (ACTION_SAMPLES + 1) % 2, undo, redo, true);
    for (i, label) in ["select", "inspector_edit", "undo", "redo"]
        .into_iter()
        .enumerate()
    {
        let series: Vec<_> = rounds.iter().map(|round| round[i]).collect();
        report_ui(label, &series);
        report_alloc(&format!("{label}_layout"), tracked[i].layout);
        report_alloc(&format!("{label}_tessellation"), tracked[i].tessellation);
    }
}

#[cfg(windows)]
#[path = "../../../../tests/support/process_memory.rs"]
mod process_memory;

#[cfg(windows)]
fn report_process_memory(stage: &str) {
    let counters = process_memory::read();
    println!("s6 {stage} process_working_set_bytes={} process_lifetime_peak_working_set_bytes={} process_lifetime_peak_commit_bytes={}",
        counters.working_set, counters.peak_working_set, counters.peak_pagefile_usage);
}

#[cfg(not(windows))]
fn report_process_memory(stage: &str) {
    println!("s6 {stage} process_working_set=unavailable");
}

fn benchmark_project_open() -> (Fixture, EditorState) {
    if cfg!(debug_assertions) {
        panic!("请用 --release 运行 S6");
    }
    report_process_memory("start");
    let fixture = Fixture::write();
    let fixture_bytes = std::fs::metadata(fixture.root.join(SCENE)).unwrap().len();
    println!("s6 fixture={} entities={ENTITIES} parents={} mesh_entities={MESHES} scene_file_bytes={fixture_bytes} initial_hash={:016x}",
        fixture.root.file_name().unwrap().to_string_lossy(), ENTITIES - DISTRICTS - 1, fixture.initial_hash);
    report_process_memory("after_fixture");

    // 生成和保存已结束。第一轮是刚写盘后的项目打开，不声称已经清空系统缓存。
    let mut opens = Vec::with_capacity(5);
    for _ in 0..5 {
        let (loaded, sample) = measure(false, || EditorState::open(&fixture.root).unwrap());
        assert_eq!(loaded.world().state_hash(), fixture.initial_hash);
        opens.push(sample.elapsed);
    }
    let (state, sample) = measure(true, || EditorState::open(&fixture.root).unwrap());
    assert_eq!(state.project_name(), Some("S6 Editor City"));
    assert_eq!(state.world().len(), ENTITIES);
    assert_eq!(state.world().state_hash(), fixture.initial_hash);
    report("project_open_post_write_and_warm_cache", &opens);
    report_alloc("project_open", sample);
    report_process_memory("after_load");
    (fixture, state)
}

#[test]
#[ignore = "S6 项目打开测试，使用 Release 串行运行"]
fn editor_city_50k_project_open() {
    benchmark_project_open();
}

#[test]
#[ignore = "S6 性能与真实 GPU 视口，使用 Release 串行独占 GPU"]
fn editor_city_50k() {
    let (fixture, state) = benchmark_project_open();
    let mut ui = CityUi::new(state);
    benchmark_ui(&mut ui, &fixture);
    report_process_memory("after_ui");
    viewport::benchmark_viewport(&ui, &fixture.root);
    assert_eq!(ui.world().state_hash(), fixture.initial_hash);
    println!("s6 final_hash={:016x}", fixture.initial_hash);
}

#[test]
#[ignore = "生成 S6 城市，核对投影命中数和场景内容"]
fn marquee_s6_full_and_half_city() {
    use xgc_render::{look_at_rh, mul, orthographic_rh, MeshCache, Renderer};
    let fixture = Fixture::write();
    let state = EditorState::open(&fixture.root).unwrap();
    let world = state.world();
    let snapshot = world.state_hash();
    assert_eq!(snapshot, fixture.initial_hash);
    let mut renderer = Renderer::new(MeshCache::new(&fixture.root));
    let eye = [0., 0., 105.];
    let view = mul(
        orthographic_rh(-60., 60., -60., 60., 0.1, 250.),
        look_at_rh(eye, [0.; 3], [0., 1., 0.]),
    );
    for (right, count) in [(1., MESHES), (0., MESHES / 2)] {
        let start = Instant::now();
        let ids = renderer
            .enclosed_meshes(world, (view, eye), [-1., -1.], [right, 1.], |_| true)
            .unwrap();
        eprintln!(
            "S6 entities={} enclosed={} time={:?}",
            world.len(),
            ids.len(),
            start.elapsed()
        );
        assert_eq!(ids.len(), count);
        assert!(ids.windows(2).all(|p| p[0] < p[1]));
    }
    assert_eq!(snapshot, world.state_hash());
}

// 场景中的组织节点可能只有局部变换。其下没有局部变换的网格必须保留唯一的位姿。
#[test]
fn marquee_saved_world_pose_under_organizational_parent_round_trips() {
    let scratch = crate::scratch::Scratch::new();
    let path = scratch.0.join("map.json");
    let mut world = World::new();
    let parent = world.spawn((Transform::default(),));
    let entity = world.entity(parent).unwrap();
    let pose = GlobalTransform {
        position: [-11., 3., 8.],
        ..Default::default()
    };
    let key = world.spawn((
        Parent { entity },
        pose,
        MeshRenderer {
            model: "builtin://cube".into(),
        },
    ));
    let id = world.entity(key).unwrap();
    save_world(&path, &world.world_data()).unwrap();
    let mut state = EditorState::open(&path).unwrap();
    assert_eq!(state.entity_position(id), Some(pose.position));
    assert!(!state.is_dirty());
    state.spawn_entity("Marker").unwrap();
    state.save().unwrap();
    assert_eq!(
        EditorState::open(&path).unwrap().entity_position(id),
        Some(pose.position)
    );
}

#[test]
#[ignore = "使用 50,000 实体的 S6 临时场景，验证分组、变换和撤销"]
fn scene_group_s6_detached_meshes_and_single_undo() {
    use xgc_world::SelectionTransform;
    let fixture = Fixture::write();
    let mut app = EditorApp::new(
        EditorState::open(&fixture.root).unwrap(),
        Default::default(),
    );
    let world = app.state.world();
    let mut meshes = world
        .entity_keys()
        .filter(|(_, k)| world.has::<MeshRenderer>(*k))
        .map(|(id, _)| id)
        .collect::<Vec<_>>();
    meshes.sort_unstable();
    assert_eq!(meshes.len(), MESHES);
    let ids = vec![meshes[0], meshes[MESHES - 1]];
    let initial = ids
        .iter()
        .map(|&id| app.state.entity_position(id).unwrap())
        .collect::<Vec<_>>();
    app.state.select_many(ids);
    app.copy_object(None);
    app.paste_object();
    let roots = app.state.selection();
    assert_eq!(app.state.world().len(), ENTITIES + 2);
    let check = |app: &EditorApp<'_>, dx: f32| {
        let mut actual = roots
            .iter()
            .map(|&r| app.state.entity_position(r).unwrap())
            .collect::<Vec<_>>();
        actual.sort_by(|a, b| a[0].total_cmp(&b[0]));
        for (i, mut expected) in initial.iter().copied().enumerate() {
            expected[0] += dx;
            assert_eq!(actual[i], expected);
        }
    };
    check(&app, 0.);
    app.group_objects();
    let group = app.state.selected().unwrap();
    assert_eq!(app.state.world().len(), ENTITIES + 3);
    check(&app, 0.);
    let plan = app
        .state
        .world()
        .plan_selection_transform(&[group, roots[0]], SelectionTransform::Move([2., 0., 0.]))
        .unwrap();
    app.state.apply_edit_plan(&plan).unwrap();
    check(&app, 2.);
    assert!(app.state.undo().unwrap());
    check(&app, 0.);
    assert!(app.state.undo().unwrap());
    assert!(app.state.world().key(group).is_none());
    check(&app, 0.);
    assert!(app.state.undo().unwrap());
    assert_eq!(app.state.world().state_hash(), fixture.initial_hash);
    assert!(!app.state.is_dirty() && !app.state.can_undo());
    eprintln!("S6 {ENTITIES} restored. Copied {initial:?}");
}
