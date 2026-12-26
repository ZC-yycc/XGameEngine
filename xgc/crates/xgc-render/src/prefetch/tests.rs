use super::*;
use crate::gpu::GpuContext;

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
    let assets = MeshCache::new(".").assets();
    let mut prefetch = ModelPrefetch::new();
    // 读盘和解码各一单，允许再排两单。完成但没交付的错误同样占名额。
    for name in ["missing-a", "missing-b", "missing-c", "missing-d"] {
        assert!(
            prefetch.start(name.into(), assets.clone(), gpu.clone()),
            "{name}"
        );
        assert!(!prefetch.start(name.into(), assets.clone(), gpu.clone()));
    }
    assert!(!prefetch.start("overflow".into(), assets.clone(), gpu.clone()));
    let visible = prefetch.wait_for("missing-d").unwrap();
    assert!(matches!(visible.result, Err(MeshError::Missing(_))));
    assert_eq!(prefetch.inflight_len(), 0);
    assert!(prefetch.try_take().is_none());
    for name in ["missing-a", "missing-b", "missing-c", "missing-d"] {
        assert!(prefetch.failed_recently(name));
        assert!(!prefetch.start(name.into(), assets.clone(), gpu.clone()));
    }
    assert!(prefetch.start("overflow".into(), assets, gpu));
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
