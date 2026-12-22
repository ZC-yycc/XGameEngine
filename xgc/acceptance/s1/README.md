# S1 静态城验收

本目录记录 50,000 实例和 200,000 实例高档的 S1 CPU 与 GPU 实测。夹具仍使用生产渲染路径，窗口尺寸为 1920×1080，MSAA 4×，四级 CSM，八盏配置点光中七盏进入渲染灯槽。机器为 RTX 2060、Vulkan、NVIDIA 610.88。

## 复跑

在仓库根目录执行 50k CPU 收据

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

200k 高档收据使用同一命令，将 `XGC_S1_INSTANCES` 改为 `200000`。本轮的原始日志在 `tmp/xgc-goal-1221/s1-static-final/`。

## 结果

机读收据见 [`s1-final-20261221.json`](s1-final-20261221.json)。50k CPU `renderer_entry_through_submit` 的 p50 / p99 为 0.6771 / 0.7749 ms，GPU pass 总和 p99 为 5.958624 ms，首个 pass 开始到最后一个 pass 结束的 p99 为 6.698528 ms。200k CPU p50 / p99 为 1.3885 / 2.1009 ms，达到 6.7 ms 预算。200k GPU pass 总和 p99 为 14.450368 ms，首个 pass 开始到最后一个 pass 结束的 p99 为 14.549984 ms，超过 11 ms 预算。50k 实例画面哈希为 `14d291c3ed90bc3f`，200k 实例画面哈希为 `c405258dbb22d4e3`。

优化只对满足静态世界条件的缓存生效。没有速度、动画、骨骼、形变、父级运行时变化时，DrawList、场景包围盒、阴影投射体和实例分桶复用同一世界修订号。检测到这些运行时组件或世界修订变化时，缓存立即失效，动画、速度和层级世界仍走完整准备路径。DrawList 排序后一次计算 `has_pose` 与 `single_model`，静态绘制、阴影准备和 CPU/GPU 分流复用这两个结果。两项缓存失效回归位于 `xgc-render` 的 renderer 测试中。

这轮结果关闭 200k CPU 子项，但保留四项开放条件。200k GPU 预算未达，显存只有 `nvidia-smi` 设备总量采样，峰值为 1,134 MiB，不能当作进程独占显存。正式窗口 present 还没有用 S1 专用夹具复核，磁盘场景反序列化和完整项目加载也没有纳入收据。它们继续列为割接开放条件，不能由本收据代替。

## 证据绑定

收据绑定到 JSON 中列出的 50k 与 200k 日志。所有日志的 SHA-256 已写入 JSON。提交后若代码或夹具再次变化，必须重跑并更新收据，不能沿用旧哈希。

## 2026-12-22 阴影帧绑定缓存复测

`ShadowTarget` 现在为四级 CSM 和六个点光面常驻十个 64 B uniform buffer / bind group，逐帧只写矩阵。50k、RTX 2060、Vulkan、Release、1920×1080、MSAA 4×、预热 3 步、时间戳采样 5 次的复测画面哈希仍为 `14d291c3ed90bc3f`。GPU pass 总和 p99 为 **5.600320 ms**，首尾跨度 p99 为 **5.766784 ms**，CPU 提交 p99 为 **0.4416 ms**。完整输出及 SHA-256 保存在 [`evidence/s1-shadow-frame-cache-20261222.log`](evidence/s1-shadow-frame-cache-20261222.log)，哈希为 `514785AC2420E02825343C389615D3C0CB5E05955D62C814335FF2C58EFD3CA6`。

该改动保持 200k GPU 门槛未关闭。它消除了阴影帧绑定的重复资源创建，但主实例化 pass 仍是主要 GPU 成本，200k 的 11 ms 预算需要另行专项优化和正式复验。

同一提交又按正式 20 次时间戳采样复跑 200k。画面哈希仍为 `c405258dbb22d4e3`，主实例化 pass p99 为 **15.976032 ms**，全部 GPU pass 总和 p99 为 **22.392000 ms**，首尾跨度 p99 为 **22.632000 ms**。前 9 个样本明显高于后续稳定样本，说明本机设备时钟 / 队列热身仍影响正式 p99。该收据不能关闭预算，完整日志和 SHA-256 见 [`evidence/s1-shadow-frame-cache-20261222-formal-200k.log`](evidence/s1-shadow-frame-cache-20261222-formal-200k.log) 与 `E6F5D9A005BB4298C63095AF33DB2704642C905441E7049FC3663C0F9F573BDF`。

随后把预热提高到 20 步再取 20 个样本。画面哈希仍为 `c405258dbb22d4e3`，主实例化 pass p99 **13.603264 ms**，全部 GPU pass 总和 p99 **19.056384 ms**，首尾跨度 p99 **19.183104 ms**。前两次采样仍处于设备热身区间，去除热身后稳定段约 13 ms，仍超过 11 ms。该轮进程峰值工作集为 524,636,160 B，`nvidia-smi` 仍无法提供 Vulkan 进程独占显存，不能替代显存门槛。完整日志和 SHA-256 见 [`evidence/s1-shadow-frame-cache-20261222-formal-200k-warm20.log`](evidence/s1-shadow-frame-cache-20261222-formal-200k-warm20.log) 与 `30D0D6D5A111A9AA7783D5C0E498914DFFA2D56ACA95EA70FD0C4003A038CAAD`。

再把预热提高到 100 步做设备热身探针。前四个样本仍在 16.6 ms，后续稳定段约 13.0–13.4 ms，20 样本 p99 为 **16.613728 ms**，首尾跨度 p99 为 **16.744160 ms**。这说明超预算不是简单的首次管线编译延迟。日志 SHA-256 为 `1547648BF035ED03F49B121CA34F319218493D0FD60CBBDC99766CB1051910F1`，见 [`evidence/s1-shadow-frame-cache-20261222-probe-200k-warm100.log`](evidence/s1-shadow-frame-cache-20261222-probe-200k-warm100.log)。

## 2026-12-22 顶点法线专用管线复测

主实例化管线增加了编译期 `HAS_VERTEX_NORMALS` 专门化。提供顶点法线的网格使用没有屏幕导数回退的专用片元管线，没有法线的网格继续使用原管线。`GpuMesh` 在上传和形变更新时记录法线存在性，默认管线和缺失法线的导数语义未改动。

50k 夹具的画面哈希仍为 `14d291c3ed90bc3f`，主实例化 pass p50 为 **3.866624 ms**。200k 夹具两次独立 Release、RTX 2060、Vulkan、预热 100 步、采样 20 步均保持画面哈希 `c405258dbb22d4e3`，GPU pass 总和 p99 分别为 **20.867488 ms** 和 **20.380672 ms**，仍超过 11 ms。冷渲染到队列完成分别为 **217.9092 ms** 和 **212.7525 ms**，低于 300 ms，但不替代正式磁盘场景加载门槛。

该改动保持 S1 200k GPU 门槛开放。原始日志见 [`evidence/s1-specialized-normals-20261222.log`](evidence/s1-specialized-normals-20261222.log)（SHA-256 `587E6AC8E6C1EFD37B71A65DE46B04B3B81192F7CEB2367590C6FEDD0EC72693`）和 [`evidence/s1-specialized-normals-20261222-rerun.log`](evidence/s1-specialized-normals-20261222-rerun.log)（SHA-256 `3055E0F8B26C8262047669ED54A035FDDA68F456594B442E0E8F68E4FAD5EE52`）。
