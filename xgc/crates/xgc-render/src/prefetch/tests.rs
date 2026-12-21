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
