use super::*;
use crate::gpu::GpuContext;

#[path = "../../../../tests/support/scratch.rs"]
mod scratch;

#[test]
fn cooked_read_failure_reaches_worker_before_decode_and_gpu_binding() {
    let root = scratch::Scratch::new();
    let out = root.0.join("game");
    let name = "mesh.glb";
    std::fs::write(root.0.join(name), b"aaaa").unwrap();
    xgc_asset::cook_project(&root.0, &out).unwrap();
    let (_, assets, _) = xgc_asset::verify_manifest_with_file(&out, |_| None)
        .unwrap()
        .unwrap()
        .into_runtime();
    std::fs::write(out.join(name), b"bbbb").unwrap();
    let mut queue = ModelPrefetch::new();
    assert!(queue.start(name.into(), MeshCache::with_assets(assets).reader));
    let outcome = queue.rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(
        matches!(outcome.result, Err(MeshError::Io(msg)) if msg.contains("文件内容变化：mesh.glb"))
    );
    assert!(outcome.stages.decode.is_none());
    assert!(outcome.stages.upload.is_none());
}

fn empty_stages() -> Stages {
    let now = Instant::now();
    Stages {
        read: now..now,
        decode: None,
        upload: None,
    }
}

/// 先等队列里第二个模型，会先收到第一个模型的结果。它要继续占用在飞名额，
/// 否则同帧第一个模型也可见时会误走同步加载，造成重复的解码和 GPU 上传。
#[test]
fn waiting_for_second_model_keeps_first_result_inflight() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let textures = TextureBinding::new(&context);
    let mut prefetch = ModelPrefetch::new();
    let (tx, rx) = mpsc::channel();
    prefetch.rx = rx;
    for model in ["first", "second"] {
        let mesh = Mesh::fullscreen_triangle();
        let gpu = build_gpu_mesh(context.device(), context.queue(), &mesh, &textures);
        prefetch.inflight.insert(model.to_owned());
        tx.send(PrefetchOutcome {
            stages: empty_stages(),
            model: model.to_owned(),
            result: Ok(PrefetchedModel { mesh, gpu }),
        })
        .unwrap();
    }

    assert_eq!(prefetch.wait_for("second").unwrap().model, "second");
    assert!(prefetch.is_inflight("first"));
    assert_eq!(prefetch.inflight_len(), 1);
    assert_eq!(prefetch.wait_for("first").unwrap().model, "first");
    assert_eq!(prefetch.inflight_len(), 0);
    assert!(prefetch.try_take().is_none());
}

#[test]
fn read_ahead_is_bounded_and_drains_failures_before_visible_model() {
    let Ok(context) = GpuContext::headless() else {
        eprintln!("skip: 没有可用 GPU 适配器");
        return;
    };
    let gpu = PrefetchGpu {
        device: context.device_handle(),
        queue: context.queue_handle(),
        textures: TextureBinding::new(&context),
    };
    let reader = MeshCache::new(".").reader;
    let mut prefetch = ModelPrefetch::new();
    // 读盘和解码各一单，允许再排两单。完成但没交付的错误同样占名额。
    for name in ["missing-a", "missing-b", "missing-c", "missing-d"] {
        assert!(prefetch.start(name.into(), reader.clone()), "{name}");
        assert!(!prefetch.start(name.into(), reader.clone()));
    }
    assert!(!prefetch.start("overflow".into(), reader.clone()));
    prefetch.bind_gpu(|| gpu);
    let visible = prefetch.wait_for("missing-d").unwrap();
    assert!(matches!(visible.result, Err(MeshError::Missing(_))));
    assert_eq!(prefetch.inflight_len(), 0);
    assert!(prefetch.try_take().is_none());
    for name in ["missing-a", "missing-b", "missing-c", "missing-d"] {
        assert!(prefetch.failed_recently(name));
        assert!(!prefetch.start(name.into(), reader.clone()));
    }
    assert!(prefetch.start("overflow".into(), reader));
}

/// 解码故意停在第一单，第二份原文件必须已经读到，第三份还不能开始读。
/// 用信号控制交接，不以毫秒差或磁盘缓存状态推断两个阶段是否重叠。
#[test]
fn read_ahead_overlaps_upload_by_one_source_and_keeps_order() {
    let (reads, observed) = mpsc::channel();
    let (release, resume) = mpsc::channel();
    let (results, output) = mpsc::channel();
    let pipeline = Pipeline::spawn(
        move |id| {
            reads.send(id).unwrap();
            id
        },
        move |id| {
            if id == 1 {
                resume.recv().unwrap();
            }
            id
        },
        results,
    )
    .unwrap();
    for id in 1..=3 {
        assert!(pipeline.send(id));
    }
    let timeout = Duration::from_secs(5);
    let first = observed.recv_timeout(timeout);
    let second = observed.recv_timeout(timeout);
    let next = observed.try_recv();
    release.send(()).unwrap();
    assert_eq!(first, Ok(1));
    assert_eq!(second, Ok(2));
    assert_eq!(next, Err(TryRecvError::Empty));
    for id in 1..=3 {
        assert_eq!(output.recv_timeout(timeout), Ok(id));
    }
    drop(pipeline);
    assert_eq!(observed.into_iter().collect::<Vec<_>>(), [3]);
    assert_eq!(output.try_recv(), Err(TryRecvError::Disconnected));
}

#[test]
fn startup_decodes_before_gpu_and_cancels_waiting_upload_on_drop() {
    let mut queue = ModelPrefetch::new();
    let reader = MeshCache::new(env!("CARGO_MANIFEST_DIR")).reader;
    // 用现有文本文件区分“确实解码到格式错误”和“文件都没打开”。
    assert!(queue.start("Cargo.toml".into(), reader));
    let outcome = queue.rx.recv_timeout(Duration::from_secs(5)).unwrap();
    assert!(matches!(outcome.result, Err(MeshError::Glb(_))));
    drop(queue);

    // 窗口创建失败时不会有设备。确定上传线程已经进入交接，再销毁预取池。
    let (device, ready) = mpsc::channel();
    let (waiting, entered) = mpsc::channel();
    let (done, closed) = mpsc::channel();
    let mut queue = ModelPrefetch::new();
    queue.device = Some(device);
    queue.pipeline = Some(
        Pipeline::spawn(
            |job| job,
            move |job: PrefetchJob| {
                waiting.send(()).unwrap();
                assert!(ready.recv().is_err());
                PrefetchOutcome {
                    stages: empty_stages(),
                    model: job.model,
                    result: Err(MeshError::Io("创窗取消".into())),
                }
            },
            done,
        )
        .unwrap(),
    );
    assert!(queue.start("cancel".into(), MeshCache::new(".").reader));
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let owner = std::thread::spawn(move || drop(queue));
    assert_eq!(
        closed.recv_timeout(Duration::from_secs(5)).unwrap().model,
        "cancel"
    );
    owner.join().unwrap();
}
