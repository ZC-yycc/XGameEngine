# S1 50k 静态城验收

本目录记录 50,000 实例的 S1 CPU 与 GPU 实测。夹具仍使用生产渲染路径，窗口尺寸为 1920×1080，MSAA 4×，四级 CSM，八盏配置点光中七盏进入渲染灯槽。机器为 RTX 2060、Vulkan、NVIDIA 610.88。

## 复跑

在仓库根目录执行

```powershell
Set-Location xgc
$env:CARGO_INCREMENTAL = '0'
$env:RUST_TEST_THREADS = '1'
$env:XGC_S1_INSTANCES = '50000'
$env:XGC_S1_WARMUP = '3'
$env:XGC_S1_SAMPLES = '7'
cargo test --locked --offline -j 2 --release -p xgc-render --test static_city static_city -- --ignored --nocapture --test-threads=1
```

GPU 时间戳通道使用五个采样

```powershell
$env:XGC_S1_SAMPLES = '5'
$env:XGC_S1_GPU_TIMESTAMPS = '1'
cargo test --locked --offline -j 2 --release -p xgc-render --test static_city static_city -- --ignored --nocapture --test-threads=1
```

`XGC_S1_GPU_TIMESTAMPS=1` 会在设备支持 `TIMESTAMP_QUERY` 时记录每个 pass。CPU 门槛使用不带时间戳的七次采样，GPU 门槛使用五次时间戳采样。两个命令都要求独占设备和串行测试。

## 结果

机读收据见 [`s1-final-20261221.json`](s1-final-20261221.json)。CPU `renderer_entry_through_submit` 的 p50 为 3.3362 ms，p99 为 5.7245 ms，预算为 6.7 ms。GPU pass 总和 p99 为 6.367392 ms，首个 pass 开始到最后一个 pass 结束的 p99 为 7.645184 ms，预算为 11 ms。实例画面哈希为 `14d291c3ed90bc3f`，世界状态哈希为 `749182ba5e12d040`。

优化只对满足静态世界条件的缓存生效。没有速度、动画、骨骼、形变、父级运行时变化时，DrawList、场景包围盒、阴影投射体和实例分桶复用同一世界修订号。检测到这些运行时组件或世界修订变化时，缓存立即失效，动画、速度和层级世界仍走完整准备路径。两项缓存失效回归位于 `xgc-render` 的 renderer 测试中。

这轮结果保留三项未测项。显存峰值还没有独占测量，正式窗口 present 还没有用 S1 专用夹具复核，200,000 实例高档尚未运行。它们继续列为割接开放条件，不能由本收据代替。

## 证据绑定

收据绑定到 `tmp/xgc-goal-1221/s1-static-all-cache-cpu-final.log` 和 `tmp/xgc-goal-1221/s1-static-all-cache-gpu-final.log`。两份日志的 SHA-256 已写入 JSON。提交后若代码或夹具再次变化，必须重跑并更新收据，不能沿用旧哈希。
